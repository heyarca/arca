//! An ASR channel can carry several speakers. Only bind a name across
//! separate turns when the local voice and spoken evidence agree.
use super::{Meeting, normalized, participants, said};
use regex::Regex;
use std::sync::LazyLock;

fn introduces(line: &str, name: &str) -> bool {
    let text = normalized(line).replace('’', "'");
    text.split(['.', '!', '?', '。', '！', '？']).any(|clause| {
        let mut intro = clause.trim();
        for greeting in ["hello", "hi", "hey", "안녕하세요", "안녕하십니까", "네"] {
            if let Some(rest) = intro.strip_prefix(greeting)
                && rest.starts_with([',', ' '])
            {
                intro = rest.trim_start_matches([',', ' ']);
                break;
            }
        }
        if ["i'm ", "i am ", "my name is ", "this is "]
            .iter()
            .any(|start| intro.starts_with(start) && said(intro, &format!("{start}{name}")))
            || (intro.starts_with(name) && said(intro, &format!("{name} here")))
        {
            return true;
        }
        let Some((prefix, _)) = intro.split_once(name) else {
            return false;
        };
        let prefix = prefix.trim();
        let prefix = ["저는 ", "제가 ", "제 이름은 ", "저 ", "저희 "]
            .iter()
            .find_map(|start| prefix.strip_prefix(start))
            .unwrap_or(prefix);
        // A bare name, a first person subject, or a short team/role prefix.
        // A third-person subject ("담당자는 …입니다") does not bind a voice.
        let personal = matches!(
            prefix,
            "" | "저는" | "제가" | "제 이름은" | "저" | "나는" | "내 이름은"
        ) || role_prefix(prefix);
        personal
            && [
                "입니다",
                "예요",
                "이에요",
                "라고 합니다",
                "이라고 합니다",
                "라고 해요",
                "이라고 해요",
            ]
            .iter()
            .any(|end| said(intro, &format!("{name}{end}")))
    })
}

// This pattern may veto a name or corroborate a direct request. It
// cannot supply a new person that the note never cited.
fn spoken_intros(line: &str) -> impl Iterator<Item = &str> {
    static INTRO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:안녕하세요[, ]+)?(?:(?:저는 |제 이름은 |저 )?([^,.!?]{0,32} )?)([가-힣]{2,4})(?:입니다|이에요|예요|이?라고 합니다|이?라고 해요)(?:[,\s]|$)").unwrap()
    });
    line.split(['.', '!', '?', '。', '！', '？'])
        .filter_map(|s| {
            let clause = s.trim();
            let cap = INTRO.captures(clause)?;
            let name = cap.get(2)?.as_str();
            let role = cap.get(1).is_some_and(|m| role_prefix(m.as_str().trim()));
            let personal = clause.contains("저는 ") || clause.contains("제 이름은 ");
            (role || (personal && name.chars().count() == 3)).then_some(name)
        })
}

/// An acoustic split is considered only at another explicit introduction.
/// A sentence break on its own is not evidence of a change of speaker.
pub(in super::super) fn intro_boundary(text: &str) -> Option<usize> {
    let mut first = None;
    let mut pos = 0;
    for sentence in text.split_inclusive(['.', '!', '?', '。', '！', '？']) {
        if let Some(name) = spoken_intros(sentence).next() {
            if first.is_some_and(|old| name != old) {
                return Some(pos);
            }
            first = Some(name);
        }
        pos += sentence.len();
    }
    None
}

static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s,])([가-힣]{2,4})\s*(?:님|쌤|씨)(?:이|가|께서|은|는)?(?:[\s,]|$)").unwrap()
});

/// A local timing hint, not an identity. Only the two positions cross
/// into the acoustic pass, where repeated voice evidence is still required.
pub(in super::super) fn change_between(before: &str, after: &str) -> bool {
    let mut left = spoken_intros(before);
    let mut right = spoken_intros(after);
    if let (Some(a), Some(b)) = (left.next(), right.next())
        && a != b
        && left.next().is_none()
        && right.next().is_none()
    {
        return true;
    }
    ADDRESS
        .captures_iter(before)
        .any(|c| accepts(before, after, &c[1]))
}

