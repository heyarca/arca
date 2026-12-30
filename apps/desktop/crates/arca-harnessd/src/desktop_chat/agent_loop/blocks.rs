//! The text conventions of the agent loop: the quiet marker, the `arca-task` block that hands work
//! off, and the `arca-choice` block other chats draw as buttons. Everything here is a pure function
//! over message text, so the chat view, the phone and history sync hide the same things.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The whole answer when an event has nothing worth saying.
pub(in crate::desktop_chat) const QUIET: &str = "[[quiet]]";
const TASK: &str = "```arca-task";
const PROMISE: &str = "```arca-promise";
const CHOICE: &str = "```arca-choice";
const CONNECT: &str = "```arca-connect";
pub(super) const MAX_TASKS: usize = 3;

/// One reason Arca spoke first, as the small line above its message names it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(in crate::desktop_chat) struct Reason {
    /// "recording", "morning", "deadline" or "task".
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A task's end ("done" or "failed") or what a recording produced ("notes" or "transcript").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
}

/// Whether the answer to an event asked to stay hidden. Models wrap the marker in quotes, bold or
/// a code span, and may add a remark after it that is not meant for the person.
pub(in crate::desktop_chat) fn is_quiet(reply: &str) -> bool {
    reply
        .trim_start_matches(|c: char| c.is_whitespace() || "`*_\"'".contains(c))
        .to_ascii_lowercase()
        .starts_with(QUIET)
}

/// Work the main chat hands to its own thread.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop_chat) struct TaskBlock {
    /// Empty only when it continues an earlier task, which has a title already.
    pub title: String,
    pub emoji: Option<String>,
    pub task: String,
    pub project: Option<String>,
    pub kind: Kind,
    /// An earlier task to go on with, by id or title.
    pub continues: Option<String>,
}

/// What kind of work a task is; the daemon picks the model from it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(in crate::desktop_chat) enum Kind {
    #[default]
    Routine,
    Hard,
    Ui,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Routine, Self::Hard, Self::Ui];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Routine => "routine",
            Self::Hard => "hard",
            Self::Ui => "ui",
        }
    }
    pub fn parse(value: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|k| value == Some(k.as_str()))
            .unwrap_or_default()
    }
}

fn field(value: &Value, max: usize) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty() && text.chars().count() <= max).then(|| text.to_owned())
}

fn decode(body: &str) -> Option<TaskBlock> {
    let v: Value = serde_json::from_str(body.trim()).ok()?;
    let title = v["title"].as_str().unwrap_or_default();
    let title: String = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    let emoji = field(&v["emoji"], 16)
        .filter(|e| !e.is_ascii() && !e.chars().any(|c| c.is_control() || c.is_whitespace()));
    let block = TaskBlock {
        title: title.trim().to_owned(),
        emoji,
        task: field(&v["task"], 8000)?,
        project: field(&v["project"], 200),
        kind: Kind::parse(v["kind"].as_str()),
        continues: field(&v["continue"], 200),
    };
    (!block.title.is_empty() || block.continues.is_some()).then_some(block)
}

/// Byte ranges of the blocks one fence opens, each from the start of the opening fence's line to
/// the end of its closing fence (or the end of the text while the reply is still arriving), with
/// the block's body once it is whole.
fn spans<'a>(reply: &'a str, fence: &str) -> Vec<(usize, usize, Option<&'a str>)> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(found) = reply[at..].find(fence) {
        let start = at + found;
        let line_start = reply[..start].rfind('\n').map_or(0, |i| i + 1);
        let after = start + fence.len();
        // The fence opens a line of its own; anything else is prose that mentions the block.
        if !reply[line_start..start].trim().is_empty()
            || !reply[after..]
                .chars()
                .next()
                .is_none_or(|c| c == '\n' || c == '\r' || c == ' ')
        {
            at = after;
            continue;
        }
        // JSON strings escape newlines, so the first line that is only a fence closes the block.
        let mut end = None;
        let mut offset = after;
        for line in reply[after..].split_inclusive('\n') {
            if line.trim() == "```" {
                end = Some((offset, offset + line.len()));
                break;
            }
            offset += line.len();
        }
        match end {
            Some((body_end, close)) => {
                out.push((line_start, close, Some(&reply[after..body_end])));
                at = close;
            }
            None => {
                out.push((line_start, reply.len(), None));
                break;
            }
        }
    }
    out
}

