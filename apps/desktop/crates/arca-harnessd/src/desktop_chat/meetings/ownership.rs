//! Conservative ownership decisions for meeting promises.

use super::{Meetings, Segment, notes};
use crate::desktop_chat::{agent_loop::is_owner, briefing::records};
use arca_brain::{BrainStore, EntityKind, PromiseStatus, SourceSpan};

pub(in crate::desktop_chat) const KIND: &str = "promise_owner";

pub(super) fn names(s: &Meetings) -> Vec<String> {
    let settings = s
        .chat
        .briefing
        .settings()
        .map(|(_, settings)| settings)
        .unwrap_or_default();
    records::owner_names(&s.chat.state, &s.chat.memory, &settings)
}

pub(super) fn candidate(who: &str, names: &[String]) -> bool {
    is_owner(who, "") || names.iter().any(|name| is_owner(who, name))
}

pub(super) fn unassigned(brain: &BrainStore) -> super::Result<String> {
    brain
        .create_entity(
            &notes::commit("ownership/unassigned", "Unassigned"),
            EntityKind::Topic,
            "Unassigned",
        )
        .map(|row| row.value.id)
        .map_err(notes::brain_error)
}

pub(super) fn ask(brain: &BrainStore, promise: &str, reason: &str) -> super::Result<()> {
    brain
        .open_review(
            &notes::commit(&format!("ownership/{promise}/ask"), reason),
            KIND,
            promise,
            reason,
        )
        .map(|_| ())
        .map_err(notes::brain_error)
}

pub(super) fn backfill(s: &Meetings) -> super::Result<()> {
    let names = names(s);
    let marker = s.dir.join("promise-ownership-v1.json");
    if names.is_empty() || marker.exists() {
        return Ok(());
    }
    let brain = s.brain();
    for p in brain.list_promises(None).map_err(notes::brain_error)? {
        if p.status != PromiseStatus::Open || p.promisor_id == s.chat.memory.owner {
            continue;
        }
        let Some((id, _)) = p.commitment_key.split_once("/promise/") else {
            continue;
        };
        let Ok(id) = super::Uuid::parse_str(id) else {
            continue;
        };
        let Ok(meeting) = s.get(id) else { continue };
        if meeting.is_swift_import() || !super::sync::locally_authored(&meeting) {
            continue;
        }
        let person = brain
            .get_entity(&p.promisor_id)
            .map_err(notes::brain_error)?;
        if person.kind != EntityKind::Person || !candidate(&person.display_name, &names) {
            continue;
        }
        let lines: Vec<_> = meeting.segments.iter().map(Line::from).collect();
        let cited = match p.source_span {
            SourceSpan::Audio { start_ms, end_ms } => {
                let mut matches = meeting
                    .segments
                    .iter()
                    .filter(|seg| seg.start_ms == start_ms && seg.end_ms == end_ms);
                let first = matches.next();
                first.filter(|_| matches.next().is_none()).map(Line::from)
            }
            _ => None,
        };
        let who = match decide(&person.display_name, &names, cited, &lines, None) {
            Decision::Mine => s.chat.memory.owner.clone(),
            Decision::Ask(reason) => {
                ask(brain, &p.id, reason)?;
                unassigned(brain)?
            }
        };
        brain
            .change_promisor(
                &notes::commit(&format!("ownership/{}/backfill", p.id), &who),
                &p.id,
                &who,
            )
            .map_err(notes::brain_error)?;
    }
    super::write(&marker, &true)
}

