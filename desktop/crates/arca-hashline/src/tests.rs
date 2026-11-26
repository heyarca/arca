//! Ports of every canonical hashline test (the Swift `HashlineTests`), with the same
//! inputs and expected outputs, plus CRLF, trailing-newline, Korean and emoji cases.

use crate::apply::Parsed;
use crate::{
    Edit, Failure, LineRef, Op, apply, format, format_line, line_hash, lines, mismatch_message,
    normalize_ref, parse_ref, parse_ref_with_hint, strip_line_prefixes, validate,
};

fn anchor(lines: &[String], number: i64) -> String {
    crate::tag(number, &lines[(number - 1) as usize])
}

fn apply_one(lines: &[String], edits: Vec<Edit>) -> Result<Vec<String>, Failure> {
    apply(&edits, lines).map(|report| report.lines)
}

fn replace_one(lines: &[String], pos: i64, new: Vec<String>) -> Result<Vec<String>, Failure> {
    apply_one(
        lines,
        vec![Edit::new(Op::Replace, new).with_pos(anchor(lines, pos))],
    )
}

fn replace_range_one(
    lines: &[String],
    pos: i64,
    end: i64,
    new: Vec<String>,
) -> Result<Vec<String>, Failure> {
    apply_one(
        lines,
        vec![
            Edit::new(Op::Replace, new)
                .with_pos(anchor(lines, pos))
                .with_end(anchor(lines, end)),
        ],
    )
}

// MARK: - Hash

#[test]
fn xxh32_matches_the_official_vector() {
    assert_eq!(crate::hash::xxh32(b"abc", 0), 0x32D1_53FF);
    assert_eq!(crate::hash::xxh32(&[], 0), 0x02CC_5D05);
    assert_eq!(crate::hash::xxh32(b"abc", 9), 4_270_824_909);
    let long: Vec<u8> = (0..100).map(|i| ((i * 7 + 3) % 251) as u8).collect();
    assert_eq!(crate::hash::xxh32(&long, 0x1234_5678), 2_380_649_750);
}

/// Every tag the canonical engine gives these lines.
#[test]
fn matches_the_canonical_goldens() {
    let expected: [(i64, &str, &str); 23] = [
        (1, "function hello() {", "RM"),
        (2, "  console.log(\"hi\");", "YH"),
        (3, "}", "RZ"),
        (4, "", "RW"),
        (5, "   ", "BT"),
        (6, "---", "SM"),
        (1, "윤성이 형과 만든 특허 유사도 분석 앱", "KP"),
        (
            2,
            "- 화자 1은 버전 1이 특허 유사도 분석까지만 제공한다고 말했다.",
            "VZ",
        ),
        (3, "## 논의", "KJ"),
        (
            7,
            "**v2 핵심 기능: AI 보고서 생성과 KIPRIS Chrome 플러그인**",
            "NV",
        ),
        (8, "  - 들여쓴 항목", "BV"),
        (9, "trailing spaces   ", "JS"),
        (10, "tab\tinside", "XW"),
        (11, "CRLF line\r", "NW"),
        (12, "이모지 🎉 포함", "YB"),
        (13, "1. 숫자 목록", "BW"),
        (14, "|", "QY"),
        (15, "* * *", "RP"),
        (16, "Ｆｕｌｌｗｉｄｔｈ", "WN"),
        (17, "e\u{301} decomposed", "TQ"),
        (18, "\u{e9} composed", "HP"),
        (19, "가 \u{a0}나", "BZ"),
        (20, &"a".repeat(100), "NX"),
    ];
    for (number, text, id) in expected {
        assert_eq!(line_hash(number, text), id, "{number} {text}");
        assert_eq!(format_line(number, text), format!("{number}#{id}|{text}"));
    }
}

#[test]
fn returns_a_deterministic_two_letter_id() {
    let hash = line_hash(1, "function hello() {");
    assert_eq!(hash, line_hash(1, "function hello() {"));
    assert!(hash.len() == 2 && hash.chars().all(|c| "ZPMQVRWSNKTXJBYH".contains(c)));
}

#[test]
fn significant_lines_hash_the_same_on_any_line() {
    assert_eq!(
        line_hash(1, "function hello() {"),
        line_hash(2, "function hello() {")
    );
}

#[test]
fn punctuation_only_lines_mix_in_the_line_number() {
    assert_ne!(line_hash(1, "{}"), line_hash(2, "{}"));
}

#[test]
fn leading_indent_changes_the_hash() {
    assert_ne!(
        line_hash(1, "function hello() {"),
        line_hash(1, "  function hello() {")
    );
}

#[test]
fn trailing_white_space_and_carriage_return_do_not_change_the_hash() {
    assert_eq!(
        line_hash(1, "function hello() {"),
        line_hash(1, "function hello() {  ")
    );
    assert_eq!(
        line_hash(1, "function hello() {"),
        line_hash(1, "function hello() {\r")
    );
}

// MARK: - Tags

#[test]
fn parses_tags() {
    let cases: [(&str, i64, &str); 7] = [
        ("42#VK", 42, "VK"),
        ("LINE42#VK", 42, "VK"),
        (">>> 42#VK|const value = 1", 42, "VK"),
        (">>> 42#VK", 42, "VK"),
        ("42 # VK", 42, "VK"),
        ("+ 3#MQ", 3, "MQ"),
        ("1#HK|alpha\n2#KM|bravo", 1, "HK"),
    ];
    for (text, line, hash) in cases {
        assert_eq!(parse_ref(text), Ok(LineRef::new(line, hash)), "{text}");
    }
}

#[test]
fn refuses_bad_tags_with_the_canonical_messages() {
    assert_eq!(
        parse_ref("42:VK"),
        Err(Failure::InvalidReference(
            "Invalid line reference format: \"42:VK\". Expected format: \"{line_number}#{hash_id}\"".to_string()
        ))
    );
    for text in ["LINE#HK", "POS#VK", "line-ref#VK", "line.ref#VK"] {
        match parse_ref(text) {
            Err(err) => assert!(err.message().contains("is not a line number"), "{text}"),
            Ok(parsed) => panic!("expected a refusal for {text}, got {parsed:?}"),
        }
    }
    assert_eq!(
        parse_ref("line-ref#VK"),
        Err(Failure::InvalidReference(
            "Invalid line reference: \"line-ref#VK\". \"line-ref\" is not a line number. Use the actual line number from the tagged lines.".to_string()
        ))
    );
}