/// The complete tasks a finished reply hands off, at most three. A block that is not the expected
/// JSON hands off nothing.
pub(in crate::desktop_chat) fn task_blocks(reply: &str) -> Vec<TaskBlock> {
    spans(reply, TASK)
        .into_iter()
        .filter_map(|(_, _, body)| decode(body?))
        .take(MAX_TASKS)
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    pub id: String,
    action: String,
    until: Option<String>,
}

impl Answer {
    pub fn action(
        &self,
        now: i64,
        zone: &jiff::tz::TimeZone,
    ) -> Option<super::super::todos::StateAction> {
        use super::super::{
            briefing::schedule,
            todos::{MAX_SNOOZE_MS, StateAction},
        };
        match (self.action.as_str(), self.until.as_deref()) {
            ("done", None) => Some(StateAction::Done),
            ("drop", None) => Some(StateAction::Discard),
            ("snooze", Some(date)) if date.len() == 10 => {
                let day = date.parse::<jiff::civil::Date>().ok()?;
                let at = schedule::at_local(day, jiff::civil::Time::MIN, zone)
                    .ok()?
                    .timestamp()
                    .as_millisecond();
                (at > now && at <= now.saturating_add(MAX_SNOOZE_MS))
                    .then_some(StateAction::Snooze(at))
            }
            _ => None,
        }
    }
}

/// Only top-level trailing directives. A Markdown quote or a nested example is data. Work handed off
/// in the same reply may stand on either side.
pub(super) fn answers(reply: &str, input: &str) -> Vec<Answer> {
    let mut rest = String::with_capacity(reply.len());
    let mut at = 0;
    for (start, end, _) in spans(reply, TASK) {
        rest.push_str(&reply[at..start]);
        at = end;
    }
    rest.push_str(&reply[at..]);
    let reply = rest.as_str();
    let mut end = reply.len();
    let mut answers = vec![];
    for (start, close, body) in spans(reply, PROMISE).into_iter().rev() {
        if !reply[close..end].trim().is_empty()
            || !reply[start..].starts_with(PROMISE)
            || reply[..start]
                .lines()
                .filter(|line| {
                    line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~")
                })
                .count()
                % 2
                != 0
        {
            break;
        }
        end = start;
        if let Some(body) = body
            && let Ok(answer) = serde_json::from_str::<Answer>(body)
            && !answer.id.trim().is_empty()
            // The input includes transcript excerpts and the person's own pasted examples.
            && !input.contains(reply[start..close].trim())
        {
            answers.push(answer);
        }
    }
    answers.reverse();
    answers
}

/// A reply as every client shows it: no `arca-task` block, not even one still arriving, and no
/// quiet marker. A fence cut in the middle of its first line (`` ```arca-t ``) is held back too.
pub(in crate::desktop_chat) fn visible(reply: &str) -> String {
    let mut out = String::with_capacity(reply.len());
    let mut at = 0;
    let mut hidden = spans(reply, TASK);
    hidden.extend(spans(reply, PROMISE));
    hidden.sort_by_key(|span| span.0);
    for (start, end, _) in hidden {
        if start < at {
            continue;
        }
        out.push_str(&reply[at..start]);
        at = end;
    }
    out.push_str(&reply[at..]);
    let line = out.rfind('\n').map_or(0, |i| i + 1);
    let last = out[line..].trim_end();
    if last.len() >= "```arca-t".len() && (TASK.starts_with(last) || PROMISE.starts_with(last)) {
        out.truncate(line);
    }
    if out.contains(QUIET) {
        out = out.replace(QUIET, "");
    }
    // Only a removal leaves loose space at the end; other replies keep theirs byte for byte.
    if out.len() == reply.len() {
        out
    } else {
        out.trim().to_owned()
    }
}

/// A reply without its `arca-connect` blocks: the Mac window draws them as a card, and the phone
/// has no such card, so it shows the sentence before them and nothing else.
pub(in crate::desktop_chat) fn without_connect(reply: &str) -> String {
    spans(reply, CONNECT)
        .first()
        .map_or(reply, |(start, ..)| reply[..*start].trim_end())
        .to_owned()
}

