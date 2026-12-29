//! Verify the model's date against the cited final deadline, which need not
//! be the same turn as the commitment. An ambiguous date stays unset.
use regex::Regex;
use std::sync::LazyLock;
use time::{Date, Duration, Month, macros::format_description};

fn parse(value: &str) -> Option<Date> {
    Date::parse(value, format_description!("[year]-[month]-[day]")).ok()
}

static ISO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9]{4}-[0-9]{2}-[0-9]{2}").unwrap());
static RELATIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"내일모레|모레|내일|오늘|\b(?:day after tomorrow|tomorrow|today)\b").unwrap()
});
static WEEKDAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?:(이번|다음)\s*주\s*)?([월화수목금토일])요일|\b(?:(this|next)\s+)?(monday|tuesday|wednesday|thursday|friday|saturday|sunday)\b"
).unwrap()
});
static KOREAN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:(\d{4})\s*년\s*)?(?:(\d{1,2})\s*월\s*|(다음\s*달)\s*)?(\d{1,2})\s*일").unwrap()
});
static ENGLISH: LazyLock<Regex> = LazyLock::new(|| {
    let month =
        "(january|february|march|april|may|june|july|august|september|october|november|december)";
    let day = r"([0-9]{1,2})(?:st|nd|rd|th)?";
    Regex::new(&format!(
        r"\b(?:{month}\s+{day}|{day}\s+{month})(?:,?\s+([0-9]{{4}}))?\b"
    ))
    .unwrap()
});
static NAMED: [&LazyLock<Regex>; 4] = [&ISO, &WEEKDAY, &KOREAN, &ENGLISH];
static UNCERTAIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"아니|취소|보류|연기|\b안\s*(?:돼|됩|되|해|할)|불가|못\s*(?:해|하|할|드|보내|보낼|올리|올릴)|미정|미루|어때|어려[워울]|다다음|또는|말고|(?:일|오늘|모레)인?가요|(?:일|모레)\s*(?:이후|전까지|일\s*수도|쯤|이나)|\b(?:maybe|not|either|or|cancelled|canceled|postponed|tentative|instead)\b|[?？]"
).unwrap()
});
static DURATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:간|이?나|동안|째|전|후|정도|이내|만에|가량|쯤)").unwrap());

static CORRECTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"아니라|말고|(?:^|[,\s])아니[,\s]+|\bnot\b[^.!?]*\bbut\b").unwrap()
});

static DEADLINE_CUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:일|모레|오늘|오전|오후|시|분|주|중|밤|말)\s*까지|마감|기한|로\s*(?:바|변|하|잡)|할게|할께|겠습니다|정정|중에|\b(?:by|due|deadline|actually|make it|move|change|will|i['’]ll|we['’]ll)\b").unwrap()
});

/// Whether the day at `at` is itself the deadline: "내일 오전까지", "by Friday".
fn is_due(text: &str, at: std::ops::Range<usize>) -> bool {
    static UNTIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:\s*(?:오전|오후|아침|점심|저녁|밤|[0-9]{1,2}\s*시))*\s*까지").unwrap()
    });
    static BY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bby\s+(?:the\s+)?$").unwrap());
    UNTIL.is_match(&text[at.end..]) || BY.is_match(&text[..at.start])
}

