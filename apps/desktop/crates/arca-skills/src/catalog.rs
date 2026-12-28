//! The skill catalog: a port of `SkillsView.catalog`. Everything ARCA can
//! do, as a skill list — what each skill does, the growth event that levels
//! it up, and the requirement that keeps it asleep until its key or
//! connector is in place. The Swift bilingual copy is carried over verbatim,
//! Korean first.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::progress::SkillEvent;

/// What a skill needs in place before it can run. The host resolves each
/// requirement against real state — settings keys, connector accounts, macOS
/// permissions — and reports the result through
/// [`crate::readiness::SkillEnvironment`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Requirement {
    None,
    Anthropic,
    OpenAi,
    Connector { slug: String },
    ScreenRecording,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub id: String,
    pub name_ko: String,
    pub name_en: String,
    pub blurb_ko: String,
    pub blurb_en: String,
    /// The SF Symbol the Swift card renders; the desktop UI keeps the name.
    pub symbol: String,
    /// Accent tint, 0xRRGGBB, from the Swift card.
    pub tint: u32,
    /// The growth event the skill levels up, when it has one.
    pub event: Option<SkillEvent>,
    pub requirement: Requirement,
    pub try_prompt_ko: Option<String>,
    pub try_prompt_en: Option<String>,
}