/// A reply of the main chat, where the person answers in their own words: an `arca-choice` block
/// that still arrives reads as plain text instead of turning into buttons. One that is still
/// arriving is held back until it is whole. A single action right under an offer ("→ …") is that
/// offer once more, so it goes; options under a numbered list get no numbers of their own, so
/// "number 2" means one thing.
pub(in crate::desktop_chat) fn choices_as_text(reply: &str) -> String {
    let mut out = String::with_capacity(reply.len());
    let mut at = 0;
    for (start, end, body) in spans(reply, CHOICE) {
        out.push_str(&reply[at..start]);
        let offered = out.trim_end().lines().last();
        let offered = offered.is_some_and(|line| line.trim_start().starts_with('→'));
        let listed = out.lines().any(numbered);
        let text = body.and_then(|body| choice_text(body, listed));
        if let Some(text) = text.filter(|text| !(offered && text.starts_with('→'))) {
            out.push_str(&text);
            out.push('\n');
        }
        at = end;
    }
    out.push_str(&reply[at..]);
    if at == 0 {
        out
    } else {
        out.trim_end().to_owned()
    }
}

/// Whether the line starts an item of a numbered list that is not inside another item.
pub(super) fn numbered(line: &str) -> bool {
    let text = line.trim_start();
    let item = text.trim_start_matches(['*', '_']);
    let rest = item.trim_start_matches(|c: char| c.is_ascii_digit());
    let after = rest.strip_prefix(['.', ')']);
    line.len() - text.len() < 3
        && rest.len() < item.len()
        && after.is_some_and(|after| after.starts_with(char::is_whitespace))
}