/// "내일까지 보낼게요", "오늘로 바꿀게요", "by tomorrow". The day ends the clause
/// and nothing else in it names a time, so the word outranks the model's arithmetic.
fn relative_deadline(text: &str) -> bool {
    static CLOSES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?:오늘|내일|모레)(?:\s*(?:오전|오후|아침|점심|저녁|밤|[0-9]{1,2}\s*시))*\s*",
            // A past form after it ("수고하셨습니다") reports, it does not promise.
            r"(?:까지\S{0,3}(?:\s+[^\s했셨었았됐]+){0,2}|로\s*(?:바|변|하|할|잡|정정)\S*(?:\s+\S+)?)[,\s]*$",
            r"|\b(?:by|make it)\s+(?:the\s+)?(?:day after tomorrow|tomorrow|today)",
            r"(?:\s+(?:morning|noon|afternoon|evening|night))?[,\s]*$",
        ))
        .unwrap()
    });
    // Another period, or an English refusal such as "can't make it tomorrow".
    static UNCLEAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?:이번|다음|다다음)\s*(?:주|달)|주말|[월연][초말]|[초중하]순|분기|내년",
            r"|\b(?:week|weekend|month|quarter|year|cannot)\b|n['’]t\b",
        ))
        .unwrap()
    });
    CLOSES.is_match(text)
        && !UNCLEAR.is_match(text)
        && !NAMED.iter().any(|named| named.is_match(text))
}

/// "오늘까지 나온 의견은 다음 주에": the day tells which comments these are.
/// What happens to them has its own, vaguer time after the topic.
fn names_the_topic(after: &str) -> bool {
    static TOPIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:까지)?(?:\s+[^\s,]+){0,2}\s+[^\s,]+[은는]\s+",
            r"(?:(?:이번|다음|다다음)\s*(?:주|달)|주말|[월연][초말]|[초중하]순|분기|내년)",
            r"\s*(?:초|중|말|안)?\s*(?:에|까지|로)",
        ))
        .unwrap()
    });
    TOPIC.is_match(after)
}

/// "I can't send it by Friday": the refusal, up to a comma or "but", names the
/// proposed day. Another day in the same clause can still be the deadline.
fn refuses(local: &str, clause: &str, target: Date) -> bool {
    static REFUSAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:cannot|(?:can|won|couldn)['’]t)\b[^,;]*?(?:\bbut\b|[,;]|$)").unwrap()
    });
    REFUSAL
        .find_iter(clause)
        .any(|refusal| resolve(local, refusal.as_str(), target, None).is_some())
}

fn mentions_date(text: &str) -> bool {
    RELATIVE.is_match(text) || NAMED.iter().any(|named| named.is_match(text))
}

fn calendar(base: Date, year: Option<&str>, month: Month, day: &str) -> Option<Date> {
    let year = match year {
        Some(value) => value.parse().ok()?,
        None => base.year() + i32::from(month < base.month()),
    };
    Date::from_calendar_date(year, month, day.parse().ok()?).ok()
}

/// "By next Monday?" / "Yes, by Monday." The repeated weekday may
/// borrow the week, but never a different day or an unrelated date.
pub(super) fn accepted_week<'a>(request: &'a str, answer: &str) -> Option<&'a str> {
    static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"까지.*(?:주세|주실|주시|부탁|해줘|가능)|\b(?:could you|can you|please)\b.*\bby\b",
        )
        .unwrap()
    });
    static AGREES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"요일\s*까지.*(?:드릴게|보낼게|하겠습니다|할게|올릴게|드리겠습니다)|\b(?:i'll|i will|we'll|we will)\b.*\bby\b"
    ).unwrap()
    });
    let source = request.trim_end_matches(['?', '？', ' ', '.']);
    let request = source.to_lowercase();
    let request = request.as_str();
    let answer = answer.to_lowercase().replace('’', "'");
    if !REQUEST.is_match(request)
        || !AGREES.is_match(&answer)
        || [request, &answer].iter().any(|line| {
            UNCERTAIN.is_match(line)
                || RELATIVE.is_match(line)
                || ISO.is_match(line)
                || ENGLISH.is_match(line)
                || KOREAN.is_match(line)
                || WEEKDAY.find_iter(line).count() != 1
        })
    {
        return None;
    }
    let week = WEEKDAY.captures(request)?;
    let day = WEEKDAY.captures(&answer)?;
    if week.get(1).or(week.get(3)).is_none()
        || day.get(1).or(day.get(3)).is_some()
        || week.get(2).or(week.get(4))?.as_str() != day.get(2).or(day.get(4))?.as_str()
    {
        return None;
    }
    Some(source)
}