#[test]
fn accepts_a_matching_tag() {
    let lines = vec![
        "function hello() {".to_string(),
        "  return 42".to_string(),
        "}".to_string(),
    ];
    let parsed = parse_ref(&anchor(&lines, 1)).unwrap();
    validate(&[parsed], &lines).unwrap();
}

#[test]
fn refuses_a_stale_tag_with_the_fresh_one() {
    match validate(
        &[LineRef::new(1, "ZZ")],
        &["function hello() {".to_string()],
    ) {
        Err(Failure::Mismatch {
            lines: changed,
            remaps,
            message,
        }) => {
            assert_eq!(changed, vec![1]);
            assert_eq!(
                remaps.get("1#ZZ").map(String::as_str),
                Some(crate::tag(1, "function hello() {").as_str())
            );
            assert!(message.contains(&format!(">>> {}", crate::tag(1, "function hello() {"))));
        }
        other => panic!("expected a mismatch, got {other:?}"),
    }
    match validate(
        &[LineRef::new(2, "ZZ")],
        &[
            "one".to_string(),
            "two".to_string(),
            "three".to_string(),
            "four".to_string(),
        ],
    ) {
        Err(err) => assert!(
            err.message()
                .contains(&format!(">>> {}|two", crate::tag(2, "two")))
        ),
        Ok(()) => panic!("expected a mismatch"),
    }
}

/// The canonical message for two stale tags far apart.
#[test]
fn mismatch_message_matches_the_canonical_text() {
    let lines: Vec<String> = (1..=8).map(|n| format!("l{n}")).collect();
    let edits = vec![
        Edit::new(Op::Replace, vec!["x".to_string()]).with_pos("2#BP"),
        Edit::new(Op::Replace, vec!["y".to_string()]).with_pos("7#TR"),
    ];
    match apply(&edits, &lines) {
        Err(Failure::Mismatch { message, .. }) => assert_eq!(
            message,
            "2 lines have changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).\n\n    1#YM|l1\n>>> 2#RX|l2\n    3#KW|l3\n    4#YK|l4\n    5#XN|l5\n    6#BB|l6\n>>> 7#XP|l7\n    8#PP|l8"
        ),
        other => panic!("expected a mismatch, got {other:?}"),
    }
}

#[test]
fn suggests_the_line_where_the_hash_is() {
    let lines = vec![
        "function hello() {".to_string(),
        "  return 42".to_string(),
        "}".to_string(),
    ];
    let hash = line_hash(1, &lines[0]);
    for edits in [
        vec![Edit::new(Op::Replace, vec!["x".to_string()]).with_pos(format!("LINE#{hash}"))],
        vec![
            Edit::new(Op::Replace, vec!["}".to_string()]).with_pos(anchor(&lines, 3)),
            Edit::new(Op::Replace, vec!["x".to_string()]).with_pos(format!("x#{hash}")),
        ],
    ] {
        match apply(&edits, &lines) {
            Err(err) => assert!(
                err.message()
                    .ends_with(&format!("Did you mean \"1#{hash}\"?")),
                "{err}"
            ),
            Ok(report) => panic!("expected a refusal, got {report:?}"),
        }
    }
}

// MARK: - Edits

#[test]
fn replaces_one_line_and_a_range() {
    let lines = s(&["line 1", "line 2", "line 3", "line 4"]);
    assert_eq!(
        replace_one(&lines, 2, s(&["new line 2"])),
        Ok(s(&["line 1", "new line 2", "line 3", "line 4"]))
    );
    assert_eq!(
        replace_range_one(&lines, 2, 3, s(&["replaced"])),
        Ok(s(&["line 1", "replaced", "line 4"]))
    );
}

#[test]
fn inserts_after_and_before() {
    let lines = s(&["line 1", "line 2", "line 3"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![Edit::new(Op::Append, s(&["inserted"])).with_pos(anchor(&lines, 2))]
        ),
        Ok(s(&["line 1", "line 2", "inserted", "line 3"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![Edit::new(Op::Prepend, s(&["before 2"])).with_pos(anchor(&lines, 2))]
        ),
        Ok(s(&["line 1", "before 2", "line 2", "line 3"]))
    );
}

#[test]
fn refuses_empty_inserts() {
    let lines = s(&["line 1", "line 2"]);
    for op in [Op::Append, Op::Prepend] {
        match apply_one(
            &lines,
            vec![Edit::new(op, vec![]).with_pos(anchor(&lines, 1))],
        ) {
            Err(err) => assert!(err.message().contains("non-empty")),
            Ok(report) => panic!("expected a refusal, got {report:?}"),
        }
    }
    // An append that only repeats its anchor line is empty too.
    assert!(matches!(
        apply_one(
            &lines,
            vec![Edit::new(Op::Append, s(&["line 1"])).with_pos(anchor(&lines, 1))]
        ),
        Err(Failure::EmptyInsert(_))
    ));
}

#[test]
fn applies_mixed_edits_bottom_up() {
    let lines = s(&["line 1", "line 2", "line 3"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Append, s(&["inserted"])).with_pos(anchor(&lines, 1)),
                Edit::new(Op::Replace, s(&["modified"])).with_pos(anchor(&lines, 3)),
            ]
        ),
        Ok(s(&["line 1", "inserted", "line 2", "modified"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Prepend, s(&["before line 2"])).with_pos(anchor(&lines, 2)),
                Edit::new(Op::Replace, s(&["modified line 2"])).with_pos(anchor(&lines, 2)),
            ]
        ),
        Ok(s(&["line 1", "before line 2", "modified line 2", "line 3"]))
    );
}

#[test]
fn keeps_the_canonical_order_for_the_same_anchor() {
    let lines = s(&["a", "b"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Append, s(&["first"])).with_pos(anchor(&lines, 2)),
                Edit::new(Op::Append, s(&["second"])).with_pos(anchor(&lines, 2)),
            ]
        ),
        Ok(s(&["a", "b", "second", "first"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Prepend, s(&["first"])).with_pos(anchor(&lines, 2)),
                Edit::new(Op::Prepend, s(&["second"])).with_pos(anchor(&lines, 2)),
            ]
        ),
        Ok(s(&["a", "second", "first", "b"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Append, s(&["end"])),
                Edit::new(Op::Append, s(&["after a"])).with_pos(anchor(&lines, 1)),
            ]
        ),
        Ok(s(&["a", "after a", "b", "end"]))
    );
}