/// `listed` is whether a numbered list stands above it already.
fn choice_text(body: &str, listed: bool) -> Option<String> {
    let v: Value = serde_json::from_str(body.trim()).ok()?;
    let label = |v: &Value| field(&v["label"], 400);
    if v["kind"] == "action" {
        return label(&v).map(|l| format!("→ {l}"));
    }
    let title = field(&v["title"], 300).unwrap_or_default();
    let labels = v["options"].as_array()?.iter().filter_map(label);
    if listed {
        let options = labels.collect::<Vec<_>>().join(" · ");
        return Some(format!("{title} {options}").trim().to_owned());
    }
    let options: Vec<String> = labels
        .enumerate()
        .map(|(i, l)| format!("{}. {l}", i + 1))
        .collect();
    Some(
        format!("{title}\n\n{}", options.join("\n"))
            .trim()
            .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: &str = "On it.\n\n```arca-task\n{\"title\":\"Compare plans\",\"emoji\":\"🔎\",\"task\":\"Read ```js\\ncode``` and compare\",\"project\":\"Site\",\"kind\":\"hard\"}\n```\n";

    #[test]
    fn the_quiet_marker_is_read_through_formatting_but_only_at_the_start() {
        for reply in [
            "[[quiet]]",
            " `[[quiet]]`\n",
            "**[[QUIET]]** nothing new",
            "\"[[quiet]]\"",
        ] {
            assert!(is_quiet(reply), "{reply:?}");
        }
        assert!(!is_quiet("Your report is due. [[quiet]]"));
        assert!(!is_quiet(""));
        assert_eq!(
            visible("Your report is due. [[quiet]]"),
            "Your report is due."
        );
    }

    #[test]
    fn a_task_block_is_read_whole_and_never_shown() {
        let tasks = task_blocks(BLOCK);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "Compare plans");
        assert_eq!(tasks[0].emoji.as_deref(), Some("🔎"));
        assert_eq!(tasks[0].kind, Kind::Hard);
        assert_eq!(tasks[0].project.as_deref(), Some("Site"));
        assert!(tasks[0].task.contains("```js"), "fences inside JSON stay");
        assert_eq!(visible(BLOCK), "On it.");
        // While it streams, no prefix of the reply shows any part of the block.
        for end in (0..BLOCK.len()).filter(|i| BLOCK.is_char_boundary(*i)) {
            let shown = visible(&BLOCK[..end]);
            assert!(!shown.contains("arca-t"), "{shown:?}");
            assert!(!shown.contains("title"), "{shown:?}");
        }
    }

    #[test]
    fn a_broken_block_is_hidden_and_hands_off_nothing() {
        let broken = "Sure.\n```arca-task\n{\"title\": }\n```";
        assert!(task_blocks(broken).is_empty());
        assert_eq!(visible(broken), "Sure.");
        let untitled = "```arca-task\n{\"title\":\"  \",\"task\":\"x\"}\n```";
        assert!(task_blocks(untitled).is_empty());
        let plain = "Use a ```arca-task block``` for that.";
        assert_eq!(visible(plain), plain, "a mention in prose stays");
        assert_eq!(visible("Code:\n```js\nx\n```\n"), "Code:\n```js\nx\n```\n");
    }

    #[test]
    fn a_follow_up_names_the_task_it_continues_and_needs_no_new_title() {
        let more =
            "```arca-task\n{\"continue\":\"Compare plans\",\"task\":\"Add yearly prices\"}\n```";
        let tasks = task_blocks(more);
        assert_eq!(tasks[0].continues.as_deref(), Some("Compare plans"));
        assert_eq!(tasks[0].title, "");
    }

    #[test]
    fn unknown_fields_fall_back_and_at_most_three_tasks_are_read() {
        let one = |i: usize| {
            format!(
                "```arca-task\n{{\"title\":\"T{i}\",\"task\":\"do\",\"emoji\":\"x\",\"kind\":\"huge\"}}\n```\n"
            )
        };
        let many: String = (0..5).map(one).collect();
        let tasks = task_blocks(&many);
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].emoji, None, "a letter is not an emoji");
        assert_eq!(tasks[0].kind, Kind::Routine);
        assert_eq!(visible(&many), "");
    }

    #[test]
    fn a_connect_block_stays_for_the_mac_card_and_is_left_out_for_the_phone() {
        let reply =
            "I need your calendar for that.\n\n```arca-connect\n{\"app\": \"GOOGLECALENDAR\"}\n```";
        assert_eq!(visible(reply), reply, "the Mac window reads it");
        assert_eq!(without_connect(reply), "I need your calendar for that.");
        assert_eq!(
            without_connect(&format!("{reply}\nExtra text")),
            "I need your calendar for that."
        );
        assert_eq!(
            without_connect("Use a ```arca-connect block``` here."),
            "Use a ```arca-connect block``` here."
        );
        assert_eq!(
            without_connect("Hold on\n```arca-connect\n{\"ap"),
            "Hold on",
            "still arriving"
        );
    }

    #[test]
    fn a_choice_block_reads_as_text_in_the_main_chat() {
        let reply = "Two are due.\n\n```arca-choice\n{\"kind\":\"choices\",\"title\":\"Which first?\",\"options\":[{\"label\":\"Draft the mail\"},{\"label\":\"Fix the page\"}]}\n```";
        assert_eq!(
            choices_as_text(reply),
            "Two are due.\n\nWhich first?\n\n1. Draft the mail\n2. Fix the page"
        );
        let one = "```arca-choice\n{\"kind\":\"action\",\"label\":\"Draft it\"}\n```\n";
        assert_eq!(choices_as_text(one), "→ Draft it");
        assert_eq!(
            choices_as_text(&format!("Due today.\n→ Want me to draft it?\n\n{one}")),
            "Due today.\n→ Want me to draft it?",
            "the same offer is not made twice"
        );
        for item in ["1. **Mail** due today.", "**1) Mail** due today."] {
            let listed = reply.replace("Two are due.", &format!("{item}\n→ Draft it?"));
            assert_eq!(
                choices_as_text(&listed),
                format!("{item}\n→ Draft it?\n\nWhich first? Draft the mail · Fix the page"),
                "one list has the numbers"
            );
        }
        assert_eq!(
            choices_as_text("Hold on\n```arca-choice\n{\"ki"),
            "Hold on",
            "a block still arriving waits"
        );
        assert_eq!(choices_as_text("No block here.\n"), "No block here.\n");
    }
}

#[cfg(test)]
mod snooze_tests {
    use super::Answer;

    #[test]
    fn chat_snoozes_use_the_same_limit_as_the_todo_endpoint() {
        let now = jiff::Timestamp::UNIX_EPOCH.as_millisecond();
        let action = |date: &str| {
            Answer {
                id: "promise".into(),
                action: "snooze".into(),
                until: Some(date.into()),
            }
            .action(now, &jiff::tz::TimeZone::UTC)
        };
        assert!(action("1971-01-02").is_some());
        assert!(action("1971-01-03").is_none());
    }
}
