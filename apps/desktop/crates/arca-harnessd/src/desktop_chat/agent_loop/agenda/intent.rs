//! Shared by the daemon and the offline-labelled subscription evaluation.
use jiff::{ToSpan, Zoned};
use serde::Deserialize;

/// Anchored questions only. A quoted request, free-form text or an unsupported date must not read.
pub fn day(text: &str, weekday: i64) -> Option<i64> {
    use std::sync::LazyLock;
    static QUESTION: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
        r"(?i)^(?:",
        r"(?:what(?:['’]s|[ ]is)[ ]on|show(?:[ ]me)?|check)[ ]my[ ](?:calendar|schedule|agenda|meetings)(?:[ ](?:for[ ])?(?:today|tomorrow|the[ ]day[ ]after[ ]tomorrow|friday))?",
        r"|(?:(?:오늘|내일|모레|금요일에?)[ ]?(?:[내제][ ]?)?(?:일정|캘린더|스케줄)에?[ ]?뭐[ ]?있어(?:요)?)",
        r"|(?:(?:오늘|내일|모레|금요일에?)[ ]?)?[내제][ ]?(?:일정|캘린더|스케줄)(?:[ ]?(?:알려|보여|확인해)[ ]?(?:줘|주세요))?",
        r")[?？.!]?$|^(?:am[ ]i[ ]free[ ](?:today|tomorrow|the[ ]day[ ]after[ ]tomorrow|friday)",
        r"|(?:오늘|내일|모레|금요일에?)[ ]?[나저][ ]?(?:시간[ ]?돼|한가해)(?:요)?)[?？]$"
    )).unwrap()
    });
    let text = text.trim().to_lowercase();
    if !QUESTION.is_match(&text) {
        return None;
    }
    Some(
        if text.contains("모레") || text.contains("day after tomorrow") {
            2
        } else if text.contains("내일") || text.contains("tomorrow") {
            1
        } else if text.contains("금요일") || text.contains("friday") {
            (5 - weekday).rem_euclid(7)
        } else {
            0
        },
    )
}

pub const LIMIT: std::time::Duration = std::time::Duration::from_secs(4);

/// Filter only. A match here never grants access.
fn candidate(text: &str) -> bool {
    if text.len() > 1000 || text.contains(['\n', '<', '>', '{', '}', '"', '“', '”']) {
        return false;
    }
    let lower = text.to_lowercase();
    let compact: String = lower.split_whitespace().collect();
    // A date in a weather query, meeting recap or quotation is not a
    // reason to send the message for a second model call.
    if [
        "날씨",
        "회의록",
        "회의에서뭐",
        "번역",
        "일정한",
        "스케줄링",
        "라고답장",
    ]
    .iter()
    .any(|term| compact.contains(term))
        || [
            "weather",
            "meeting minutes",
            "what did we say",
            "translate ",
            "summarize this email",
        ]
        .iter()
        .any(|term| lower.contains(term))
    {
        return false;
    }
    if ["시간돼", "한가해"].iter().any(|x| compact.contains(x))
        && !(text.ends_with(['?', '？'])
            && ["나", "저", "내시간", "제시간"]
                .iter()
                .any(|x| compact.contains(x)))
    {
        return false;
    }
    [
        "일정",
        "스케줄",
        "캘린더",
        "약속",
        "미팅",
        "회의",
        "시간",
        "오늘",
        "내일",
        "모레",
        "요일",
        "이번주",
        "다음주",
        "주말",
        "한가",
        "비어",
        "바빠",
        "비는",
    ]
    .iter()
    .any(|w| compact.contains(w))
        || lower.split(|c: char| !c.is_alphabetic()).any(|w| {
            matches!(
                w,
                "calendar"
                    | "schedule"
                    | "agenda"
                    | "event"
                    | "events"
                    | "meeting"
                    | "meetings"
                    | "appointment"
                    | "appointments"
                    | "call"
                    | "calls"
                    | "plans"
                    | "availability"
                    | "free"
                    | "available"
                    | "booked"
                    | "busy"
                    | "today"
                    | "tomorrow"
                    | "tonight"
                    | "morning"
                    | "afternoon"
                    | "evening"
                    | "week"
                    | "weekend"
                    | "monday"
                    | "tuesday"
                    | "wednesday"
                    | "thursday"
                    | "friday"
                    | "saturday"
                    | "sunday"
            )
        })
        || lower.contains("my day")
}

pub enum Plan {
    Skip,
    Read(i64, i64),
    Ask(String),
}

pub fn plan(text: &str, today: &Zoned) -> Plan {
    let weekday = today.weekday().to_monday_one_offset() as i64;
    if let Some(d) = day(text, weekday) {
        return Plan::Read(d, d);
    }
    if !candidate(text.trim()) {
        return Plan::Skip;
    }
    Plan::Ask(format!(
        "{}\nToday {} ({:?}), zone {}. Message: {}",
        include_str!("calendar-intent.txt").trim(),
        today.date(),
        today.weekday(),
        today.time_zone().iana_name().unwrap_or("local"),
        serde_json::json!(text)
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Days {
    read: bool,
    start: i64,
    end: i64,
}

pub fn parse(reply: &str) -> Result<Option<(i64, i64)>, ()> {
    if !reply.trim_start().starts_with('{') {
        return Err(());
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Next {
        read: bool,
        next: bool,
    }
    if let Ok(next) = serde_json::from_str::<Next>(reply) {
        return (next.read && next.next).then_some(Some((0, 13))).ok_or(());
    }
    let Days { read, start, end } = serde_json::from_str(reply).map_err(|_| ())?;
    match (read, start, end) {
        (false, 0, 0) => Ok(None),
        (true, 0..=60, 0..=60) if (0..14).contains(&(end - start)) => Ok(Some((start, end))),
        _ => Err(()),
    }
}

pub fn range(today: &Zoned, (first, last): (i64, i64)) -> Option<(i64, i64)> {
    let at = |offset: i64| {
        Some(
            today
                .checked_add(offset.days())
                .ok()?
                .start_of_day()
                .ok()?
                .timestamp()
                .as_millisecond(),
        )
    };
    Some((at(first)?, at(last + 1)?))
}