#[test]
fn drops_identical_edits_including_spaced_tags() {
    let lines = s(&["line 1", "line 2"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Append, s(&["inserted"])).with_pos(anchor(&lines, 1)),
                Edit::new(Op::Append, s(&["inserted"])).with_pos(anchor(&lines, 1)),
            ]
        ),
        Ok(s(&["line 1", "inserted", "line 2"]))
    );
    let hash = line_hash(1, "line 1");
    let report = apply(
        &[
            Edit::new(Op::Append, s(&["inserted"])).with_pos(format!("1#{hash}")),
            Edit::new(Op::Append, s(&["inserted"])).with_pos(format!(" 1 # {hash} ")),
        ],
        &lines,
    )
    .unwrap();
    assert_eq!(report.deduplicated_edits, 1);
    assert_eq!(report.lines, s(&["line 1", "inserted", "line 2"]));
}

#[test]
fn keeps_a_literal_backslash_n() {
    let lines = s(&["line 1", "line 2", "line 3"]);
    assert_eq!(
        replace_one(&lines, 2, s(&["join(\\n)"])),
        Ok(s(&["line 1", "join(\\n)", "line 3"]))
    );
}

/// The canonical engine also drops a leading diff `+`. In a note that is text, so it
/// stays here.
#[test]
fn strips_copied_tag_prefixes_and_keeps_a_leading_plus() {
    let lines = s(&["line 1", "line 2", "line 3"]);
    assert_eq!(
        replace_one(&lines, 2, s(&["1#VK|first", "2#NP|second"])),
        Ok(s(&["line 1", "first", "second", "line 3"]))
    );
    assert_eq!(
        replace_one(&lines, 2, s(&["+15% growth"])),
        Ok(s(&["line 1", "+15% growth", "line 3"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Append, s(&["+ plus item", "+82 10 0000 0000"]))
                    .with_pos(anchor(&lines, 3))
            ]
        ),
        Ok(s(&[
            "line 1",
            "line 2",
            "line 3",
            "+ plus item",
            "+82 10 0000 0000"
        ]))
    );
    assert_eq!(
        strip_line_prefixes(&s(&["- item one", "- item two", ""])),
        s(&["- item one", "- item two", ""])
    );
    assert_eq!(
        strip_line_prefixes(&s(&["++conflict", "++another"])),
        s(&["++conflict", "++another"])
    );
    // Fewer than half of the non-empty lines carry a prefix: kept.
    assert_eq!(
        strip_line_prefixes(&s(&["1#VK|a", "b", "c"])),
        s(&["1#VK|a", "b", "c"])
    );
}

