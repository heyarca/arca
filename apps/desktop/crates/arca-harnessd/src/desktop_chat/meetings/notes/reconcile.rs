//! Never retire an action solely because a later model response cites
//! an array index. Keep the original if the new evidence is ambiguous.
use super::{Deserialize, Meeting, Promise};
use std::ops::Range;

#[derive(Deserialize)]
pub(super) struct Cancellation {
    pub(super) promise: usize,
    segment: usize,
}

fn keywords(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphabetic()).filter_map(|word| {
        let key = word.to_lowercase();
        let hangul = key.chars().all(|c| ('가'..='힣').contains(&c));
        let core = if hangul {
            ["으로", "까지", "에서", "은", "는", "을", "를", "이", "가"]
                .iter()
                .find_map(|p| key.strip_suffix(p).filter(|s| s.chars().count() >= 2))
                .unwrap_or(&key)
        } else {
            &key
        };
        // Preserve the action as well as the object. A cancelled
        // request for a document does not cancel sharing that document.
        let core = match core {
            "전달" => "공유",
            "share" => "send",
            "book" | "booking" | "reserve" => "reservation",
            _ => core,
        };
        (core.chars().count() >= if hangul { 2 } else { 3 }
            && !matches!(
                core,
                "the"
                    | "and"
                    | "for"
                    | "from"
                    | "with"
                    | "that"
                    | "this"
                    | "will"
                    | "make"
                    | "next"
                    | "tomorrow"
                    | "today"
                    | "monday"
                    | "tuesday"
                    | "wednesday"
                    | "thursday"
                    | "friday"
                    | "saturday"
                    | "sunday"
                    | "이번"
                    | "월요일"
                    | "화요일"
                    | "수요일"
                    | "목요일"
                    | "금요일"
                    | "토요일"
                    | "일요일"
                    | "내일"
                    | "오늘"
                    | "다음"
            ))
        .then(|| core.to_owned())
    })
}

pub(super) fn related(previous: &str, current: &str) -> bool {
    // The model is asked to echo the old task wording. Require all of
    // its content words so a shared project or noun cannot retire it.
    let current = keywords(current).collect::<std::collections::HashSet<_>>();
    let mut prior = keywords(previous).peekable();
    prior.peek().is_some() && prior.all(|word| current.contains(&word))
}

pub(super) fn validate_cancellations(
    cancellations: &mut Vec<Cancellation>,
    prior: &[Promise],
    m: &Meeting,
    current: Range<usize>,
) {
    cancellations.retain(|entry| {
        let Some(action) = prior.get(entry.promise) else {
            return false;
        };
        if !current.contains(&entry.segment) {
            return false;
        }
        let line = m.segments[entry.segment].text.to_lowercase();
        let denied = [
            "?",
            "？",
            "n't ",
            "취소하지는",
            "취소한 것은 아니",
            "취소하지",
            "취소 안",
            "취소할까",
            "취소한 적",
            "취소가 아니",
            "미정",
            "철회하지",
        ];
        let confirmed = [
            "cancelled",
            "canceled",
            "we cancel ",
            "called off",
            "no longer need",
            "취소했",
            "취소됐",
            "취소합니다",
            "취소하죠",
            "취소하기로",
            "철회합니다",
            "철회했",
        ];
        !denied.iter().any(|s| line.contains(s))
            && !["not", "never", "maybe", "if"]
                .iter()
                .any(|s| super::said(&line, s))
            && line.split(['.', '!', ',', '。', '，', ';']).any(|clause| {
                confirmed.iter().any(|s| clause.contains(s)) && related(&action.what, clause)
            })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_shared_document_word_alone_cannot_cancel_a_different_action() {
        assert!(!related("자료 공유", "외부 업체 자료 요청은 취소했습니다."));
        assert!(!related("자료 공유", "자료 정리"));
        assert!(!related("자료 공유", "자료 확인"));
        assert!(!related("Send report", "Check report"));
        assert!(related("자료 공유", "자료 공유를 취소했습니다."));
        assert!(related("자료 전달", "자료 공유"));
    }

    #[test]
    fn shared_context_alone_cannot_remove_another_task() {
        for (a, b) in [
            ("숙소 예약 확인", "식당 예약 확인"),
            ("고객 계약서 발송", "고객 설문 발송"),
            ("Send Q4 marketing report", "Send Q4 finance report"),
            (
                "Book venue reservation",
                "We cancelled our bus reservation.",
            ),
            ("Book the venue", "We cancelled the venue tour."),
            ("공장 방문 일정 조율", "협력사 방문 일정 조율"),
        ] {
            assert!(!related(a, b), "{a} vs {b}");
        }
        for (a, b) in [
            ("Send price", "Share the price tomorrow"),
            ("숙소 예약", "숙소 예약을 취소했습니다."),
            ("호텔 예약 (이번 주 금요일까지)", "호텔 예약을 취소합니다."),
            (
                "Submit the invoice by Friday",
                "Submit the invoice on Monday",
            ),
            (
                "Make venue reservation",
                "We cancelled the venue reservation.",
            ),
            (
                "Book venue reservation",
                "We cancelled the venue reservation.",
            ),
            ("Reserve the venue", "We cancelled the venue booking."),
            ("Ship on the 15th", "Ship on the 11th"),
            ("가격 비교표 공유", "가격 비교표 전달"),
        ] {
            assert!(related(a, b), "{a} vs {b}");
        }
    }
}
