//! Shared by the daemon and the offline-labelled subscription evaluation.
use jiff::{ToSpan, Zoned};
use serde::Deserialize;

/// Anchored questions only. A quoted request, free-form text or an unsupported date must not read.
fn shortcut(text: &str) -> bool {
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
    QUESTION.is_match(text.trim())
}

pub fn possible(text: &str) -> bool {
    shortcut(text) || candidate(text.trim())
}

pub fn day(text: &str, weekday: i64) -> Option<i64> {
    if !shortcut(text) {
        return None;
    }
    let text = text.trim().to_lowercase();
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
    let has = |terms: &[&str]| terms.iter().any(|word| compact.contains(word));
    let english = |terms: &[&str]| terms.iter().any(|word| lower.contains(word));
    // Talking about an event (or writing about one) is not looking it up.
    if has(&[
        "날씨",
        "회의록",
        "미팅노트",
        "녹취",
        "회의에서",
        "번역",
        "할일정리",
        "한일정리",
        "스케줄링",
        "라고답장",
        "만들어",
        "작성",
        "써줘",
        "추천",
        "준비",
        "바꿔",
        "정해줘",
        "잡아줘",
        "캘린더앱",
        "일정표",
        "회의안건",
        "기록에서",
        "방법",
        "정리한",
        "하기로했어",
    ]) || english(&[
        "weather",
        "event handler",
        "check-in the file",
        "event loop",
        "to prepare",
        "notes from",
        "meeting recap",
        "meeting summary",
        "how should i ",
        "meeting minutes",
        "meeting notes",
        "transcript",
        "what did",
        "translate ",
        "summarize this email",
        "draft ",
        "write ",
        "prepare ",
        "schedule a ",
        "calendar app",
        "how do i ",
    ]) {
        return false;
    }

    let question = text.ends_with(['?', '？']);
    let korean_request = question
        || has(&[
            "알려",
            "보여",
            "확인",
            "봐줘",
            "봐주세요",
            "부탁",
            "읽어",
            "정리",
            "요약",
            "몇시",
            "몇개",
            "언제",
            "누구",
            "어디",
            "뭐있",
            "있나",
            "있지",
            "있어",
            "있니",
            "얼마나",
            "목록",
            "좀",
        ]);
    let personal = lower
        .split_whitespace()
        .any(|w| matches!(w, "나" | "저" | "내가" | "제가" | "난" | "저는" | "나는"))
        || has(&["내시간", "제시간", "나시간", "저시간", "나한가", "저한가"]);
    let dated = has(&[
        "오늘",
        "내일",
        "모레",
        "요일",
        "오전",
        "오후",
        "이번주",
        "다음주",
        "주말",
        "다음",
        "남은",
        "잡힌",
        "첫",
        "마지막",
        "가까운",
        "월",
        "일에",
    ]);
    if korean_request
        && (has(&[
            "일정",
            "스케줄",
            "캘린더",
            "약속",
            "내미팅",
            "내회의",
            "잡혀",
            "잡힌",
            "빈시간",
            "비는시간",
            "시간비",
            "비는때",
            "비는날",
            "시간이비",
            "누굴만",
            "누구랑만",
            "누구만",
            "누구를만",
        ]) || ((dated || personal) && has(&["미팅", "회의", "면담", "통화", "뭐있", "뭐가있"]))
            || (personal
                && has(&[
                    "바빠",
                    "바쁠",
                    "비어",
                    "한가",
                    "시간돼",
                    "시간있",
                    "시간될",
                    "시간이있",
                    "몇시에끝",
                    "퇴근",
                    "뭐하",
                ])))
    {
        return true;
    }

    let request = question
        || [
            "what",
            "who",
            "where",
            "when",
            "how",
            "do i ",
            "have i ",
            "am i ",
            "is my ",
            "any ",
            "anything ",
            "check ",
            "show ",
            "tell ",
            "give ",
            "list ",
            "find ",
            "read ",
            "look ",
            "walk me ",
            "summarize ",
            "please ",
            "could you ",
            "can you ",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
    if !request {
        return false;
    }
    let own = english(&["my ", " i ", "i'm ", "i’m ", "for me", "me booked"]);
    let appointment = lower.split(|c: char| !c.is_alphabetic()).any(|word| {
        matches!(
            word,
            "meeting"
                | "meetings"
                | "appointment"
                | "appointments"
                | "call"
                | "calls"
                | "calendar"
                | "schedule"
                | "agenda"
                | "plans"
                | "events"
                | "event"
        )
    }) || english(&[
        "my day",
        "check-in",
        "workday",
        "my plate",
        "availability",
        "booked",
        "next event",
    ]);
    let available = english(&[
        "am i free",
        "am i busy",
        "i'm free",
        "i'm busy",
        "busy am i",
        " free ",
        " free?",
        " busy ",
        "tied up",
        "available",
        " open",
        " clear",
        "gap",
        "a break",
        "fit ",
        "have time",
        "have room",
        "have anything",
        "wrap up",
        "finish work",
        "seeing",
        "lined up",
        "coming up",
        "doing ",
        "look like",
        "looking like",
    ]);
    (own && (appointment
        || available
        || (lower.starts_with("what do i have ") && !lower.starts_with("what do i have to "))))
        || (appointment
            && (lower.starts_with("any ")
                || lower.starts_with("anything ")
                || english(&[
                    "today's ",
                    "tomorrow's ",
                    "next meeting",
                    "next appointment",
                    "next call",
                ])))
        || english(&["what's on for ", "what’s on for "])
}

pub enum Plan {
    Skip,
    Read(i64, i64),
    Ask(String),
}

pub fn plan(text: &str, today: &Zoned) -> Plan {
    if !possible(text) {
        return Plan::Skip;
    }
    let weekday = today.weekday().to_monday_one_offset() as i64;
    if let Some(d) = day(text, weekday) {
        return Plan::Read(d, d);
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

// A next-event answer may never widen an explicit "today" into a fortnight.
pub fn classify(text: &str, reply: &str) -> Result<Option<(i64, i64)>, ()> {
    let range = parse(reply)?;
    let lower = text.to_lowercase();
    let compact: String = lower.split_whitespace().collect();
    if range.is_some()
        && (lower.contains("today") || lower.contains("오늘"))
        && [
            "nextmeeting",
            "nextcall",
            "nextappointment",
            "nextevent",
            "다음회의",
            "다음미팅",
            "다음약속",
            "다음일정",
        ]
        .iter()
        .any(|term| compact.contains(term))
        && ![
            "tomorrow",
            "week",
            "days",
            "내일",
            "모레",
            "주간",
            "일부터",
            "오늘부터",
        ]
        .iter()
        .any(|term| lower.contains(term))
    {
        return Ok(Some((0, 0)));
    }
    Ok(range)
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
