use super::*;

const GUIDE: &str = include_str!("parallel-topics.txt");
const KO_GUIDE: &str = include_str!("ko-parallel-topics.txt");

pub(in crate::desktop_chat::meetings) async fn write<E, F, G>(
    prompt: String,
    indices: std::ops::Range<usize>,
    length: SummaryLength,
    limit: usize,
    main: impl FnOnce(String, std::ops::Range<usize>) -> F,
    topics: impl FnOnce(String) -> G,
) -> std::result::Result<Draft, E>
where
    F: Future<Output = std::result::Result<Draft, E>>,
    G: Future<Output = std::result::Result<String, E>>,
{
    let extra = topic_prompt(&prompt).filter(|text| text.len() <= limit);
    let Some(extra) = extra.filter(|_| !matches!(length, SummaryLength::Brief)) else {
        return main(prompt, indices).await;
    };
    let (draft, topics) = tokio::join!(main(prompt, indices), topics(extra));
    let mut draft = draft?;
    draft.additional_topics = topics.ok().and_then(|reply| parse_topics(&reply).ok());
    Ok(draft)
}

fn topic_prompt(prompt: &str) -> Option<String> {
    let rest = prompt.strip_prefix(super::GUIDE)?;
    let evidence = format!("{EVIDENCE} {INSTRUCTION}\n");
    let rest = rest.strip_prefix(&evidence)?;
    let (local, transcript) = if let Some(rest) = rest.strip_prefix(super::KO_GUIDE) {
        (KO_GUIDE, rest)
    } else {
        ("", rest)
    };
    Some(format!("{GUIDE}{local}{transcript}"))
}

#[derive(Deserialize)]
struct Topics {
    topics: Vec<Topic>,
}

fn parse_topics(reply: &str) -> Result<Vec<Topic>> {
    let text = reply.trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|value| value.trim_end().strip_suffix("```"))
        .unwrap_or(text);
    let Topics { mut topics } = serde_json::from_str(text)
        .map_err(|_| Failure("assistant returned invalid meeting topics"))?;
    topics.retain(|t| !open_questions(&t.title) && !t.body.trim().is_empty());
    if topics.is_empty() {
        return Err(Failure("assistant returned no meeting topics"));
    }
    Ok(topics)
}

fn open_questions(title: &str) -> bool {
    matches!(
        title
            .trim()
            .trim_end_matches([':', '?'])
            .to_ascii_lowercase()
            .as_str(),
        "open questions"
            | "open question"
            | "unresolved questions"
            | "확인할 점"
            | "미결 사항"
            | "미정 사항"
    )
}

pub(super) fn replace_topics(notes: &mut Notes, mut topics: Vec<Topic>) {
    for question in notes.topics.drain(..).filter(|t| open_questions(&t.title)) {
        // No topic lines carry evidence IDs. Keep them for review instead of
        // treating matching words as a citation.
        if !question.body.trim().is_empty() {
            topics.push(question);
        }
    }
    notes.topics = topics;
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = r#"{"title":"Review","tldr":"Reviewed","topics":[{"title":"Existing topic","body":"A fact."},{"title":"Open questions","body":"Which plan ships?"}],"decisions":[],"promises":[]}"#;
    const TOPICS: &str = r#"{"topics":[{"title":"New topic","body":"More detail."}]}"#;

    fn prompt() -> String {
        format!(
            "{}{EVIDENCE} {INSTRUCTION}\nLocal meeting date 2026-12-30. Transcript JSON: []",
            super::super::GUIDE
        )
    }

    async fn main_note(text: String, indices: std::ops::Range<usize>) -> Result<Draft> {
        assert_eq!(text, prompt());
        parse_note_text(NOTE, indices)
    }

    #[tokio::test]
    async fn topic_failure_retains_the_complete_main_note() {
        let draft = write(
            prompt(),
            0..1,
            SummaryLength::Standard,
            128 * 1024,
            main_note,
            |_| async { Err(Failure("offline")) },
        )
        .await
        .unwrap();
        assert!(draft.additional_topics.is_none());
        assert_eq!(draft.notes.tldr, "Reviewed");
        assert_eq!(draft.notes.topics.len(), 2);
    }

    #[tokio::test]
    async fn main_failure_cannot_return_topics_alone() {
        let result = write(
            prompt(),
            0..1,
            SummaryLength::Standard,
            128 * 1024,
            |_, _| async { Err(Failure("offline")) },
            |_| async { Ok(TOPICS.into()) },
        )
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn topic_success_keeps_main_open_questions() {
        let mut draft = write(
            prompt(),
            0..1,
            SummaryLength::Standard,
            128 * 1024,
            main_note,
            |text| async move {
                assert!(text.starts_with(GUIDE));
                Ok(TOPICS.into())
            },
        )
        .await
        .unwrap();
        replace_topics(&mut draft.notes, draft.additional_topics.take().unwrap());
        assert_eq!(draft.notes.topics[0].title, "New topic");
        assert_eq!(draft.notes.topics[1].body, "Which plan ships?");
    }

    #[tokio::test]
    async fn standard_and_detailed_keep_the_original_main_prompt() {
        for length in [SummaryLength::Standard, SummaryLength::Detailed] {
            let mut original = prompt();
            length.apply(&mut original, 128 * 1024);
            let draft = write(
                original.clone(),
                0..1,
                length,
                128 * 1024,
                |text, indices| async move {
                    assert_eq!(text, original);
                    parse_note_text(NOTE, indices)
                },
                |_| async { Ok(TOPICS.into()) },
            )
            .await
            .unwrap();
            assert!(draft.additional_topics.is_some());
        }
    }

    #[tokio::test]
    async fn brief_passes_the_original_prompt_and_skips_topics() {
        let draft = write(
            prompt(),
            0..1,
            SummaryLength::Brief,
            128 * 1024,
            |text, indices| async move {
                assert_eq!(text, prompt());
                parse_note_text(NOTE, indices)
            },
            |_| async { panic!("Brief must send one call") },
        )
        .await
        .unwrap();
        assert!(draft.additional_topics.is_none());
    }
}
