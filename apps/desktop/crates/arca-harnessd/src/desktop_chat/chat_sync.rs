//! History exchange is passive. Incoming turns live in the signed-in profile's
//! SQLite overlay. Only an explicit composer send can launch an engine turn.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path as FsPath;

const CHUNK: u32 = 24 * 1024;

#[derive(Deserialize, Serialize, Clone, Default)]
pub(super) struct Cursor {
    thread: String,
    id: String,
    offset: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    thread: String,
    id: String,
    role: String,
    at: String,
    offset: u32,
    bytes: String,
    last: bool,
}

#[derive(Deserialize)]
pub(super) struct Page {
    cursor: Option<Cursor>,
    part: Option<Part>,
}

fn sql(_: rusqlite::Error) -> Failure {
    Failure("could not read or save chat history")
}
fn open(dir: &FsPath) -> Result<Connection> {
    let db = Connection::open(dir.join("chat-library.sqlite")).map_err(sql)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(sql)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS history (
      thread TEXT NOT NULL, id TEXT NOT NULL, role TEXT NOT NULL, at TEXT NOT NULL,
      body BLOB NOT NULL, complete INTEGER NOT NULL, PRIMARY KEY(thread,id)
    )",
    )
    .map_err(sql)?;
    Ok(db)
}

fn accept(db: &Connection, p: Part) -> Result<Option<Value>> {
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    if !valid_thread_id(&p.thread)
        || uuid::Uuid::try_parse(&p.id).is_err()
        || !matches!(p.role.as_str(), "user" | "assistant" | "user.queuedForMac")
        || OffsetDateTime::parse(&p.at, &Rfc3339).is_err()
    {
        return Err(Failure("invalid chat history metadata"));
    }
    let bytes = STANDARD
        .decode(p.bytes)
        .map_err(|_| Failure("invalid chat history chunk"))?;
    if bytes.len() > CHUNK as usize || (!p.last && bytes.len() != CHUNK as usize) {
        return Err(Failure("invalid chat history chunk length"));
    }
    if p.offset == 0 {
        db.execute(
            "INSERT OR IGNORE INTO history VALUES (?1,?2,?3,?4,X'',0)",
            params![p.thread, p.id, p.role, p.at],
        )
        .map_err(sql)?;
    }
    let (len, complete, prior, role, at): (u32,bool,Vec<u8>,String,String) = db.query_row(
        "SELECT length(body),complete,coalesce(substr(body,?3+1,?4),X''),role,at FROM history WHERE thread=?1 AND id=?2",
        params![p.thread,p.id,p.offset,bytes.len() as u32], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).map_err(sql)?;
    if role != p.role || at != p.at || p.offset > len {
        return Err(Failure("history identity conflict"));
    }
    if p.offset < len || complete {
        if prior != bytes || (p.last && p.offset + bytes.len() as u32 != len) {
            return Err(Failure("history replay conflict"));
        }
        return Ok(None);
    } else {
        db.execute("UPDATE history SET body=cast(body || ?3 as blob),complete=?4 WHERE thread=?1 AND id=?2",
            params![p.thread,p.id,bytes,p.last]).map_err(sql)?;
    }
    Ok(p.last
        .then(|| json!({"kind":"refresh","thread":p.thread,"id":p.id})))
}

pub(super) async fn exchange(State(s): State<App>, Json(page): Json<Page>) -> Result<Json<Value>> {
    if s.owner == "local" {
        return Err(Failure("sign in to sync chat history"));
    }
    tokio::task::spawn_blocking(move || exchange_page(s, page))
        .await
        .map_err(|_| Failure("chat sync interrupted"))?
}

/// One whole message as it is saved here, before it is cut into parts.
struct Stored {
    thread: String,
    id: String,
    role: String,
    at: String,
    body: Vec<u8>,
}