#[test]
fn drops_an_echoed_anchor_line() {
    let lines = s(&["line 1", "line 2"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![Edit::new(Op::Append, s(&["line 1", "inserted"])).with_pos(anchor(&lines, 1))]
        ),
        Ok(s(&["line 1", "inserted", "line 2"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![Edit::new(Op::Prepend, s(&["inserted", "line 2"])).with_pos(anchor(&lines, 2))]
        ),
        Ok(s(&["line 1", "inserted", "line 2"]))
    );
}

#[test]
fn restores_and_removes_indent_as_the_canonical_engine() {
    assert_eq!(
        replace_one(&s(&["if (x) {", "  return 1", "}"]), 2, s(&["return 2"])),
        Ok(s(&["if (x) {", "  return 2", "}"]))
    );
    assert_eq!(
        replace_one(&s(&["# Title", "\t1절", "content"]), 2, s(&["1절"])),
        Ok(s(&["# Title", "1절", "content"]))
    );
    assert_eq!(
        replace_one(
            &s(&["function foo() {", "    indented", "}"]),
            2,
            s(&["indented"])
        ),
        Ok(s(&["function foo() {", "indented", "}"]))
    );
    assert_eq!(
        replace_range_one(
            &s(&["if (x) {", "  return 1", "  return 2", "}"]),
            2,
            3,
            s(&["return 3", "return 4"])
        ),
        Ok(s(&["if (x) {", "  return 3", "  return 4", "}"]))
    );
    assert_eq!(
        replace_one(
            &s(&["- item", "  - nested old", "- last"]),
            2,
            s(&["- nested new"])
        ),
        Ok(s(&["- item", "  - nested new", "- last"]))
    );
}

#[test]
fn strips_exact_boundary_echo_only() {
    assert_eq!(
        replace_range_one(
            &s(&["before", "old 1", "old 2", "after"]),
            2,
            3,
            s(&["before", "new 1", "new 2", "after"])
        ),
        Ok(s(&["before", "new 1", "new 2", "after"]))
    );
    let lines = s(&[
        "    before_context",
        "old_line_1",
        "old_line_2",
        "old_line_3",
        "    after_context",
    ]);
    assert_eq!(
        replace_range_one(
            &lines,
            2,
            4,
            s(&[
                "    before_context",
                "new_line_1",
                "new_line_2",
                "      after_context"
            ])
        ),
        Ok(s(&[
            "    before_context",
            "new_line_1",
            "new_line_2",
            "      after_context",
            "    after_context"
        ]))
    );
    // A neighbour that differs in white space is not an echo.
    assert_eq!(
        replace_range_one(
            &s(&["one", "two", "three", "four"]),
            2,
            3,
            s(&[" one", "TWO", "THREE", "four"])
        ),
        Ok(s(&["one", " one", "TWO", "THREE", "four"]))
    );
}

#[test]
fn keeps_blank_lines_in_a_range_replace() {
    let lines = s(&[
        "",
        "동해물과 백두산이 마르고 닳도록",
        "하느님이 보우하사 우리나라 만세",
        "",
        "무궁화 삼천리 화려강산",
        "대한사람 대한으로 길이 보전하세",
        "",
    ]);
    let new = s(&[
        "",
        "  동해물과 백두산이 마르고 닳도록",
        "  하느님이 보우하사 우리나라 만세",
        "",
        "  무궁화 삼천리 화려강산",
        "  대한사람 대한으로 길이 보전하세",
        "",
    ]);
    assert_eq!(replace_range_one(&lines, 1, 7, new.clone()), Ok(new));
}

/// Not ported: the canonical engine joins new lines that re-wrap one original line.
/// In a note a line break is content, and the rule drops text when two neighbouring
/// lines share words, so new lines are stored as written.
#[test]
fn keeps_re_wrapped_lines_as_written() {
    assert_eq!(
        replace_range_one(
            &s(&["The team agreed to ship the beta in May.", "Next item"]),
            1,
            1,
            s(&["The team agreed to ship", "the beta in May."])
        ),
        Ok(s(&[
            "The team agreed to ship",
            "the beta in May.",
            "Next item"
        ]))
    );
    assert_eq!(
        replace_range_one(
            &s(&[
                "the plan is to ship in May",
                "ship in May and review in June"
            ]),
            1,
            2,
            s(&["the plan is to", "ship in", "May", "and review in June"])
        ),
        Ok(s(&[
            "the plan is to",
            "ship in",
            "May",
            "and review in June"
        ]))
    );
    assert_eq!(
        replace_range_one(
            &s(&[
                "- 예산은 다음 주 화요일 회의에서 정해요",
                "다음 주 화요일 회의에서 정해요"
            ]),
            1,
            2,
            s(&["- 예산은", "다음 주 화요일", "회의에서 정해요"])
        ),
        Ok(s(&["- 예산은", "다음 주 화요일", "회의에서 정해요"]))
    );
    assert_eq!(
        replace_range_one(&s(&["aaa bbb", "bbb ccc"]), 1, 2, s(&["aaa", "bbb", "ccc"])),
        Ok(s(&["aaa", "bbb", "ccc"]))
    );
}

/// Not ported: the canonical engine splits one merged line back over the range (at
/// "; " and code operators). That is wrong for prose, so a merged line stays one line
/// here.
#[test]
fn does_not_split_a_merged_line() {
    assert_eq!(
        replace_range_one(
            &s(&["const a = 1;", "const b = 2;"]),
            1,
            2,
            s(&["const a = 10; const b = 20;"])
        ),
        Ok(s(&["const a = 10; const b = 20;"]))
    );
    assert_eq!(
        replace_range_one(
            &s(&["Rowan met Yun.", "They agreed on May."]),
            1,
            2,
            s(&["Rowan met Yun. They agreed on May."])
        ),
        Ok(s(&["Rowan met Yun. They agreed on May."]))
    );
}

#[test]
fn appends_and_prepends_without_anchor() {
    assert_eq!(
        apply_one(
            &s(&["line 1", "line 2"]),
            vec![
                Edit::new(Op::Append, s(&["line 3"])),
                Edit::new(Op::Prepend, s(&["line 0"])),
            ]
        ),
        Ok(s(&["line 0", "line 1", "line 2", "line 3"]))
    );
    assert_eq!(
        apply_one(&s(&[""]), vec![Edit::new(Op::Append, s(&["line1"]))]),
        Ok(s(&["line1"]))
    );
    assert_eq!(
        apply_one(&s(&[""]), vec![Edit::new(Op::Prepend, s(&["line1"]))]),
        Ok(s(&["line1"]))
    );
    assert_eq!(
        apply_one(&[], vec![Edit::new(Op::Append, s(&["first"]))]),
        Ok(s(&["first"]))
    );
}

#[test]
fn refuses_overlapping_ranges_and_allows_separate_ones() {
    let lines = s(&["line 1", "line 2", "line 3", "line 4", "line 5"]);
    let a = Edit::new(Op::Replace, s(&["replaced A"]))
        .with_pos(anchor(&lines, 1))
        .with_end(anchor(&lines, 3));
    let b = Edit::new(Op::Replace, s(&["replaced B"]))
        .with_pos(anchor(&lines, 2))
        .with_end(anchor(&lines, 4));
    for edits in [vec![a.clone(), b.clone()], vec![b, a]] {
        match apply_one(&lines, edits) {
            Err(Failure::Overlap(message)) => assert!(message.contains("Overlapping"), "{message}"),
            other => panic!("expected an overlap, got {other:?}"),
        }
    }
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["replaced A"]))
                    .with_pos(anchor(&lines, 1))
                    .with_end(anchor(&lines, 2)),
                Edit::new(Op::Replace, s(&["replaced B"]))
                    .with_pos(anchor(&lines, 4))
                    .with_end(anchor(&lines, 5)),
            ]
        ),
        Ok(s(&["replaced A", "line 3", "replaced B"]))
    );
}

/// Not in the canonical engine: two different replaces of one line, or a line replace
/// inside a range, would otherwise let one silently win.
#[test]
fn refuses_two_replaces_of_the_same_line() {
    let lines = s(&["a", "b", "c"]);
    let refused = [
        vec![
            Edit::new(Op::Replace, s(&["x"])).with_pos(anchor(&lines, 2)),
            Edit::new(Op::Replace, s(&["y"])).with_pos(anchor(&lines, 2)),
        ],
        vec![
            Edit::new(Op::Replace, s(&["x"]))
                .with_pos(anchor(&lines, 1))
                .with_end(anchor(&lines, 3)),
            Edit::new(Op::Replace, s(&["y"])).with_pos(anchor(&lines, 2)),
        ],
    ];
    for edits in refused {
        assert!(apply_one(&lines, edits).is_err());
    }
    assert!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["x"])).with_pos(anchor(&lines, 2)),
                Edit::new(Op::Replace, s(&["x"])).with_pos(anchor(&lines, 2)),
            ]
        )
        .is_ok()
    );
}

#[test]
fn refuses_out_of_range_and_start_after_end() {
    assert_eq!(
        apply(
            &[Edit::new(Op::Replace, s(&["B"])).with_pos("5#ZZ")],
            &s(&["alpha", "bravo"])
        ),
        Err(Failure::OutOfRange { line: 5, count: 2 })
    );
    let lines = s(&["a", "b", "c"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["x"]))
                    .with_pos(anchor(&lines, 3))
                    .with_end(anchor(&lines, 1))
            ]
        ),
        Err(Failure::InvalidRange { start: 3, end: 1 })
    );
}

#[test]
fn counts_edits_that_change_nothing() {
    let lines = s(&["hello", "world"]);
    let report = apply(
        &[Edit::new(Op::Replace, s(&["hello"])).with_pos(anchor(&lines, 1))],
        &lines,
    )
    .unwrap();
    assert_eq!(report.noop_edits, 1);
    assert_eq!(report.lines, lines);
    assert_eq!(replace_one(&lines, 1, vec![]), Ok(s(&["world"])));
}