// Bare names are too close to ordinary nouns ("금요일입니다") to grant
// identity on their own. They can still disprove a unique given name.
fn same_given_name(line: &str, owner: &str) -> bool {
    static BARE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?:안녕하세요|네)[, ]+)?([가-힣]{3})(?:입니다|이에요|예요|이?라고 합니다|이?라고 해요)(?:[,\s]|$)").unwrap()
    });
    if owner.chars().count() != 3 || !owner.chars().all(|c| ('가'..='힣').contains(&c)) {
        return false;
    }
    let given = &owner['가'.len_utf8()..];
    line.split(['.', '!', '?', '。', '！', '？']).any(|clause| {
        BARE.captures(clause.trim())
            .is_some_and(|c| &c[1] != owner && c[1].ends_with(given))
    })
}

fn conflicting_intro(line: &str, owner: &str) -> bool {
    spoken_intros(line).any(|name| !same_person(name, owner)) || same_given_name(line, owner)
}

/// People are asked for by a part of the name they introduced themselves with:
/// "지훈" for "박지훈", "Daniel" for "Daniel Choi".
fn same_person(a: &str, b: &str) -> bool {
    let part = |full: &str, short: &str| {
        let hangul = full.chars().all(|c| ('가'..='힣').contains(&c));
        (hangul && full.chars().count() == 3 && short.chars().count() == 2 && full.ends_with(short))
            || full
                .strip_prefix(short)
                .is_some_and(|rest| rest.starts_with(' '))
    };
    a == b || part(a, b) || part(b, a)
}

const RANKS: &[&str] = &[
    "장",
    "대표",
    "이사",
    "전무",
    "상무",
    "대리",
    "책임",
    "수석",
    "선임",
    "주임",
    "사원",
    "위원",
    "의원",
    "매니저",
    "프로",
    "담당",
    "담당자",
    "디자이너",
    "개발자",
    "기획자",
    "선생",
    "교수",
    "박사",
    "강사",
    "기사",
    "간사",
    "변호사",
    "작가",
    "감독",
    "코치",
    "고객",
];
const DEPARTMENTS: &[&str] = &[
    "백엔드",
    "프론트엔드",
    "디자인",
    "개발",
    "설계",
    "자재",
    "기획",
    "영업",
    "마케팅",
    "인사",
    "재무",
    "운영",
    "프로젝트",
    "팀",
    "실",
    "부서",
    "파트",
    "쪽",
    "qa",
    "pm",
    "pd",
    "ceo",
    "cto",
];
const AFFILIATION_ENDINGS: &[&str] = &[
    "팀",
    "실",
    "부서",
    "담당",
    "파트",
    "쪽",
    "매니저",
    "디렉터",
    "소장",
];
const OTHER_ROLES: &[&str] = &[
    "팀장",
    "실장",
    "부장",
    "과장",
    "고객사",
    "본부장",
    "원장",
    "조교",
    "마케터",
    "엔지니어",
];
const ENGLISH_ROLES: &[&str] = &[
    "developer",
    "client",
    "customer",
    "manager",
    "designer",
    "engineer",
    "lead",
    "product",
    "project",
    "team",
    "sales",
    "rep",
    "director",
    "founder",
    "marketing",
    "software",
    "account",
];

/// "팀장님" can be anyone in the room, including the person we have a name for.
fn job_title(address: &str) -> bool {
    RANKS.iter().any(|word| address.ends_with(word))
}

fn role_prefix(prefix: &str) -> bool {
    // Short affiliation or job title. Reject possessives, objects and
    // third-person subjects even if their last word is a role.
    let words = prefix.split_whitespace().collect::<Vec<_>>();
    if words.is_empty()
        || words.len() > 3
        || words.iter().any(|w| {
            !w.chars().all(char::is_alphanumeric)
                || matches!(*w, "제" | "그" | "저분" | "그분" | "불참" | "이전" | "다음")
                || (["은", "는", "의", "를", "을", "한"]
                    .iter()
                    .any(|p| w.ends_with(p)))
        })
    {
        return false;
    }
    let last = words[words.len() - 1];
    DEPARTMENTS.contains(&last)
        || AFFILIATION_ENDINGS
            .iter()
            .any(|suffix| last.ends_with(suffix))
}