pub(super) fn exchange_page(s: App, page: Page) -> Result<Json<Value>> {
    let mut db = open(&s.state)?;
    // Read the same engine projection as activity_days, and the messages Arca started. Never
    // mutate either.
    let attach = |file: PathBuf, name: &str| -> Result<bool> {
        if !file.try_exists()? {
            return Ok(false);
        }
        let mut uri = url::Url::from_file_path(file).map_err(|_| Failure("invalid chat path"))?;
        uri.set_query(Some("mode=ro"));
        db.execute(&format!("ATTACH DATABASE ?1 AS {name}"), [uri.as_str()])
            .map_err(sql)?;
        Ok(true)
    };
    let has_native = attach(s.state.join("engine/userdata/statev2.sqlite"), "engine")?;
    let has_own = has_native && attach(s.state.join("briefings.sqlite3"), "briefings")?;
    let main = captain::load(&s.state).main;
    let tx = db.transaction().map_err(sql)?;
    let changed = page
        .part
        .map(|part| accept(&tx, part))
        .transpose()?
        .flatten();
    let mut c = page.cursor.unwrap_or_default();
    // Distinct prefixes preserve native message identifiers and origin on replay.
    let mut source = String::from(
        "SELECT thread,'p:' || id AS mid, role, at, body FROM history WHERE complete=1",
    );
    if has_native {
        source.push_str(
            " UNION ALL SELECT m.thread_id,'m:' || m.message_id,m.role,m.created_at,
                cast(json_extract(m.payload_json,'$.text') AS blob)
                FROM engine.orchestration_v2_projection_messages m
                JOIN engine.orchestration_v2_projection_threads t ON t.thread_id=m.thread_id
                LEFT JOIN engine.orchestration_v2_projection_runs r ON r.run_id=m.run_id
                WHERE t.deleted_at IS NULL AND t.archived_at IS NULL
                AND m.thread_id NOT IN (SELECT value FROM json_each(?4))
                AND length(m.thread_id)=64 AND m.streaming=0 AND m.role IN ('user','assistant')
                AND coalesce(json_extract(t.payload_json,'$.createdBy'),'user')!='system'
                AND coalesce(r.status,'') NOT IN ('rolled_back','cancelled','queued')
                AND NOT (m.role='user' AND json_extract(m.payload_json,'$.createdBy') IS 'agent'
                  AND json_extract(m.payload_json,'$.creationSource') IS 'server')",
        );
    }
    if has_own {
        source.push_str(
            " UNION ALL SELECT a.thread,'a:' || a.id,'assistant',
                strftime('%Y-%m-%dT%H:%M:%fZ',a.created_at/1000.0,'unixepoch'),cast(a.markdown AS blob)
                FROM briefings.arca_messages a
                JOIN engine.orchestration_v2_projection_threads t ON t.thread_id=a.thread
                WHERE t.deleted_at IS NULL AND t.archived_at IS NULL AND length(a.thread)=64",
        );
    }
    let query = format!(
        "SELECT thread,mid,role,at,coalesce(body,X'') FROM ({source})
            WHERE (thread,mid)>(?1,?2) OR ((thread,mid)=(?1,?2) AND ?3>0) ORDER BY thread,mid LIMIT 1"
    );
    let hidden = json!(s.hidden()).to_string();
    let next = |c: &Cursor| -> Result<Option<Stored>> {
        let mut stmt = tx.prepare(&query).map_err(sql)?;
        stmt.raw_bind_parameter(1, &c.thread).map_err(sql)?;
        stmt.raw_bind_parameter(2, &c.id).map_err(sql)?;
        stmt.raw_bind_parameter(3, c.offset).map_err(sql)?;
        if has_native {
            stmt.raw_bind_parameter(4, &hidden).map_err(sql)?;
        }
        let mut rows = stmt.raw_query();
        let Some(row) = rows.next().map_err(sql)? else {
            return Ok(None);
        };
        let field = |i| row.get(i).map_err(sql);
        Ok(Some(Stored {
            thread: field(0)?,
            id: field(1)?,
            role: field(2)?,
            at: field(3)?,
            body: row.get(4).map_err(sql)?,
        }))
    };
    let response = loop {
        let Some(Stored {
            thread,
            id,
            role,
            at,
            mut body,
        }) = next(&c)?
        else {
            break json!({});
        };
        if id.starts_with("m:") {
            // The phone keeps what a chat shows: neither the context Arca put before a message nor
            // the blocks a reply carries for the daemon.
            let main = main.as_deref() == Some(thread.as_str());
            let text = shown_in(main, &role, &String::from_utf8_lossy(&body));
            body = if role == "assistant" {
                agent_loop::without_connect(&text)
            } else {
                text
            }
            .into_bytes();
            if body.is_empty() && role == "assistant" {
                c = Cursor {
                    thread,
                    id,
                    offset: 0,
                };
                continue;
            }
        }
        let same = thread == c.thread && id == c.id;
        let start = if same { c.offset as usize } else { 0 }.min(body.len());
        let end = (start + CHUNK as usize).min(body.len());
        let last = end == body.len();
        let part = Part {
            thread: thread.clone(),
            id: id.clone(),
            role,
            at,
            offset: start as u32,
            bytes: STANDARD.encode(&body[start..end]),
            last,
        };
        let offset = if last { 0 } else { end as u32 };
        break json!({"part":part,"cursor":Cursor {thread,id,offset}});
    };
    tx.commit().map_err(sql)?;
    if let Some(signal) = changed {
        println!("chat-event {signal}");
    }
    Ok(Json(response))
}