impl<'a> From<&'a Segment> for Line<'a> {
    fn from(segment: &'a Segment) -> Self {
        Self {
            text: &segment.text,
            channel: match segment.channel.as_deref() {
                Some("mic" | "microphone") => Channel::Microphone,
                Some("system") => Channel::System,
                _ => Channel::Other,
            },
            at_ms: segment.start_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Decision {
    Mine,
    Ask(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Channel {
    Microphone,
    System,
    Other,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Line<'a> {
    pub text: &'a str,
    pub channel: Channel,
    pub at_ms: i64,
}

/// Decide whether a cited promise was spoken by the account owner.
/// `owner_voice` is supplied by the speaker-number pipeline when available.
pub(super) fn decide(
    who: &str,
    owner_names: &[String],
    cited: Option<Line<'_>>,
    lines: &[Line<'_>],
    owner_voice: Option<bool>,
) -> Decision {
    if who.trim().is_empty() || !candidate(who, owner_names) {
        return Decision::Ask("the promise names someone else");
    }
    let Some(cited) = cited else {
        return Decision::Ask("the promise has no cited line");
    };
    let normalized_citation = normalized(cited.text);
    if cited.channel != Channel::Microphone
        || normalized_citation.len() < 8
        || owner_voice == Some(false)
    {
        return Decision::Ask("the cited line does not establish the owner's voice");
    }
    if owner_voice == Some(true) {
        return Decision::Mine;
    }
    let system = lines.iter().filter(|line| line.channel == Channel::System);
    let microphone_count = lines
        .iter()
        .filter(|line| line.channel == Channel::Microphone)
        .count();
    let distinct = system
        .map(|line| normalized(line.text))
        .filter(|line| line.len() >= 8)
        .collect::<std::collections::HashSet<_>>()
        .len();
    let call = distinct >= 20
        && microphone_count > 0
        && (distinct as f64 / microphone_count as f64) >= 0.15;
    if !call {
        return Decision::Ask("the recording does not prove a separate call");
    }
    if lines.iter().any(|line| {
        line.channel == Channel::System
            && normalized(line.text).len() >= 6
            && line.at_ms.abs_diff(cited.at_ms) <= 8_000
            && echo(&normalized_citation, &normalized(line.text))
    }) {
        return Decision::Ask("the microphone line is echoed from the system channel");
    }
    Decision::Mine
}

#[cfg(test)]
pub(super) fn phone_decide(voice_count: usize) -> Decision {
    match voice_count {
        1 => Decision::Mine,
        _ => Decision::Ask("the phone recording does not establish a single voice"),
    }
}

fn normalized(text: &str) -> Vec<char> {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn echo(a: &[char], b: &[char]) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    // Each character in a matching block of three or more is in a matching trigram.
    let trigrams: std::collections::HashSet<_> = long.windows(3).collect();
    let mut covered = 0;
    let mut end = 0;
    for (i, window) in short.windows(3).enumerate() {
        if trigrams.contains(window) {
            covered += i + 3 - end.max(i);
            end = i + 3;
        }
    }
    covered * 5 >= short.len() * 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        vec!["Dana Lee".into()]
    }
    fn call_lines() -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for i in 0..20 {
            lines.push(Line {
                text: Box::leak(format!("system evidence line number {i}").into_boxed_str()),
                channel: Channel::System,
                at_ms: i * 100,
            });
        }
        lines.push(Line {
            text: "I will send the draft tomorrow",
            channel: Channel::Microphone,
            at_ms: 10_000,
        });
        lines
    }

    #[test]
    fn repeated_system_lines_do_not_make_a_call() {
        let lines = (0..30)
            .map(|_| Line {
                text: "invented silence line",
                channel: Channel::System,
                at_ms: 0,
            })
            .collect::<Vec<_>>();
        assert!(matches!(
            decide(
                "Dana",
                &names(),
                Some(Line {
                    text: "I will do it",
                    channel: Channel::Microphone,
                    at_ms: 0
                }),
                &lines,
                None
            ),
            Decision::Ask(_)
        ));
    }

    #[test]
    fn microphone_line_is_mine_and_echo_is_not() {
        let lines = call_lines();
        assert_eq!(
            decide("Dana", &names(), Some(lines[20]), &lines, None),
            Decision::Mine
        );
        let mut echoed = lines.clone();
        echoed.push(Line {
            text: "I will send the draft tomorrow",
            channel: Channel::System,
            at_ms: 10_100,
        });
        assert!(matches!(
            decide("Dana", &names(), Some(echoed[20]), &echoed, None),
            Decision::Ask(_)
        ));
    }

    #[test]
    fn phone_requires_one_voice() {
        assert_eq!(phone_decide(1), Decision::Mine);
        assert!(matches!(phone_decide(2), Decision::Ask(_)));
        assert!(matches!(phone_decide(0), Decision::Ask(_)));
    }
}