#[test]
fn a_bad_tag_anywhere_refuses_the_whole_call() {
    let lines = s(&["a", "b", "c"]);
    let edits = vec![
        Edit::new(Op::Replace, s(&["A"])).with_pos(anchor(&lines, 1)),
        Edit::new(Op::Replace, s(&["x"])).with_pos(format!("3#{}", line_hash(3, "C"))),
    ];
    assert!(apply_one(&lines, edits).is_err());
}

#[test]
fn korean_edits_match_the_canonical_engine() {
    let lines = s(&["## 요약", "윤성님이 요약을 보내요.", "- 다음 회의는 금요일"]);
    assert_eq!(anchor(&lines, 2), "2#JR");
    assert_eq!(anchor(&lines, 3), "3#RX");
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["태양님이 요약을 보내요."])).with_pos("2#JR"),
                Edit::new(Op::Append, s(&["- 예산은 다음 주에 정해요"])).with_pos("3#RX"),
            ]
        ),
        Ok(s(&[
            "## 요약",
            "태양님이 요약을 보내요.",
            "- 다음 회의는 금요일",
            "- 예산은 다음 주에 정해요"
        ]))
    );
}

// MARK: - Inserts next to replaced lines

/// The whole call is refused when an insert is anchored inside a replaced range.
#[test]
fn refuses_an_insert_inside_a_replaced_range() {
    let lines: Vec<String> = (1..=8).map(|n| format!("line {n}")).collect();
    let range = Edit::new(Op::Replace, s(&["one line"]))
        .with_pos(anchor(&lines, 5))
        .with_end(anchor(&lines, 8));
    let inserts = [
        Edit::new(Op::Append, s(&["x"])).with_pos(anchor(&lines, 6)),
        Edit::new(Op::Append, s(&["x"])).with_pos(anchor(&lines, 5)),
        Edit::new(Op::Prepend, s(&["x"])).with_pos(anchor(&lines, 6)),
        Edit::new(Op::Prepend, s(&["x"])).with_pos(anchor(&lines, 8)),
    ];
    for insert in inserts {
        for edits in [
            vec![range.clone(), insert.clone()],
            vec![insert, range.clone()],
        ] {
            match apply_one(&lines, edits) {
                Err(Failure::Overlap(message)) => {
                    assert!(message.contains("is inside lines 5-8"), "{message}")
                }
                other => panic!("expected an overlap, got {other:?}"),
            }
        }
    }
}

/// The gaps at both ends of a replaced range stay free.
#[test]
fn inserts_at_both_ends_of_a_replaced_range() {
    let lines = s(&["a", "b", "c", "d"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["B", "B2", "B3"]))
                    .with_pos(anchor(&lines, 2))
                    .with_end(anchor(&lines, 3)),
                Edit::new(Op::Append, s(&["after"])).with_pos(anchor(&lines, 3)),
                Edit::new(Op::Prepend, s(&["before"])).with_pos(anchor(&lines, 2)),
            ]
        ),
        Ok(s(&["a", "before", "B", "B2", "B3", "after", "d"]))
    );
}

/// An append after a replaced line lands after the whole replacement.
#[test]
fn appends_after_the_whole_replacement_of_its_anchor() {
    let lines = s(&["- item"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Append, s(&["- added"])).with_pos(anchor(&lines, 1)),
                Edit::new(Op::Replace, s(&["- one", "- two", "- three"]))
                    .with_pos(anchor(&lines, 1)),
            ]
        ),
        Ok(s(&["- one", "- two", "- three", "- added"]))
    );
}

/// A deleted line can still anchor inserts.
#[test]
fn inserts_around_a_deleted_line() {
    let lines = s(&["a", "b", "c"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, vec![]).with_pos(anchor(&lines, 3)),
                Edit::new(Op::Prepend, s(&["x", "y"])).with_pos(anchor(&lines, 3)),
            ]
        ),
        Ok(s(&["a", "b", "x", "y"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, vec![]).with_pos(anchor(&lines, 3)),
                Edit::new(Op::Append, s(&["z"])).with_pos(anchor(&lines, 3)),
            ]
        ),
        Ok(s(&["a", "b", "z"]))
    );
    let only = s(&["only"]);
    assert_eq!(
        apply_one(
            &only,
            vec![
                Edit::new(Op::Replace, vec![]).with_pos(anchor(&only, 1)),
                Edit::new(Op::Prepend, s(&["new"])).with_pos(anchor(&only, 1)),
            ]
        ),
        Ok(s(&["new"]))
    );
}

/// The echo of an anchor line is recognised against the line as the caller read it,
/// also when another edit of the same call sits there.
#[test]
fn strips_the_anchor_echo_against_the_original_line() {
    let lines = s(&["a", "- anchor", "c"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Prepend, s(&["first"])).with_pos(anchor(&lines, 2)),
                Edit::new(Op::Prepend, s(&["second", "- anchor"])).with_pos(anchor(&lines, 2)),
            ]
        ),
        Ok(s(&["a", "second", "first", "- anchor", "c"]))
    );
}

/// `end` given alone is the range end, so the echo of the line after the range is
/// dropped.
#[test]
fn treats_end_alone_as_a_range_of_one_line() {
    let lines = s(&["keep", "old", "***"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![Edit::new(Op::Replace, s(&["new", "more", "***"])).with_end(anchor(&lines, 2))]
        ),
        Ok(s(&["keep", "new", "more", "***"]))
    );
}

/// The echo of the line after a range is recognised against the lines as the caller
/// read them, not against lines appended in the same call.
#[test]
fn strips_the_range_echo_against_the_original_lines() {
    let lines = s(&["a", "b", "c", "d line"]);
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["B", "C", "C2", "d line"]))
                    .with_pos(anchor(&lines, 2))
                    .with_end(anchor(&lines, 3)),
                Edit::new(Op::Append, s(&["x"])).with_pos(anchor(&lines, 3)),
            ]
        ),
        Ok(s(&["a", "B", "C", "C2", "x", "d line"]))
    );
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["B", "C", "x"]))
                    .with_pos(anchor(&lines, 2))
                    .with_end(anchor(&lines, 3)),
                Edit::new(Op::Append, s(&["x"])).with_pos(anchor(&lines, 3)),
            ]
        ),
        Ok(s(&["a", "B", "C", "x", "x", "d line"]))
    );
}

// MARK: - Normalising

