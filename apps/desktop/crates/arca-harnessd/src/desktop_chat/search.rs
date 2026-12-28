//! Search over the text of messages, as the chats show it.
//!
//! The engine finds the threads. It reads what its agents read, so it also matches the context Arca
//! puts before a message, the rules of a handed-off task and the blocks in a reply, which nobody
//! typed and no client shows. It keeps one message for each thread, so such a match also hides a
//! real one. A thread with a match like that is searched again here, in the shown text. The main
//! chat always is, because the messages Arca started there are not in the engine.
use super::briefing::schedule;
use super::*;
use rusqlite::{Connection, OpenFlags, OptionalExtension};

/// How many of a thread's newest messages are searched again.
const LOOKED_AT: i64 = 5_000;
const BEFORE: usize = 24;
const SNIPPET: usize = 238;
const FAILED: Failure = Failure("could not search messages");

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    #[serde(default)]
    q: String,
}

pub(super) async fn search(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<SearchQuery>,
) -> Result<Json<Value>> {
    Ok(Json(json!(find(&s, &q.q).await?)))
}

/// One row for each thread that says it: `threadId`, its `title`, `snippet` and whose words they are
/// (`source`).
pub(super) async fn find(s: &App, query: &str) -> Result<Vec<Value>> {
    let query: String = query.trim().chars().take(200).collect();
    if query.chars().count() < 2 {
        return Ok(vec![]);
    }
    let found = engine_matches(&s.rpc().await?, &query, &s.hidden()).await?;
    let s = s.clone();
    tokio::task::spawn_blocking(move || as_shown(&s, &query, found))
        .await
        .map_err(|_| FAILED)?
}

async fn engine_matches(rpc: &T3Client, query: &str, hidden: &[String]) -> Result<Vec<Value>> {
    let v = rpc
        .unary(
            "orchestration.searchThreads",
            &json!({"query":query,"limit":50}),
        )
        .await?;
    let rows = v["matches"]
        .as_array()
        .ok_or(Failure("invalid search result"))?;
    let shown = |m: &&Value| {
        let id = m["threadId"].as_str();
        id.is_some_and(|id| !hidden.iter().any(|h| h == id))
    };
    Ok(rows.iter().filter(shown).cloned().collect())
}

fn as_shown(s: &Service, query: &str, found: Vec<Value>) -> Result<Vec<Value>> {
    let path = s.state.join("engine/userdata/statev2.sqlite");
    let db =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| FAILED)?;
    let words: Vec<Vec<char>> = query
        .split_whitespace()
        .map(|w| w.chars().filter(|c| *c != '"').map(low).collect())
        .filter(|w: &Vec<char>| !w.is_empty())
        .collect();
    let main = captain::load(&s.state).main.unwrap_or_default();
    let mut rows = vec![];
    for m in found {
        let id = m["threadId"].as_str().unwrap_or_default();
        let row = if id != main && is_plain(&db, &m)? {
            Some(json!({"threadId":id,"snippet":m["snippet"],"source":m["source"]}))
        } else {
            look(s, &db, id, id == main, &words)?
        };
        rows.extend(row);
    }
    if !main.is_empty() && !rows.iter().any(|r| r["threadId"] == main.as_str()) {
        rows.extend(look(s, &db, &main, true, &words)?);
    }
    for row in &mut rows {
        let title = "SELECT title FROM orchestration_v2_projection_threads WHERE thread_id=?1";
        let title = db.query_row(title, [row["threadId"].as_str()], |r| r.get::<_, String>(0));
        row["title"] = json!(title.map_err(|_| FAILED)?);
    }
    Ok(rows)
}

/// Whether a chat shows the matched message exactly as the engine has it.
fn is_plain(db: &Connection, m: &Value) -> Result<bool> {
    let text: Option<String> = db
        .query_row(
            "SELECT json_extract(payload_json,'$.text') FROM orchestration_v2_projection_messages
             WHERE message_id=?1",
            [m["messageId"].as_str()],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| FAILED)?;
    let role = m["source"].as_str().unwrap_or_default();
    Ok(text.is_some_and(|text| shown(role, &text) == text))
}

/// The newest message of a thread that shows all the words.
fn look(
    s: &Service,
    db: &Connection,
    thread: &str,
    main: bool,
    words: &[Vec<char>],
) -> Result<Option<Value>> {
    let mut query = db
        .prepare(
            "SELECT m.created_at, m.role, json_extract(m.payload_json,'$.text')
             FROM orchestration_v2_projection_messages m
             JOIN orchestration_v2_projection_threads t ON t.thread_id=m.thread_id
             LEFT JOIN orchestration_v2_projection_runs r ON r.run_id=m.run_id
             WHERE m.thread_id=?1 AND t.deleted_at IS NULL AND t.archived_at IS NULL
               AND m.streaming=0 AND m.role IN ('user','assistant')
               AND coalesce(r.status,'') NOT IN ('rolled_back','cancelled')
               AND (m.role='assistant'
                 OR coalesce(json_extract(m.payload_json,'$.createdBy'),'user')='user')
             ORDER BY m.created_at DESC LIMIT ?2",
        )
        .map_err(|_| FAILED)?;
    let mut said: Vec<(String, String, String)> = query
        .query_map((thread, LOOKED_AT), |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            ))
        })
        .and_then(Iterator::collect)
        .map_err(|_| FAILED)?;
    if main {
        let own = agent_loop::messages(s, thread).into_iter();
        said.extend(own.map(|m| {
            (
                schedule::iso_ms(m.created_at),
                "assistant".into(),
                m.markdown,
            )
        }));
        said.sort_by(|a, b| b.0.cmp(&a.0));
    }
    Ok(said.iter().find_map(|(_, role, text)| {
        let line = agent_loop::one_line(&shown_in(main, role, text), usize::MAX);
        Some(json!({"threadId":thread,"snippet":snippet(&line, words)?,"source":role}))
    }))
}

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The part of a line around the first of the words, when it holds all of them.
fn snippet(line: &str, words: &[Vec<char>]) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let folded: Vec<char> = chars.iter().copied().map(low).collect();
    let place = |w: &Vec<char>| folded.windows(w.len()).position(|part| part == w);
    let places: Option<Vec<usize>> = words.iter().map(place).collect();
    let at = places?.into_iter().min()?;
    let mut from = at.saturating_sub(BEFORE);
    if from > 0
        && let Some(space) = folded[from..at].iter().position(|c| *c == ' ')
    {
        from += space + 1;
    }
    let end = (from + SNIPPET).min(chars.len());
    let part: String = chars[from..end].iter().collect();
    let more = |yes: bool| if yes { "…" } else { "" };
    Some(format!(
        "{}{}{}",
        more(from > 0),
        part.trim(),
        more(end < chars.len())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snippet_starts_at_a_word_near_the_first_match_and_needs_every_word() {
        let words = |q: &str| -> Vec<Vec<char>> {
            q.split(' ').map(|w| w.chars().map(low).collect()).collect()
        };
        let line = format!(
            "Yesterday we said that the Launch plan waits. {}",
            "x".repeat(300)
        );
        let got = snippet(&line, &words("plan launch")).unwrap();
        assert!(
            got.starts_with("…we said that the Launch plan waits. xxx"),
            "{got}"
        );
        assert!(got.ends_with("x…"));
        assert_eq!(got.chars().count(), SNIPPET + 2);
        assert_eq!(
            snippet("견적서 초안 써 줘", &words("초안")).unwrap(),
            "견적서 초안 써 줘"
        );
        assert_eq!(snippet(&line, &words("launch budget")), None);
    }
}