fn reluctant(reply: &str) -> bool {
    static REFUSAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:안\s*(?:돼|되|해|할|하|됩)|못\s*(?:해|하|할|드|보내|보낼|올리|올릴))")
            .unwrap()
    });
    REFUSAL.is_match(reply)
        || [
            "?",
            "？",
            "못 ",
            "어려",
            "어렵",
            "아니",
            "몰라",
            "확실하지",
            "하지 않",
            "하지는 않",
            "무리",
            "힘들",
            "보류",
            "미정",
            "할 수 없",
            "하지 못",
            "n't ",
            "생각하고",
            "고민하고",
        ]
        .iter()
        .any(|phrase| reply.contains(phrase))
        || ["not", "never", "cannot", "maybe", "if", "i think"]
            .iter()
            .any(|word| said(reply, word))
}

// "언제 받을 수 있나요?", "언제쯤 볼 수 있을까요?": waiting for something to arrive.
static ARRIVAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"언제\S*\s*(?:받을|볼|받아\s*볼)\s*수").unwrap());

// A request directed to another person can be evidence for that person's
// immediately following acceptance. Merely discussing someone cannot.
fn accepts(request: &str, answer: &str, name: &str) -> bool {
    let question = normalized(request);
    let question = question
        .trim_end_matches(['?', '？', ' ', '.'])
        .rsplit(['.', '!', '?', '。', '！', '？'])
        .next()
        .unwrap_or("")
        .trim();
    // A new addressee after a switch owns the request. Two addressees
    // in the same instruction are insufficient to ground an acceptance.
    let question = question
        .rsplit_once(", 대신 ")
        .map_or(question, |(_, tail)| tail);
    let reply = normalized(answer).replace('’', "'");
    if ADDRESS
        .captures_iter(question)
        .any(|address| &address[1] != name)
        || !participants::transcript_evidences_segment(question, name)
        || reluctant(&reply)
        || [
            "님이 ",
            "씨가 ",
            "쌤이 ",
            "님께서 ",
            "다른 사람이",
            "제가 대신",
            "저 대신",
        ]
        .iter()
        .any(|cue| reply.contains(cue))
    {
        return false;
    }
    let addressed = question.match_indices(name).any(|(at, _)| {
        if question[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
        {
            return false;
        }
        let tail = &question[at + name.len()..];
        let suffix = tail.trim_start();
        let Some(rest) = suffix
            .strip_prefix("님")
            .or_else(|| suffix.strip_prefix("씨"))
            .or_else(|| suffix.strip_prefix("쌤"))
            .or_else(|| suffix.strip_prefix("선생님"))
        else {
            return suffix.starts_with([',', ':'])
                || suffix.starts_with("아,")
                || suffix.starts_with("야,")
                || (at == 0 && tail.starts_with(' ') && !suffix.starts_with("대신"));
        };
        // "지현 님 자료는 언제 받을 수 있나요?" may ask somebody
        // else for her document. Require a direct address or a request
        // to act before relying on an adjacent volunteer in this case.
        if rest.starts_with(' ') {
            let words = rest.trim_start();
            if ["쪽 ", "팀 ", "부서 ", "측 ", "소속 "]
                .iter()
                .any(|p| words.starts_with(p))
                || ARRIVAL.find(words).is_some_and(|m| m.start() > 0)
            {
                return false;
            }
        }
        (rest.is_empty()
            || rest.starts_with([' ', ',', ':'])
            || ["이 ", "가 ", "께서 ", "은 ", "는 "]
                .iter()
                .any(|s| rest.starts_with(s)))
            && !["대신", "말고", "에게", "한테", "께 "]
                .iter()
                .any(|s| rest.trim_start().starts_with(s))
    });
    let asks = [
        "하시",
        "맡아",
        "맡으",
        "해주세요",
        "해 주",
        "해줘",
        "해 줘",
        "해주",
        "주실",
        "주시면",
        "하기로",
        "보기로",
        "부탁",
        "가능",
        "can you",
        "could you",
        "will you",
        "would you",
        "please",
    ]
    .iter()
    .any(|cue| question.contains(cue))
        || ARRIVAL.is_match(question);
    let agrees = ["알겠습니다", "i can ", "제가 받을", "제가 맡", "제가 준비"]
        .iter()
        .any(|cue| reply.contains(cue))
        || reply.starts_with("on it")
        || (reply.starts_with("네, ") && reply.trim_end_matches(['.', '!']).ends_with("을게요"))
        || (reply.contains("제가 ") && reply.contains("고 있어"))
        || explicit_offer(&reply);
    addressed && asks && agrees
}

pub(super) fn explicit_offer(line: &str) -> bool {
    let line = normalized(line).replace('’', "'");
    (line.starts_with("i'll ")
        || line.starts_with("i will ")
        || line.contains("할게")
        || line.contains("맡을게")
        || line.contains("알아볼게")
        || line.contains("잡을게")
        || line.contains("챙길게")
        || line.contains("하겠습니다")
        || line.contains("드릴게")
        || line.contains("보낼게")
        || line.contains("드리겠습니다")
        || line.contains("보내겠습니다"))
        && !reluctant(&line)
}

fn addressed_owner(m: &Meeting, request: &str, answer: &str, name: &str) -> bool {
    if accepts(request, answer, name) {
        return true;
    }
    // A spoken given name can confirm an already proposed full name,
    // only if the full introduction is unique within this recording.
    if name.chars().count() != 3 || !name.chars().all(|c| ('가'..='힣').contains(&c)) {
        return false;
    }
    let given = &name['가'.len_utf8()..];
    if !accepts(request, answer, given) {
        return false;
    }
    let mut introduced = false;
    for segment in &m.segments {
        introduced |= introduces(&segment.text, name);
        if same_given_name(&segment.text, name)
            || spoken_intros(&segment.text).any(|other| other != name && other.ends_with(given))
        {
            return false;
        }
    }
    introduced
}

fn adjacent(request: &super::Segment, answer: &super::Segment) -> bool {
    answer.start_ms >= request.start_ms && answer.start_ms.saturating_sub(request.end_ms) <= 5000
}

// A direct request can corroborate a later, independently named offer on
// the same voice. Require a named participant, a specific earlier acceptance,
// and no other addressee on that voice. Never infer a name from a role.
fn earlier_acceptance(
    m: &Meeting,
    voices: &[Option<usize>],
    index: usize,
    name: &str,
    people: &[super::Named],
) -> bool {
    let Some(voice) = voices.get(index).copied().flatten() else {
        return false;
    };
    let reply = &m.segments[index].text;
    if !reply.contains("제가 ")
        || !(explicit_offer(reply) || (reply.contains("을게요") && !reluctant(reply)))
    {
        return false;
    }
    let mut found = false;
    for (i, pair) in m.segments.windows(2).enumerate() {
        if voices.get(i + 1) != Some(&Some(voice))
            || !adjacent(&pair[0], &pair[1])
            || !pair[0].text.contains(['님', '씨', '쌤'])
        {
            continue;
        }
        for address in ADDRESS.captures_iter(&pair[0].text) {
            if !accepts(&pair[0].text, &pair[1].text, &address[1]) {
                continue;
            }
            if &address[1] != name {
                return false;
            }
            if i + 1 < index
                && voices
                    .get(i)
                    .is_some_and(|v| v.is_some() && *v != Some(voice))
                && people
                    .iter()
                    .any(|p| p.segment == i && normalized(&p.name) == name)
                && pair[1].text.contains("제가 ")
                && explicit_offer(&pair[1].text)
            {
                found = true;
            }
        }
    }
    found
}

/// Somebody else was asked by name just before, and this turn takes it on. One
/// number then covers two people, and the introduction may be the other one's.
fn answers_for_another(
    m: &Meeting,
    voices: &[Option<usize>],
    index: usize,
    name: &str,
    people: &[super::Named],
) -> bool {
    let Some(before) = index.checked_sub(1) else {
        return false;
    };
    let (request, reply) = (&m.segments[before], &m.segments[index]);
    voices.get(before) != voices.get(index)
        && adjacent(request, reply)
        && ADDRESS
            .captures_iter(&request.text)
            .map(|address| address[1].to_owned())
            .filter(|address| !job_title(address))
            .chain(people.iter().map(|p| normalized(&p.name)))
            .any(|other| !same_person(&other, name) && accepts(&request.text, &reply.text, &other))
}

pub(in super::super) fn standalone_role(name: &str) -> bool {
    let name = normalized(name);
    let mut words = name.split_whitespace().peekable();
    if matches!(words.peek(), Some(&("a" | "an" | "the"))) {
        words.next();
    }
    words.peek().is_some()
        && words.all(|word| {
            let word = word.trim_end_matches('님');
            let role_word = |word: &str| {
                [
                    ENGLISH_ROLES,
                    DEPARTMENTS,
                    RANKS,
                    AFFILIATION_ENDINGS,
                    OTHER_ROLES,
                ]
                .iter()
                .any(|words| words.contains(&word))
            };
            role_word(word)
                || DEPARTMENTS
                    .iter()
                    .chain(["장"].iter())
                    .any(|prefix| word.strip_prefix(prefix).is_some_and(role_word))
        })
}

pub(super) fn supported(
    m: &Meeting,
    voices: &[Option<usize>],
    index: usize,
    owner: &str,
    people: &[super::Named],
    known_role_name: bool,
) -> bool {
    let name = normalized(owner);
    let Some(row) = m.segments.get(index) else {
        return false;
    };
    if (standalone_role(&name) && !known_role_name)
        || name.is_empty()
        || name.chars().count() > 254
        || owner.chars().any(char::is_control)
    {
        return false;
    }
    let number = |i: usize| voices.get(i).copied().flatten();
    let voice = number(index);
    if conflicting_intro(&row.text, &name) {
        return false;
    }
    if introduces(&row.text, &name) {
        return true;
    }
    // Some microphones carry multiple people. Conflicting spoken
    // introductions invalidate the link across turns, even when the
    // model elected to use one name for a later commitment or the turn
    // before asked for that name.
    if voice.is_some()
        && (m
            .segments
            .iter()
            .enumerate()
            .any(|(i, segment)| number(i) == voice && conflicting_intro(&segment.text, &name))
            || people.iter().any(|p| {
                let other = normalized(&p.name);
                number(p.segment) == voice
                    && !same_person(&other, &name)
                    && m.segments
                        .get(p.segment)
                        .is_some_and(|s| introduces(&s.text, &other))
            }))
    {
        return false;
    }
    // Distinguish a handoff to the next speaker from a person answering
    // their own question. Without speaker labels require direct adjacency.
    if index > 0
        && adjacent(&m.segments[index - 1], row)
        && (voice.is_none() || number(index - 1) != voice)
        && addressed_owner(m, &m.segments[index - 1].text, &row.text, &name)
    {
        return true;
    }
    voice.is_some()
        && !answers_for_another(m, voices, index, &name, people)
        && (m
            .segments
            .iter()
            .enumerate()
            .any(|(i, segment)| number(i) == voice && introduces(&segment.text, &name))
            || earlier_acceptance(m, voices, index, &name, people))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_third_person_or_quoted_introduction_is_not_the_speaker() {
        for line in [
            "이번 담당자는 김하윤입니다. 제가 검수할게요.",
            "새로운 팀장은 김하윤입니다.",
            "다음 발표하실 분은 디자인팀 김하윤입니다.",
            "제 옆에 있는 김하윤입니다.",
            "제가 알기로는 김하윤입니다.",
            "김하윤입니다만 이라고 써 있네요.",
            "안건은 질문입니다. 문서에 ‘저는 김하윤입니다’라고 적혀 있어요.",
        ] {
            assert!(!introduces(line, "김하윤"), "{line}");
        }
        for line in [
            "안녕하세요, 개발팀 김하윤입니다.",
            "안녕하세요. 저는 개발팀 김하윤이라고 합니다.",
            "김하윤이에요. 제가 할게요.",
            "저는 구매팀 김하윤이라고 해요.",
        ] {
            assert!(introduces(line, "김하윤"), "{line}");
        }
        assert!(introduces(
            "Hi, Daniel Choi here. I'm covering iOS.",
            "daniel choi"
        ));
        assert!(!introduces(
            "Ask Daniel Choi here to explain.",
            "daniel choi"
        ));
        assert!(!introduces("She wrote: ‘I am Mina.’", "mina"));
        assert!(!introduces("Is this Alex here?", "alex"));
    }

    #[test]
    fn active_work_and_ordinary_role_introductions_are_evidence() {
        for line in [
            "영업지원실 박지훈입니다.",
            "콘텐츠 담당 박지훈입니다.",
            "디렉터 박지훈입니다.",
            "저는 고객 지원팀 박지훈이에요.",
            "저는 QA 쪽 박지훈입니다.",
        ] {
            assert!(introduces(line, "박지훈"), "{line}");
        }
        for line in [
            "이번 프로젝트 담당자는 박지훈입니다.",
            "제 동료 박지훈입니다.",
            "제 담당 박지훈입니다.",
            "소개할 분은 콘텐츠 담당 박지훈입니다.",
            "그분은 박지훈입니다.",
            "불참한 사람은 박지훈입니다.",
        ] {
            assert!(!introduces(line, "박지훈"), "{line}");
        }
        assert!(accepts(
            "숙소는 소연 씨가 알아보기로 했죠?",
            "네, 제가 두 군데 견주고 있어요.",
            "소연"
        ));
        assert!(accepts(
            "Jin, can you send a diff?",
            "I'll send the diff today.",
            "jin"
        ));
        assert!(!accepts(
            "소연 씨가 맡아 주세요.",
            "지금 다른 분이 작업하고 있어요.",
            "소연"
        ));
        assert!(!accepts(
            "소연 씨가 맡아 주세요.",
            "네, 제가 조금 더 생각하고 있어요.",
            "소연"
        ));
        assert!(!accepts(
            "Jin, can you update it?",
            "Someone else is on it.",
            "jin"
        ));
    }

    #[test]
    fn clarifying_whose_document_is_missing_does_not_name_the_person_offering_to_send_it() {
        for question in [
            "지현 님 쪽 자료는 언제 받을 수 있을까요?",
            "지현 님 자료는 언제 받을 수 있나요?",
            "지현 씨 팀 자료를 대신 보내 주실 수 있을까요?",
            "지현 님 시안은 언제쯤 볼 수 있을까요?",
            "지현 님 최종본 언제 받아볼 수 있어요?",
        ] {
            assert!(
                !accepts(question, "제가 정리해서 내일 보낼게요.", "지현"),
                "{question}"
            );
        }
        for question in [
            "지현 님, 언제 받을 수 있을까요?",
            "지현 님, 시안은 언제쯤 볼 수 있을까요?",
            "지현 님 언제 받아볼 수 있어요?",
        ] {
            assert!(
                accepts(question, "제가 정리해서 내일 보낼게요.", "지현"),
                "{question}"
            );
        }
        assert!(accepts(
            "지현 님, 개선안 좀 정리해 주실래요?",
            "네, 제가 금요일까지 제안해 드릴게요.",
            "지현"
        ));
        assert!(accepts(
            "지현 님 자료 좀 정리해 주세요.",
            "네, 초안 할게요.",
            "지현"
        ));
        for answer in [
            "네, 제가 알아볼게요.",
            "네, 제가 잡을게요.",
            "제가 챙길게요.",
        ] {
            assert!(accepts("지현 씨, 부탁드려요.", answer, "지현"));
        }
        for answer in [
            "제가 안할게요.",
            "저는 안해요.",
            "제가 못할게요.",
            "그날은안돼요.",
        ] {
            assert!(!explicit_offer(answer));
        }
    }

    #[test]
    fn a_request_for_a_recipient_or_a_refusal_is_not_an_acceptance() {
        for line in [
            "지현 씨에게 부탁해 주세요.",
            "지현 님께 자료를 전달해 주시죠.",
            "지현 씨한테 확인 부탁해요.",
            "지현 씨 대신 해주세요.",
        ] {
            assert!(!accepts(line, "네, 제가 할게요.", "지현"), "{line}");
        }
        for line in [
            "제가 하기는 어려워요.",
            "제가 못 해요.",
            "제가 아니에요.",
            "저는 안 할게요.",
            "제가 맞을까요?",
            "제가 내용을 잘 몰라요.",
        ] {
            assert!(!accepts("지현 씨가 맡아 주세요.", line, "지현"), "{line}");
            assert!(!explicit_offer(line), "{line}");
        }
        assert!(accepts(
            "Jin, could you send the notes?",
            "I can do that.",
            "jin"
        ));
        assert!(!accepts(
            "Jin, could you send the notes?",
            "I can ask, but I cannot do it.",
            "jin"
        ));
        assert!(!explicit_offer("I will never share it."));
        assert!(accepts(
            "숙소는 지현 씨가 알아보기로 했죠?",
            "네, 제가 두 군데 비교하고 있어요.",
            "지현"
        ));
        assert!(accepts("지현 님, 맡아 주세요.", "알겠습니다.", "지현"));
    }
}