#[test]
fn normalises_anchors_as_the_canonical_engine() {
    let lines: Vec<String> = (1..=8).map(|n| format!("line {n}")).collect();
    let parsed =
        |edit: &Edit| Parsed::parse(edit, 0, &lines).map(|p| (p.pos.clone(), p.end.clone()));
    assert_eq!(
        parsed(&Edit::new(Op::Replace, s(&["updated"])).with_pos("2#VK")),
        Ok((Some("2#VK".to_string()), None))
    );
    assert_eq!(
        parsed(
            &Edit::new(Op::Replace, s(&["a", "b"]))
                .with_pos("2#VK")
                .with_end("4#MB")
        ),
        Ok((Some("2#VK".to_string()), Some("4#MB".to_string())))
    );
    assert_eq!(
        parsed(&Edit::new(Op::Append, s(&["after"])).with_pos("2#VK")),
        Ok((Some("2#VK".to_string()), None))
    );
    assert_eq!(
        parsed(
            &Edit::new(Op::Prepend, s(&["before"]))
                .with_pos("3#ZZ")
                .with_end("7#PP")
        ),
        Ok((Some("3#ZZ".to_string()), None))
    );
    assert_eq!(
        parsed(
            &Edit::new(Op::Append, s(&["after"]))
                .with_pos("  ")
                .with_end("7#PP")
        ),
        Ok((Some("7#PP".to_string()), None))
    );
    assert!(parsed(&Edit::new(Op::Replace, s(&["x"])).with_pos(" ")).is_err());
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

// MARK: - Goldens captured from the unmodified Swift engine (scratch run in /tmp)

/// Hash and formatting values produced by the Swift engine for the same inputs.
#[test]
fn extra_hash_and_format_goldens_from_the_swift_engine() {
    let cases: [(i64, &str, &str); 27] = [
        (1, "", "KM"),
        (3, "", "HW"),
        (300, "", "NX"),
        (1, "\r\n", "KM"),
        (3, "\r\n", "HW"),
        (300, "\r\n", "NX"),
        (1, "🎉", "BM"),
        (3, "🎉", "YM"),
        (300, "🎉", "KZ"),
        (1, "가나다", "HP"),
        (3, "가나다", "HP"),
        (300, "가나다", "HP"),
        (1, "e\u{301}", "VX"),
        (3, "e\u{301}", "VX"),
        (300, "e\u{301}", "VX"),
        (1, "\u{e9} composed", "HP"),
        (3, "\u{e9} composed", "HP"),
        (300, "\u{e9} composed", "HP"),
        (1, "\u{2028}", "KM"),
        (3, "\u{2028}", "HW"),
        (300, "\u{2028}", "NX"),
        (1, "CRLF line\r", "NW"),
        (3, "CRLF line\r", "NW"),
        (300, "CRLF line\r", "NW"),
        (1, "Ｆｕｌｌｗｉｄｔｈ", "WN"),
        (3, "Ｆｕｌｌｗｉｄｔｈ", "WN"),
        (300, "Ｆｕｌｌｗｉｄｔｈ", "WN"),
    ];
    for (number, text, id) in cases {
        assert_eq!(line_hash(number, text), id, "{number} {text:?}");
    }
    assert_eq!(format(&s(&["a", "b", "c"])), "1#RW|a\n2#XH|b\n3#PX|c");
    assert_eq!(format(&[]), "");
    assert_eq!(format(&s(&["x", "", "y"])), "1#YT|x\n2#KM|\n3#QS|y");
    assert_eq!(lines(""), Vec::<String>::new());
    assert_eq!(lines("x\ny\n"), s(&["x", "y", ""]));
    assert_eq!(lines("a\r\nb\r\n"), s(&["a\r", "b\r", ""]));
    assert_eq!(lines("\n\n"), s(&["", "", ""]));
}

/// `normalizeRef` values produced by the Swift engine for the same inputs.
#[test]
fn extra_normalize_ref_goldens_from_the_swift_engine() {
    let cases: [(&str, &str); 43] = [
        ("", ""),
        (" ", ""),
        ("42#VK", "42#VK"),
        (" 42#VK　", "42#VK"),
        (">>> 42#VK", "42#VK"),
        (">>> 42#VK|abc", "42#VK"),
        ("+42#VK", "42#VK"),
        ("-42#VK", "42#VK"),
        (">>>42#VK|abc", "42#VK"),
        (">> 42#VK", "42#VK"),
        ("42 # VK", "42#VK"),
        ("42  #VK", "42#VK"),
        ("12#VK|abc\n", "12#VK"),
        ("12#VK|abc\ndef", "12#VK"),
        ("1#HK|alpha\n2#KM|bravo", "1#HK"),
        ("abc#VK", "abc#VK"),
        ("#VK", "#VK"),
        ("42:VK", "42:VK"),
        ("LINE42#VK", "42#VK"),
        ("LINE#HK", "LINE#HK"),
        ("x 1#HK y", "1#HK"),
        ("1 # 2 # VK", "1 # 2 # VK"),
        ("  a # b  ", "a # b"),
        ("+ 3#MQ", "3#MQ"),
        ("-", "-"),
        ("+", "+"),
        (">>>", ">>>"),
        ("-+42#VK", "42#VK"),
        ("42#vk", "42#vk"),
        ("42#VX", "42#VX"),
        ("0#ZP", "0#ZP"),
        ("256#VK", "256#VK"),
        ("99999999999999999999#VK", "99999999999999999999#VK"),
        ("12#V#VK", "12#V#VK"),
        ("12#VKX", "12#VK"),
        ("\t42#VK\t", "42#VK"),
        ("🎉42#VK", "42#VK"),
        ("42#VK🎉", "42#VK"),
        ("1#V́K", "1#V́K"),
        ("42#VK|a|b", "42#VK"),
        ("+42#VK|plus", "42#VK"),
        ("- 7#XP", "7#XP"),
        (">>> - 7#XP", "7#XP"),
    ];
    for (input, expected) in cases {
        assert_eq!(normalize_ref(input), expected, "input {input:?}");
    }
}

/// `parseRef` values and refusals produced by the Swift engine for the same inputs.
#[test]
fn extra_parse_ref_goldens_from_the_swift_engine() {
    let cases: [(&str, Result<LineRef, Failure>); 43] = [
        ("", Err(Failure::InvalidReference("Invalid line reference format: \"\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        (" ", Err(Failure::InvalidReference("Invalid line reference format: \" \". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("42#VK", Ok(LineRef::new(42, "VK"))),
        (" 42#VK　", Ok(LineRef::new(42, "VK"))),
        (">>> 42#VK", Ok(LineRef::new(42, "VK"))),
        (">>> 42#VK|abc", Ok(LineRef::new(42, "VK"))),
        ("+42#VK", Ok(LineRef::new(42, "VK"))),
        ("-42#VK", Ok(LineRef::new(42, "VK"))),
        (">>>42#VK|abc", Ok(LineRef::new(42, "VK"))),
        (">> 42#VK", Ok(LineRef::new(42, "VK"))),
        ("42 # VK", Ok(LineRef::new(42, "VK"))),
        ("42  #VK", Ok(LineRef::new(42, "VK"))),
        ("12#VK|abc\n", Ok(LineRef::new(12, "VK"))),
        ("12#VK|abc\ndef", Ok(LineRef::new(12, "VK"))),
        ("1#HK|alpha\n2#KM|bravo", Ok(LineRef::new(1, "HK"))),
        ("abc#VK", Err(Failure::InvalidReference("Invalid line reference: \"abc#VK\". \"abc\" is not a line number. Use the actual line number from the tagged lines.".to_string()))),
        ("#VK", Err(Failure::InvalidReference("Invalid line reference format: \"#VK\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("42:VK", Err(Failure::InvalidReference("Invalid line reference format: \"42:VK\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("LINE42#VK", Ok(LineRef::new(42, "VK"))),
        ("LINE#HK", Err(Failure::InvalidReference("Invalid line reference: \"LINE#HK\". \"LINE\" is not a line number. Use the actual line number from the tagged lines.".to_string()))),
        ("x 1#HK y", Ok(LineRef::new(1, "HK"))),
        ("1 # 2 # VK", Err(Failure::InvalidReference("Invalid line reference format: \"1 # 2 # VK\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("  a # b  ", Err(Failure::InvalidReference("Invalid line reference format: \"  a # b  \". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("+ 3#MQ", Ok(LineRef::new(3, "MQ"))),
        ("-", Err(Failure::InvalidReference("Invalid line reference format: \"-\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("+", Err(Failure::InvalidReference("Invalid line reference format: \"+\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        (">>>", Err(Failure::InvalidReference("Invalid line reference format: \">>>\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("-+42#VK", Ok(LineRef::new(42, "VK"))),
        ("42#vk", Err(Failure::InvalidReference("Invalid line reference format: \"42#vk\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("42#VX", Ok(LineRef::new(42, "VX"))),
        ("0#ZP", Ok(LineRef::new(0, "ZP"))),
        ("256#VK", Ok(LineRef::new(256, "VK"))),
        ("99999999999999999999#VK", Ok(LineRef::new(9223372036854775807, "VK"))),
        ("12#V#VK", Err(Failure::InvalidReference("Invalid line reference format: \"12#V#VK\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("12#VKX", Ok(LineRef::new(12, "VK"))),
        ("\t42#VK\t", Ok(LineRef::new(42, "VK"))),
        ("🎉42#VK", Ok(LineRef::new(42, "VK"))),
        ("42#VK🎉", Ok(LineRef::new(42, "VK"))),
        ("1#V́K", Err(Failure::InvalidReference("Invalid line reference format: \"1#V́K\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("42#VK|a|b", Ok(LineRef::new(42, "VK"))),
        ("+42#VK|plus", Ok(LineRef::new(42, "VK"))),
        ("- 7#XP", Ok(LineRef::new(7, "XP"))),
        (">>> - 7#XP", Ok(LineRef::new(7, "XP"))),
    ];
    for (input, expected) in cases {
        assert_eq!(parse_ref(input), expected, "input {input:?}");
    }
}

/// `parseRef(_:hintFrom:)` values produced by the Swift engine against the three-line
/// fixture used above.
#[test]
fn extra_parse_ref_hint_goldens_from_the_swift_engine() {
    let lines = s(&["function hello() {", "  return 42", "}"]);
    let cases: [(&str, Result<LineRef, Failure>); 7] = [
        ("LINE#RM", Err(Failure::InvalidReference("Invalid line reference: \"LINE#RM\". \"LINE\" is not a line number. Use the actual line number from the tagged lines. Did you mean \"1#RM\"?".to_string()))),
        ("LINE#ZZ", Err(Failure::InvalidReference("Invalid line reference: \"LINE#ZZ\". \"LINE\" is not a line number. Use the actual line number from the tagged lines.".to_string()))),
        ("9#ZZ", Ok(LineRef::new(9, "ZZ"))),
        ("42:VK", Err(Failure::InvalidReference("Invalid line reference format: \"42:VK\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
        ("abc#VK", Err(Failure::InvalidReference("Invalid line reference: \"abc#VK\". \"abc\" is not a line number. Use the actual line number from the tagged lines.".to_string()))),
        ("3#RZ", Ok(LineRef::new(3, "RZ"))),
        ("zzz", Err(Failure::InvalidReference("Invalid line reference format: \"zzz\". Expected format: \"{line_number}#{hash_id}\"".to_string()))),
    ];
    for (input, expected) in cases {
        assert_eq!(
            parse_ref_with_hint(input, &lines),
            expected,
            "input {input:?}"
        );
    }
}

/// `stripLinePrefixes` values produced by the Swift engine for the same inputs.
#[test]
fn extra_strip_line_prefixes_goldens_from_the_swift_engine() {
    let cases: [(Vec<String>, Vec<String>); 15] = [
        (vec!["12#VK|abc".to_string()], vec!["abc".to_string()]),
        (
            vec!["1#VK|a".to_string(), "b".to_string(), "c".to_string()],
            vec!["1#VK|a".to_string(), "b".to_string(), "c".to_string()],
        ),
        (
            vec!["1#VK|a".to_string(), "2#KP|b".to_string()],
            vec!["a".to_string(), "b".to_string()],
        ),
        (vec!["- item".to_string()], vec!["- item".to_string()]),
        (
            vec!["++conflict".to_string(), "++another".to_string()],
            vec!["++conflict".to_string(), "++another".to_string()],
        ),
        (
            vec!["+15% growth".to_string()],
            vec!["+15% growth".to_string()],
        ),
        (
            vec!["".to_string(), "1#VK|x".to_string()],
            vec!["".to_string(), "x".to_string()],
        ),
        (vec![">>>1#VK|abc".to_string()], vec!["abc".to_string()]),
        (
            vec![">>2#KP|def".to_string(), "plain".to_string()],
            vec!["def".to_string(), "plain".to_string()],
        ),
        (vec!["12 # VK|abc".to_string()], vec!["abc".to_string()]),
        (
            vec!["1#VK|x".to_string(), "1#VK|x".to_string()],
            vec!["x".to_string(), "x".to_string()],
        ),
        (vec!["line".to_string()], vec!["line".to_string()]),
        (vec![], vec![]),
        (
            vec![
                "1#VK|a".to_string(),
                "".to_string(),
                "2#KP|b".to_string(),
                "".to_string(),
                "3#NQ|c".to_string(),
            ],
            vec![
                "a".to_string(),
                "".to_string(),
                "b".to_string(),
                "".to_string(),
                "c".to_string(),
            ],
        ),
        (
            vec!["+1#VK|plus-one".to_string(), "+2#KP|plus-two".to_string()],
            vec!["+1#VK|plus-one".to_string(), "+2#KP|plus-two".to_string()],
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(strip_line_prefixes(&input), expected, "input {input:?}");
    }
}

/// `mismatchMessage` values produced by the Swift engine for the same inputs.
#[test]
fn extra_mismatch_message_goldens_from_the_swift_engine() {
    let narrow: Vec<String> = (1..=5).map(|n| format!("l{n}")).collect();
    let four: Vec<String> = (1..=4).map(|n| format!("l{n}")).collect();
    let eight: Vec<String> = (1..=8).map(|n| format!("l{n}")).collect();
    let korean = s(&["## 요약", "윤성님이 요약을 보내요.", "- 다음 회의는 금요일"]);
    assert_eq!(
        mismatch_message(&[2, 7], &eight),
        "2 lines have changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).\n\n    1#YM|l1\n>>> 2#RX|l2\n    3#KW|l3\n    4#YK|l4\n    5#XN|l5\n    6#BB|l6\n>>> 7#XP|l7\n    8#PP|l8"
    );
    assert_eq!(
        mismatch_message(&[1], &s(&["a", "b", "c"])),
        "1 line has changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).\n\n>>> 1#RW|a\n    2#XH|b\n    3#PX|c"
    );
    assert_eq!(
        mismatch_message(&[2, 5], &narrow),
        "2 lines have changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).\n\n    1#YM|l1\n>>> 2#RX|l2\n    3#KW|l3\n    4#YK|l4\n>>> 5#XN|l5"
    );
    assert_eq!(
        mismatch_message(&[4], &four),
        "1 line has changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).\n\n    2#RX|l2\n    3#KW|l3\n>>> 4#YK|l4"
    );
    assert_eq!(
        mismatch_message(&[], &s(&["a"])),
        "0 line has changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).\n"
    );
    assert_eq!(
        mismatch_message(&[1, 3], &korean),
        "2 lines have changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).\n\n>>> 1#KZ|## 요약\n    2#JR|윤성님이 요약을 보내요.\n>>> 3#RX|- 다음 회의는 금요일"
    );
}

/// A stale tag anywhere refuses the whole edit; the original text is untouched byte
/// for byte.
#[test]
fn a_stale_tag_refuses_the_whole_edit_and_keeps_the_original() {
    let lines = s(&["a", "b", "c"]);
    let snapshot = lines.clone();
    let edits = vec![
        Edit::new(Op::Replace, s(&["A"])).with_pos(anchor(&lines, 1)),
        Edit::new(Op::Replace, s(&["x"])).with_pos(format!("2#{}", line_hash(2, "B"))),
        Edit::new(Op::Replace, s(&["x"])).with_pos(format!("3#{}", line_hash(3, "C"))),
    ];
    let result = apply(&edits, &lines);
    match &result {
        Err(Failure::Mismatch { lines: changed, .. }) => assert_eq!(changed, &[2, 3]),
        other => panic!("expected a mismatch, got {other:?}"),
    }
    assert_eq!(
        lines.iter().map(String::as_bytes).collect::<Vec<_>>(),
        snapshot.iter().map(String::as_bytes).collect::<Vec<_>>()
    );
}

/// CRLF stays in the line content, and the engine's split keeps a trailing empty line.
#[test]
fn crlf_lines_keep_the_carriage_returns() {
    let doc = lines("a\r\nb\r\n");
    assert_eq!(doc, s(&["a\r", "b\r", ""]));
    assert_eq!(line_hash(2, "b\r"), line_hash(2, "b"));
    assert_eq!(replace_one(&doc, 2, s(&["x"])), Ok(s(&["a\r", "x", ""])));
    let tagged = format(&doc);
    assert_eq!(tagged.split('\n').count(), 3);
    assert!(tagged.contains("1#RW|a\r"));
}

/// A document with a trailing newline ends in an empty line, and an append lands after it.
#[test]
fn trailing_newline_document() {
    let doc = lines("x\ny\n");
    assert_eq!(doc, s(&["x", "y", ""]));
    assert_eq!(replace_one(&doc, 2, s(&["Y"])), Ok(s(&["x", "Y", ""])));
    assert_eq!(
        apply_one(&doc, vec![Edit::new(Op::Append, s(&["z"]))]),
        Ok(s(&["x", "y", "", "z"]))
    );
}

/// Korean text and emoji-only lines tag and edit like any other content; an
/// emoji-only line mixes in the line number because it has no letter or digit.
#[test]
fn korean_and_emoji_lines() {
    assert_ne!(line_hash(1, "🎉"), line_hash(2, "🎉"));
    assert_eq!(line_hash(1, "가"), line_hash(2, "가"));
    let lines = s(&["## 요약", "🎉 파티", "- 목록"]);
    assert_eq!(anchor(&lines, 1), format!("1#{}", line_hash(1, "## 요약")));
    assert_eq!(
        apply_one(
            &lines,
            vec![
                Edit::new(Op::Replace, s(&["## 요약 정리"])).with_pos(anchor(&lines, 1)),
                Edit::new(Op::Append, s(&["🎉 마무리"])).with_pos(anchor(&lines, 3)),
            ]
        ),
        Ok(s(&["## 요약 정리", "🎉 파티", "- 목록", "🎉 마무리"]))
    );
    assert_eq!(format(&s(&["이모지 🎉 포함"])), "1#YB|이모지 🎉 포함");
}