pub(super) fn phone_messages(state: &FsPath, id: &str) -> Result<Vec<Value>> {
    if !state.join("chat-library.sqlite").try_exists()? {
        return Ok(vec![]);
    }
    let db = open(state)?;
    db.prepare("SELECT id,role,at,cast(body as text) FROM history WHERE thread=?1 AND complete=1 ORDER BY at,id")
        .map_err(sql)?.query_map([id], |r| {
            let role: String = r.get(1)?;
            Ok(json!({"id":r.get::<_,String>(0)?,"role":if role=="assistant" {"assistant"} else {"user"},
                "createdAt":r.get::<_,String>(2)?,"markdown":r.get::<_,String>(3)?}))
        }).map_err(sql)?.collect::<rusqlite::Result<_>>().map_err(sql)
}

pub(super) fn sidebar(state: &FsPath) -> Result<Vec<Value>> {
    if !state.join("chat-library.sqlite").try_exists()? {
        return Ok(vec![]);
    }
    let db = open(state)?;
    db.prepare("SELECT thread,min(at),max(at),(SELECT substr(cast(body as text),1,80) FROM history h WHERE h.thread=x.thread AND complete=1 ORDER BY at,id LIMIT 1)
        FROM history x WHERE complete=1 GROUP BY thread").map_err(sql)?.query_map([], |r|
        Ok(json!({"id":r.get::<_,String>(0)?,"createdAt":r.get::<_,String>(1)?,"updatedAt":r.get::<_,String>(2)?,
            "title":r.get::<_,String>(3)?,"messages":[],"status":"idle"}))).map_err(sql)?.collect::<rusqlite::Result<_>>().map_err(sql)
}

pub(super) fn has_engine_thread(state: &FsPath, id: &str) -> Result<bool> {
    let Some(db) = saved::open(state)? else {
        return Ok(false);
    };
    if !saved::has_table(&db, "orchestration_v2_projection_threads")? {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM orchestration_v2_projection_threads WHERE thread_id=?1)",
        [id],
        |r| r.get(0),
    )
    .map_err(sql)
}

/// Materialize a regular engine thread only when the person actually sends a
/// follow-up from the Mac. Passive history sync needs no installed provider.
pub(super) async fn prepare_continuation(
    s: &App,
    id: &str,
    selection: Option<&Selection>,
) -> Result<()> {
    if !s.state.join("chat-library.sqlite").try_exists()? || has_engine_thread(&s.state, id)? {
        return Ok(());
    }
    let rows = phone_messages(&s.state, id)?;
    let Some(first) = rows.first() else {
        return Ok(());
    };
    let rpc = s.rpc().await?;
    let mut own = Selection::default();
    let wanted = match agent_loop::pick_for(&s.state, id, selection) {
        Some(theirs) => {
            theirs.choose(&mut own);
            &own
        }
        None => selection.unwrap_or(&own),
    };
    let (model, mode) = choose(&rpc, wanted).await?;
    let project = rpc.unary("projects.ensureScratch", &json!({})).await?;
    let title: String = first["markdown"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(80)
        .collect();
    rpc.unary("orchestration.launchThread",&json!({"commandId":format!("phone-{id}"),"threadId":id,"reuseExistingThread":true,
        "projectId":project["projectId"],"title":if title.trim().is_empty() {"iPhone"} else {title.trim()},
        "modelSelection":model,"runtimeMode":mode,"interactionMode":"default","workspaceStrategy":{"type":"root"},"creationSource":"mobile"})).await?;
    Ok(())
}
