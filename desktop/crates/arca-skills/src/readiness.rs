//! Skill readiness, a port of `SkillsView.isAwake`: a skill is awake when
//! its requirement is satisfied by the environment the host reports. The
//! environment is never cached here — the host reads its keychain, connector
//! accounts, and macOS permissions fresh for each call.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::catalog::{Requirement, Skill};

/// The API keys, connector accounts, and permissions the host has observed.
/// A connector is present under its slug ("GMAIL", "GOOGLECALENDAR").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct SkillEnvironment {
    pub anthropic_key: bool,
    pub openai_key: bool,
    pub connectors: HashMap<String, bool>,
    pub screen_recording: bool,
    pub day_tracker: bool,
}

impl SkillEnvironment {
    pub fn connector(&self, slug: &str) -> bool {
        self.connectors.get(slug).copied().unwrap_or(false)
    }
}

/// One skill's readiness, with the status line the Swift card shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct SkillAwake {
    pub skill_id: String,
    pub awake: bool,
    pub status_ko: String,
    pub status_en: String,
}

/// Whether `skill` can run in this environment. The screen-recording
/// requirement needs both the macOS permission and the day tracker enabled,
/// like the Swift macOS branch.
pub fn is_awake(skill: &Skill, environment: &SkillEnvironment) -> bool {
    match &skill.requirement {
        Requirement::None => true,
        Requirement::Anthropic => environment.anthropic_key,
        Requirement::OpenAi => environment.openai_key,
        Requirement::Connector { slug } => environment.connector(slug),
        Requirement::ScreenRecording => environment.screen_recording && environment.day_tracker,
    }
}

const READY_KO: &str = "쓸 수 있어요";
const READY_EN: &str = "Ready";

/// Readiness for every skill in catalog order, each with the status line the
/// Swift card shows while it sleeps.
pub fn readiness(skills: &[Skill], environment: &SkillEnvironment) -> Vec<SkillAwake> {
    skills
        .iter()
        .map(|skill| {
            let awake = is_awake(skill, environment);
            let (status_ko, status_en) = match (&skill.requirement, awake) {
                (_, true) => (READY_KO.to_owned(), READY_EN.to_owned()),
                (Requirement::Anthropic, false) => (
                    "설정에서 Anthropic 키를 넣어주세요".to_owned(),
                    "Add an Anthropic key in Settings".to_owned(),
                ),
                (Requirement::OpenAi, false) => (
                    "설정에서 OpenAI 키를 넣어주세요".to_owned(),
                    "Add an OpenAI key in Settings".to_owned(),
                ),
                (Requirement::Connector { slug }, false) => {
                    let name = capitalized(slug);
                    (
                        format!("연결된 앱에서 {name} 연결하기"),
                        format!("Connect {name} in Connected apps"),
                    )
                }
                (Requirement::ScreenRecording, false) => (
                    "화면 기록과 하루 기록을 켜주세요".to_owned(),
                    "Turn on Screen Recording and Day log".to_owned(),
                ),
                // A skill without a requirement is always awake; the awake
                // arm already handled it.
                (Requirement::None, false) => (READY_KO.to_owned(), READY_EN.to_owned()),
            };
            SkillAwake {
                skill_id: skill.id.clone(),
                awake,
                status_ko,
                status_en,
            }
        })
        .collect()
}

/// Swift's `slug.capitalized`: first letter upper, rest lower.
fn capitalized(slug: &str) -> String {
    let mut chars = slug.chars();
    match chars.next() {
        Some(first) => {
            let mut out: String = first.to_uppercase().collect();
            out.push_str(&chars.as_str().to_lowercase());
            out
        }
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capitalized_matches_swift() {
        assert_eq!(capitalized("GMAIL"), "Gmail");
        assert_eq!(capitalized("GOOGLECALENDAR"), "Googlecalendar");
        assert_eq!(capitalized(""), "");
    }
}