fn weekday(cap: &regex::Captures<'_>) -> Option<i64> {
    Some(match cap.get(2).or(cap.get(4))?.as_str() {
        "월" | "monday" => 0,
        "화" | "tuesday" => 1,
        "수" | "wednesday" => 2,
        "목" | "thursday" => 3,
        "금" | "friday" => 4,
        "토" | "saturday" => 5,
        _ => 6,
    })
}

/// Fill an omitted date only when both the extracted task and a single
/// unqualified commitment repeat the same explicit "by <weekday>" phrase.
/// The normal date validator remains authoritative for the final date.
pub(super) fn missing(local: &str, source: &str, task: &str) -> Option<String> {
    static BY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"요일\s*까지|\bby\s+(?:(?:this|next)\s+)?[a-z]+day\b").unwrap()
    });
    static OFFER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"요일\s*까지[^.!?。]*(?:게요|겠습니다)(?:[.!。]|$)|\b(?:i'll|i will|we'll|we will)\b[^.!?]*\bby\b"
    ).unwrap()
    });
    static HEDGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"으면|라면|다면|가능|아마|일단|못 |않|몰라|예정|안 될|안 될지|어렵|\b(?:try|hope|aim|if|possibly|probably|perhaps|might|can|may|unless)\b"
    ).unwrap()
    });
    let source = source.to_lowercase().replace('’', "'");
    let task = task.to_lowercase();
    if [&source, &task].iter().any(|s| {
        !BY.is_match(s)
            || UNCERTAIN.is_match(s)
            || HEDGE.is_match(s)
            || WEEKDAY.find_iter(s).count() != 1
            || [&*KOREAN, &*ISO, &*RELATIVE, &*ENGLISH]
                .iter()
                .any(|re| re.is_match(s))
    }) || !OFFER.is_match(&source)
    {
        return None;
    }
    let day = WEEKDAY.captures(&source)?;
    let requested = WEEKDAY.captures(&task)?;
    let phrase = |c: &regex::Captures<'_>| c[0].split_whitespace().collect::<String>();
    if phrase(&day) != phrase(&requested) {
        return None;
    }
    let base = parse(local)?;
    let offset = weekday(&day)? - i64::from(base.weekday().number_days_from_monday());
    let next = day
        .get(1)
        .or(day.get(3))
        .is_some_and(|word| matches!(word.as_str(), "다음" | "next"));
    let target = base.checked_add(Duration::days(if next { offset + 7 } else { offset }))?;
    ground(local, &source, &target.to_string())
}

pub(super) fn withdrawn(reply: &str) -> bool {
    static CHANGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"미뤄|미룰|미루|취소|보류|연기|바꾸|바꿔|변경|정정|\b안\s*(?:돼|됩|되)|어려|어렵|\b(?:postpone|cancel|reschedule|push back|instead)\b").unwrap()
    });
    CHANGE.is_match(&reply.to_lowercase())
}