pub static SKILLS: LazyLock<Vec<Skill>> = LazyLock::new(|| {
    vec![
        Skill {
            id: "brain".into(),
            name_ko: "브레인".into(),
            name_en: "Brain".into(),
            blurb_ko: "회의와 대화에서 알게 된 것을 하나로 이어요. 숨은 연결도 찾아요.".into(),
            blurb_en: "Links what it learns from meetings and chats. Finds hidden connections too."
                .into(),
            symbol: "brain.head.profile".into(),
            tint: 0x9b7bff,
            event: Some(SkillEvent::InsightWoven),
            requirement: Requirement::Anthropic,
            try_prompt_ko: Some("내 기억에서 최근 프로젝트 관련 내용을 찾아서 정리해줘".into()),
            try_prompt_en: Some(
                "Search my memory for recent project notes and organize them".into(),
            ),
        },
        Skill {
            id: "ears".into(),
            name_ko: "회의 요약".into(),
            name_en: "Meeting notes".into(),
            blurb_ko: "녹음을 받아쓰고 요약, 결정, 할 일로 정리해요.".into(),
            blurb_en: "Transcribes recordings into a summary, decisions and to-dos.".into(),
            symbol: "waveform".into(),
            tint: 0xff6000,
            event: Some(SkillEvent::MeetingSummarized),
            requirement: Requirement::Anthropic,
            try_prompt_ko: None,
            try_prompt_en: None,
        },
        Skill {
            id: "diarize".into(),
            name_ko: "화자 분리".into(),
            name_en: "Speaker separation".into(),
            blurb_ko: "여러 명이 말해도 누가 말했는지 구분해요.".into(),
            blurb_en: "Tells who said what, even with many people.".into(),
            symbol: "person.2.wave.2".into(),
            tint: 0xff6fa8,
            event: None,
            requirement: Requirement::OpenAi,
            try_prompt_ko: None,
            try_prompt_en: None,
        },
        Skill {
            id: "eyes".into(),
            name_ko: "하루 리포트".into(),
            name_en: "Day report".into(),
            blurb_ko: "5분마다 화면을 보고, 저녁에 하루를 정리해서 알려줘요.".into(),
            blurb_en: "Checks your screen every 5 minutes and sums up your day each evening."
                .into(),
            symbol: "eye.fill".into(),
            tint: 0x4c8dff,
            event: Some(SkillEvent::DayReport),
            requirement: Requirement::ScreenRecording,
            try_prompt_ko: None,
            try_prompt_en: None,
        },
        Skill {
            id: "todo".into(),
            name_ko: "할 일 맡기기".into(),
            name_en: "Hand off to-dos".into(),
            blurb_ko: "대화에서 할 일을 만들어요. 반복되는 일은 대신 처리해요.".into(),
            blurb_en: "Makes to-dos from chat. Handles the routine ones for you.".into(),
            symbol: "checklist".into(),
            tint: 0x3dc26f,
            event: Some(SkillEvent::TodoDone),
            requirement: Requirement::None,
            try_prompt_ko: Some("내일 오전까지 IR 덱 초안 다시 보기 할 일 만들어줘".into()),
            try_prompt_en: Some(
                "Create a to-do to review the IR deck draft by tomorrow morning".into(),
            ),
        },
        Skill {
            id: "web".into(),
            name_ko: "웹 검색".into(),
            name_en: "Web search".into(),
            blurb_ko: "최신 정보는 웹에서 찾고 출처를 함께 보여줘요.".into(),
            blurb_en: "Looks up current info on the web and shows sources.".into(),
            symbol: "magnifyingglass".into(),
            tint: 0xffc531,
            event: None,
            requirement: Requirement::Anthropic,
            try_prompt_ko: Some("오늘 환율(USD/KRW) 확인해서 알려줘".into()),
            try_prompt_en: Some("Check today's USD/KRW rate".into()),
        },
        Skill {
            id: "notes".into(),
            name_ko: "문서 작성".into(),
            name_en: "Write documents".into(),
            blurb_ko: "리포트와 초안을 노트로 만들어 저장해요.".into(),
            blurb_en: "Saves reports and drafts as notes.".into(),
            symbol: "doc.badge.plus".into(),
            tint: 0x2ed3de,
            event: Some(SkillEvent::NoteSaved),
            requirement: Requirement::Anthropic,
            try_prompt_ko: Some(
                "최근 회의 3개를 바탕으로 주간 리포트를 써서 노트로 저장해줘".into(),
            ),
            try_prompt_en: Some(
                "Write a weekly report from my last three meetings and save it as a note".into(),
            ),
        },
        Skill {
            id: "browser".into(),
            name_ko: "브라우저 작업".into(),
            name_en: "Browser tasks".into(),
            blurb_ko: "브라우저에서 여러 단계 작업을 대신 해요.".into(),
            blurb_en: "Does multi-step tasks in your browser for you.".into(),
            symbol: "globe".into(),
            tint: 0x477ee9,
            event: Some(SkillEvent::BrowserTask),
            requirement: Requirement::None,
            try_prompt_ko: None,
            try_prompt_en: None,
        },
        Skill {
            id: "gmail".into(),
            name_ko: "메일 보내기".into(),
            name_en: "Send email".into(),
            blurb_ko: "회의록을 메일로 보내요. 답장 초안도 써요.".into(),
            blurb_en: "Emails meeting notes. Drafts replies too.".into(),
            symbol: "envelope".into(),
            tint: 0xea4335,
            event: None,
            requirement: Requirement::Connector {
                slug: "GMAIL".into(),
            },
            try_prompt_ko: None,
            try_prompt_en: None,
        },
        Skill {
            id: "calendar".into(),
            name_ko: "일정 등록".into(),
            name_en: "Calendar".into(),
            blurb_ko: "대화에서 바로 일정을 만들어요. 다시 묻지 않아요.".into(),
            blurb_en: "Adds events straight from chat. No extra questions.".into(),
            symbol: "calendar".into(),
            tint: 0x34a853,
            event: None,
            requirement: Requirement::Connector {
                slug: "GOOGLECALENDAR".into(),
            },
            try_prompt_ko: Some("내일 오후 3시 팀 싱크 1시간 잡아줘".into()),
            try_prompt_en: Some("Book a one-hour team sync tomorrow at 3 PM".into()),
        },
    ]
});

pub fn skill(skill_id: &str) -> Option<&'static Skill> {
    SKILLS.iter().find(|skill| skill.id == skill_id)
}