pub(super) fn ground(local: &str, source: &str, proposed: &str) -> Option<String> {
    let target = parse(proposed)?;
    let text = source.to_lowercase();
    static REVISION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"정정|변경|바꾸|바꿔|바꿉|앞당|\b(?:actually|instead|make it|move|change)\b")
            .unwrap()
    });
    // Scan backwards through distinct offers. A revision is evidence for
    // its new date and a hard stop for any date it might have replaced.
    let mut clauses = text.rsplit(['.', '。', '!']);
    let mut multiple = false;
    while let Some(original) = clauses.next() {
        let original = original.trim();
        let marker = CORRECTION.find_iter(original).last();
        let clause = marker.map_or(original, |m| &original[m.end()..]);
        let revised = marker.is_some() || REVISION.is_match(clause);
        if UNCERTAIN.is_match(clause)
            || clause
                .replace("day after tomorrow", "")
                .contains("after tomorrow")
        {
            return None;
        }
        if !mentions_date(clause) {
            if revised {
                return None;
            }
            continue;
        }
        let offer = DEADLINE_CUE.is_match(clause);
        if !multiple
            && !revised
            && clauses
                .clone()
                .any(|s| mentions_date(s) && DEADLINE_CUE.is_match(s))
        {
            if !offer && RELATIVE.is_match(clause) {
                continue;
            }
            multiple = offer;
        }
        if multiple && !offer && !revised {
            continue;
        }
        if refuses(local, clause, target) {
            return None;
        }
        let prior = marker.and_then(|m| KOREAN.captures_iter(&original[..m.start()]).last());
        let date = resolve(local, clause, target, prior);
        if !multiple || date.as_deref() == Some(proposed) {
            return date;
        }
        if revised {
            return None;
        }
    }
    None
}

fn resolve(
    local: &str,
    text: &str,
    target: Date,
    prior_date: Option<regex::Captures<'_>>,
) -> Option<String> {
    let mut candidates = Vec::new();
    for date in ISO.find_iter(text) {
        if text[date.end()..].starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        candidates.push(parse(date.as_str())?);
    }
    let base = parse(local).or_else(|| (!candidates.is_empty()).then_some(target))?;
    let explicit = !candidates.is_empty() || KOREAN.is_match(text) || ENGLISH.is_match(text);
    let mut add = |days: i64| {
        if let Some(date) = base.checked_add(Duration::days(days)) {
            candidates.push(date);
        }
    };
    let named_deadlines: Vec<_> = NAMED
        .iter()
        .flat_map(|named| named.find_iter(text))
        .filter(|day| is_due(text, day.range()))
        .collect();
    for item in RELATIVE.find_iter(text) {
        // "오늘 회의록은 금요일까지": the first day only says which minutes.
        let subject = named_deadlines.iter().any(|day| {
            text.get(item.end()..day.start())
                .is_some_and(|gap| gap.contains(char::is_alphanumeric))
        });
        if subject && !is_due(text, item.range()) || names_the_topic(&text[item.end()..]) {
            continue;
        }
        add(match item.as_str() {
            "오늘" | "today" => 0,
            "내일" | "tomorrow" => 1,
            _ => 2,
        });
    }
    for cap in WEEKDAY.captures_iter(text) {
        let qualifier = cap.get(1).or(cap.get(3)).map(|m| m.as_str());
        let weekday = weekday(&cap)?;
        if weekday != i64::from(target.weekday().number_days_from_monday()) {
            return None;
        }
        let days = weekday - i64::from(base.weekday().number_days_from_monday());
        match qualifier {
            Some("다음" | "next") => add(7 + days),
            Some(_) if days >= 0 => add(days),
            None if explicit => {}
            None if days > 0 => add(days),
            _ => return None,
        }
    }
    for cap in KOREAN.captures_iter(text) {
        let matched = cap.get(0)?;
        if text[..matched.start()].ends_with(|c: char| c.is_ascii_digit())
            || DURATION.is_match(&text[matched.end()..])
        {
            return None;
        }
        // In a spoken correction "12월 12일, 아니 13일", only the
        // day changed. An explicit later month always supersedes it.
        let context = if cap.get(2).is_none() && cap.get(3).is_none() {
            prior_date.as_ref().unwrap_or(&cap)
        } else {
            &cap
        };
        let month = match context.get(2) {
            Some(month) => Month::try_from(month.as_str().parse::<u8>().ok()?).ok()?,
            None if context.get(3).is_some() => base.month().next(),
            None => base.month(),
        };
        candidates.push(calendar(
            base,
            context.get(1).map(|m| m.as_str()),
            month,
            &cap[4],
        )?);
    }
    for cap in ENGLISH.captures_iter(text) {
        let month = cap.get(1).or(cap.get(4))?.as_str();
        let month = (1..=12)
            .filter_map(|m| Month::try_from(m).ok())
            .find(|m| m.to_string().eq_ignore_ascii_case(month))?;
        let day = cap.get(2).or(cap.get(3))?.as_str();
        candidates.push(calendar(base, cap.get(5).map(|m| m.as_str()), month, day)?);
    }
    candidates.sort_unstable();
    candidates.dedup();
    let [date] = candidates.as_slice() else {
        return None;
    };
    if *date < base {
        return None;
    }
    // Correct only a day that is the deadline. On any other mismatch the word
    // may belong to something else in the sentence, so no date is safer.
    (*date == target || relative_deadline(text)).then(|| date.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_due_date_needs_an_unambiguous_calendar_reference() {
        let base = "2025-11-05";
        for (text, date) in [
            ("내일이나 모레", "2025-11-06"),
            ("목요일 또는 금요일", "2025-11-07"),
            ("2025-11-12 or 2025-11-13", "2025-11-12"),
            ("We may get 12 leads", "2026-05-12"),
            ("We should plan for 3 days in March.", "2026-03-03"),
            ("May 12, 2027", "2026-05-12"),
            ("예약까지 8일간 걸려요", "2025-11-08"),
            ("14일 동안 검토해요.", "2025-11-14"),
            ("3일 후까지요.", "2025-11-03"),
            ("원래 12일로 잡았는데 연기됐어요.", "2025-11-12"),
            ("12일이 아니라 11일로 하죠.", "2025-11-12"),
            ("금요일까지가 아니에요.", "2025-11-07"),
            ("The deadline is not tomorrow.", "2025-11-06"),
            ("제출 시각은 12025-11-07입니다.", "2025-11-07"),
        ] {
            assert_eq!(ground(base, text, date), None, "{text}");
        }
        for (text, date) in [
            ("12일이 공휴일이네요. 11일로 하죠.", "2025-11-11"),
            ("11월 13일 목요일까지", "2025-11-13"),
            ("다음 달 3일 오전까지", "2025-12-03"),
            ("2025년 12월 8일", "2025-12-08"),
            ("on May 12, 2027", "2027-05-12"),
            ("by 12 May 2026", "2026-05-12"),
            ("Submit by 2025-12-02.", "2025-12-02"),
            ("목요일까지, 그러니까 내일이요.", "2025-11-06"),
            ("by the day after tomorrow", "2025-11-07"),
        ] {
            assert_eq!(ground(base, text, date).as_deref(), Some(date), "{text}");
        }
    }

    #[test]
    fn a_day_that_only_tells_which_comments_is_not_the_deadline() {
        let base = "2025-11-05";
        for (text, date) in [
            ("오늘까지 나온 의견은 다음 주에 반영할게요.", "2025-11-05"),
            ("오늘 회의록은 이번 주 안에 보낼게요.", "2025-11-05"),
            (
                "내일까지 들어온 주문은 월말까지 처리하겠습니다.",
                "2025-11-06",
            ),
        ] {
            assert_eq!(ground(base, text, date), None, "{text}");
        }
        for (text, date) in [
            ("내일까지 보내고 다음 주에 회의해요.", "2025-11-06"),
            ("내일까지는 다음 주 일정을 정리할게요.", "2025-11-06"),
            ("오늘은 다음 주에 쓸 자료를 보낼게요.", "2025-11-05"),
            (
                "내일까지 초안은 다음 주 발표에 맞춰 보낼게요.",
                "2025-11-06",
            ),
        ] {
            assert_eq!(ground(base, text, date).as_deref(), Some(date), "{text}");
        }
    }

    #[test]
    fn only_completed_corrections_can_resolve_a_deadline() {
        let base = "2025-11-05";
        for (source, date) in [
            ("12일이 아니라 11일로 할게요.", "2025-11-11"),
            (
                "다음 주 월요일 말고 이번 주 금요일까지 보낼게요.",
                "2025-11-07",
            ),
            ("12일, 아니, 13일까지 제출하겠습니다.", "2025-11-13"),
            ("내일모레까지 보낼게요.", "2025-11-07"),
            ("오늘 말고 내일까지 드릴게요.", "2025-11-06"),
            ("Not Thursday but Friday.", "2025-11-07"),
            ("November 13, Thursday", "2025-11-13"),
            ("2025-11-13 목요일", "2025-11-13"),
        ] {
            assert_eq!(
                ground(base, source, date).as_deref(),
                Some(date),
                "{source}"
            );
        }
        for (source, date) in [
            ("12일이 아니라 11일로 할까요?", "2025-11-11"),
            ("내일 말고 나중에요.", "2025-11-06"),
            ("12일이 아니라 11일 또는 14일이요.", "2025-11-11"),
            ("11월 13일 금요일까지", "2025-11-13"),
            ("11월 13일 다음 주 수요일", "2025-11-13"),
            ("모레는 어려워요.", "2025-11-07"),
            ("이번 주 월요일과 금요일", "2025-11-07"),
            ("내일 이후에 다시 봐요.", "2025-11-06"),
            ("늦으면 모레일 수도 있어요.", "2025-11-07"),
            ("다다음 주 수요일까지요.", "2025-11-12"),
            ("다다음 달 15일", "2025-12-15"),
            ("14일쯤요.", "2025-11-14"),
            ("Some time after tomorrow.", "2025-11-06"),
            ("Tomorrow or later this month.", "2025-11-06"),
        ] {
            assert_eq!(ground(base, source, date), None, "{source}");
        }
    }

    #[test]
    fn resolving_only_the_final_day_keeps_the_month_of_a_correction() {
        let base = "2025-11-05";
        assert_eq!(
            ground(base, "12월 12일 아니 13일까지요.", "2025-12-13").as_deref(),
            Some("2025-12-13")
        );
        assert_eq!(
            ground(base, "12월 12일 아니 13일까지요.", "2025-11-13"),
            None
        );
        assert_eq!(
            ground(base, "다음 달 12일이 아니라 13일까지요.", "2025-12-13").as_deref(),
            Some("2025-12-13")
        );
        assert_eq!(
            ground(base, "12월 24일 아니 1월 6일까지.", "2026-01-06").as_deref(),
            Some("2026-01-06")
        );
        assert_eq!(
            ground(base, "내일이 아니라 모레까지요.", "2025-11-06").as_deref(),
            Some("2025-11-07")
        );
        assert_eq!(
            ground(base, "1.2%가 목표고 오늘 중에 보낼게요.", "2025-11-05").as_deref(),
            Some("2025-11-05")
        );
        assert_eq!(
            ground(base, "그때까지 못 할게요. 내일은 안 돼요.", "2025-11-06"),
            None
        );
        assert_eq!(
            ground(
                base,
                "오늘이 아니라 언제 가능할지 내일 물어봐도 될까요?",
                "2025-11-06"
            ),
            None
        );
    }

    #[test]
    fn a_later_offer_does_not_revive_a_revised_deadline() {
        let local = "2025-11-05";
        for line in [
            "15일까지 보낼게요. 17일로 변경할게요. 내일 따로 논의하겠습니다.",
            "15일까지 보낼게요. 아니, 17일까지 보낼게요. 오늘 초안 확인하겠습니다.",
            "I will send it by November 15. Actually, make it November 17. We will meet tomorrow.",
        ] {
            assert_eq!(ground(local, line, "2025-11-15"), None, "{line}");
            assert_eq!(
                ground(local, line, "2025-11-17").as_deref(),
                Some("2025-11-17"),
                "{line}"
            );
        }
    }

    #[test]
    fn a_second_commitment_in_one_turn_cannot_overwrite_the_first() {
        let base = "2025-11-05";
        let line = "보고서는 15일까지 보낼게요. 내일 다시 논의하겠습니다.";
        assert_eq!(
            ground(base, line, "2025-11-15").as_deref(),
            Some("2025-11-15")
        );
        assert_eq!(
            ground(base, line, "2025-11-06").as_deref(),
            Some("2025-11-06")
        );
        assert_eq!(ground(base, line, "2025-11-05"), None);
        let line = "I will send this by November 15. We will talk tomorrow.";
        assert_eq!(
            ground(base, line, "2025-11-15").as_deref(),
            Some("2025-11-15")
        );
        assert_eq!(
            ground(base, "15일까지 보낼게요. 오늘로 변경할게요.", "2025-11-15").as_deref(),
            Some(base)
        );
        assert_eq!(
            ground(base, "금요일까지 초안 할게요.", "2025-11-07").as_deref(),
            Some("2025-11-07")
        );
        assert_eq!(
            ground(base, "금요일까지 제안해 드릴게요.", "2025-11-07").as_deref(),
            Some("2025-11-07")
        );
        assert_eq!(ground(base, "금요일까지 안할게요.", "2025-11-07"), None);
    }

    #[test]
    fn a_closing_or_an_aside_cannot_reschedule_the_task() {
        let base = "2025-11-05";
        for (line, date) in [
            (
                "초안은 다음 주 월요일 10일까지 쓸게요. 오늘은 여기까지요.",
                "2025-11-10",
            ),
            ("금요일까지 드릴게요. 내일은 출장입니다.", "2025-11-07"),
            (
                "I will finish by November 10. See you tomorrow.",
                "2025-11-10",
            ),
            ("I'll send it tomorrow. Thanks for today!", "2025-11-06"),
        ] {
            assert_eq!(ground(base, line, date).as_deref(), Some(date), "{line}");
        }
        for line in [
            "금요일까지 할게요. 아니, 내일까지 할게요.",
            "금요일입니다. 오늘로 바꿉니다.",
            "By Friday. Actually, make it tomorrow.",
        ] {
            assert_ne!(
                ground(base, line, "2025-11-07").as_deref(),
                Some("2025-11-07"),
                "{line}"
            );
        }
    }

    #[test]
    fn a_day_mentioned_in_passing_cannot_replace_the_deadline() {
        let base = "2025-11-05";
        for (line, proposed) in [
            (
                "오늘 논의한 내용은 이번 주 안에 정리해서 보내드리겠습니다.",
                "2025-11-07",
            ),
            (
                "오늘 나온 의견은 다음 주 중에 반영하겠습니다.",
                "2025-11-14",
            ),
            ("오늘까지 나온 의견은 다음 주에 반영할게요.", "2025-11-14"),
            ("오늘까지 정리된 내용으로 초안을 보낼게요.", "2025-11-12"),
            ("내일까지 들어온 의견은 다음 주에 반영할게요.", "2025-11-14"),
            ("나머지는 다음 주, 초안은 내일까지 드릴게요.", "2025-11-14"),
            ("월말까지 드릴게요. 내일 뵙겠습니다.", "2025-11-30"),
            (
                "네, 그때까지 보내드릴게요. 오늘 수고하셨습니다.",
                "2025-11-07",
            ),
            (
                "그때까지 보내드릴게요. 오늘까지 고생하셨습니다.",
                "2025-11-14",
            ),
            (
                "I'll send it on time. Sorry, I can't make it tomorrow.",
                "2025-11-14",
            ),
            (
                "I'll send it by the end of the month. Thanks for today!",
                "2025-11-30",
            ),
            (
                "I'll write up today's decisions by the end of the week.",
                "2025-11-07",
            ),
            ("I'll send it over. See you tomorrow.", "2025-11-14"),
            (
                "I'll send the rest next week, the draft by tomorrow.",
                "2025-11-14",
            ),
            // Friday is the meeting, not the deadline.
            ("금요일 회의 자료는 오늘 보낼게요.", "2025-11-07"),
        ] {
            assert_eq!(ground(base, line, proposed), None, "{line}");
        }
    }

    #[test]
    fn a_day_refused_in_english_is_not_the_deadline() {
        let base = "2025-11-05";
        for (line, refused) in [
            ("I can't send it by Friday.", "2025-11-07"),
            ("I can’t send it by Friday.", "2025-11-07"),
            ("I cannot finish by November 7.", "2025-11-07"),
            ("We won't have it by tomorrow.", "2025-11-06"),
            (
                "I can't send it by Friday. I'll send it by Monday.",
                "2025-11-07",
            ),
            (
                "I'll send it by Friday. Sorry, I can't do it by Friday.",
                "2025-11-07",
            ),
        ] {
            assert_eq!(ground(base, line, refused), None, "{line}");
        }
        for (line, date) in [
            (
                "I can't send it this week. I'll send it by next Monday.",
                "2025-11-10",
            ),
            (
                "I can't do today, but I'll send it by Friday.",
                "2025-11-07",
            ),
            ("I'll send it by Friday. I can't talk today.", "2025-11-07"),
            (
                "I'll send it by Friday, I can't do it sooner.",
                "2025-11-07",
            ),
            ("I'll send it by Friday, don't worry.", "2025-11-07"),
        ] {
            assert_eq!(ground(base, line, date).as_deref(), Some(date), "{line}");
        }
    }

    #[test]
    fn a_day_mentioned_first_does_not_hide_the_marked_deadline() {
        let base = "2025-11-05";
        for (line, date) in [
            ("오늘 회의록은 금요일까지 정리할게요.", "2025-11-07"),
            (
                "오늘 논의한 내용은 10일까지 보내드리겠습니다.",
                "2025-11-10",
            ),
            ("I'll write up today's decisions by Friday.", "2025-11-07"),
            (
                "Thanks for today, I'll send it by next Monday.",
                "2025-11-10",
            ),
        ] {
            assert_eq!(ground(base, line, date).as_deref(), Some(date), "{line}");
        }
    }

    #[test]
    fn a_relative_deadline_still_corrects_a_miscounted_date() {
        for (line, date) in [
            ("네, 내일까지 초안 보낼게요.", "2025-11-06"),
            ("내일까지요.", "2025-11-06"),
            ("내일모레까지 확인하겠습니다.", "2025-11-07"),
            ("내일 오전 10시까지 보낼게요.", "2025-11-06"),
            ("금요일입니다. 오늘로 바꿉니다.", "2025-11-05"),
            ("12일이 아니라 내일로 할게요.", "2025-11-06"),
            ("I'll send it by tomorrow.", "2025-11-06"),
            ("I'll send it by tomorrow morning.", "2025-11-06"),
            ("Actually, make it the day after tomorrow.", "2025-11-07"),
        ] {
            assert_eq!(
                ground("2025-11-05", line, "2025-11-12").as_deref(),
                Some(date),
                "{line}"
            );
        }
    }

    #[test]
    fn ambiguous_or_missing_dates_stay_unset() {
        let base = "2025-12-31";
        assert_eq!(
            ground(base, "내일까지 제출할게요.", "2025-12-31").as_deref(),
            Some("2026-01-01")
        );
        assert_eq!(
            ground(base, "다음 주 월요일에", "2026-01-05").as_deref(),
            Some("2026-01-05")
        );
        assert_eq!(ground(base, "by Wednesday", "2025-12-31"), None);
        assert_eq!(
            ground(base, "1월 3일", "2026-01-03").as_deref(),
            Some("2026-01-03")
        );
        assert_eq!(ground(base, "내일이나 모레", "2026-01-09"), None);
        assert_eq!(
            ground(base, "We need to choose a date.", "2026-01-01"),
            None
        );
        assert_eq!(ground("unknown", "by tomorrow", "2025-12-31"), None);
    }
}
