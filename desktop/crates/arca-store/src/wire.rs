use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{Meeting, MeetingActionItem, MeetingSummary, RelayError, TranscriptSegment};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionWire {
    #[serde(flatten)]
    summary: MeetingSummary,
    segments: Vec<SegmentWire>,
    rough_markdown: Option<String>,
    enhanced_markdown: Option<String>,
    summary_markdown: Option<String>,
    #[serde(rename = "decisionsJSON", default, deserialize_with = "data_json")]
    decisions: Option<Vec<String>>,
    #[serde(rename = "actionItemsJSON", default, deserialize_with = "data_json")]
    action_items: Option<Vec<MeetingActionItem>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SegmentWire {
    text: String,
    start: f64,
    end: f64,
    channel_raw: String,
    speaker_key: Option<String>,
    speaker_name: Option<String>,
    is_final: Option<bool>,
}

impl From<SegmentWire> for TranscriptSegment {
    fn from(value: SegmentWire) -> Self {
        Self {
            text: value.text,
            start: value.start,
            end: value.end,
            channel_raw: value.channel_raw,
            speaker_key: value.speaker_key,
            speaker_name: value.speaker_name,
            // Swift's pre-live payloads only carried final segments.
            is_final: value.is_final.unwrap_or(true),
        }
    }
}

pub(crate) fn decode_session(body: &[u8], uid: &str) -> Result<Meeting, RelayError> {
    let wire: SessionWire = serde_json::from_slice(body).map_err(|_| RelayError::InvalidMeeting)?;
    if wire.summary.uid != uid
        || parse_date(&wire.summary.created_at).is_err()
        || parse_date(&wire.summary.updated_at).is_err()
    {
        return Err(RelayError::InvalidMeeting);
    }
    Ok(Meeting {
        summary: wire.summary,
        segments: wire.segments.into_iter().map(Into::into).collect(),
        rough_markdown: wire.rough_markdown,
        enhanced_markdown: wire.enhanced_markdown,
        summary_markdown: wire.summary_markdown,
        decisions: wire.decisions,
        action_items: wire.action_items,
    })
}

pub(crate) fn parse_date(text: &str) -> Result<OffsetDateTime, time::error::Parse> {
    OffsetDateTime::parse(text, &Rfc3339)
}

fn data_json<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let Some(encoded) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let data = STANDARD.decode(encoded).map_err(serde::de::Error::custom)?;
    serde_json::from_slice(&data)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

pub(crate) fn valid_uid(uid: &str) -> bool {
    !uid.is_empty()
        && uid.len() <= 128
        && uid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_full_swift_encoder_shape() {
        let body = include_bytes!("../tests/fixtures/session.json");
        let uid = "C002BA38-6D90-4E4C-B12E-DBF47B9EC26F";
        let meeting = decode_session(body, uid).unwrap();
        assert_eq!(
            meeting.summary,
            MeetingSummary {
                uid: uid.into(),
                title: "Synthetic relay meeting".into(),
                created_at: "2025-01-05T10:15:30Z".into(),
                updated_at: "2025-01-06T11:16:31Z".into(),
                state_raw: "ready".into(),
                source_raw: "macMeeting".into(),
                duration: 120.25,
                meeting_app: Some("Demo Meeting".into()),
            }
        );
        assert_eq!(
            meeting.segments,
            [
                TranscriptSegment {
                    text: "First synthetic line.".into(),
                    start: 1.25,
                    end: 3.5,
                    channel_raw: "systemAudio".into(),
                    speaker_key: Some("system:0".into()),
                    speaker_name: Some("Test Speaker".into()),
                    is_final: false,
                },
                TranscriptSegment {
                    text: "Second synthetic line.".into(),
                    start: 3.75,
                    end: 6.125,
                    channel_raw: "microphone".into(),
                    speaker_key: None,
                    speaker_name: None,
                    is_final: true,
                },
            ]
        );
        assert_eq!(
            meeting.rough_markdown.as_deref(),
            Some("## Draft\n\n- Check the fixture.")
        );
        assert_eq!(
            meeting.enhanced_markdown.as_deref(),
            Some("## Notes\n\nThe fixture is ready.")
        );
        assert_eq!(
            meeting.summary_markdown.as_deref(),
            Some("## Summary\n\nThis recording is synthetic.")
        );
        assert_eq!(
            meeting.decisions.unwrap(),
            ["Keep the fixture private.", "Label synthetic content."]
        );
        assert_eq!(
            meeting.action_items.unwrap(),
            [MeetingActionItem {
                id: Some("B7B56E14-BED3-46F3-AC13-CCDE26F797DC".into()),
                text: "Review the fixture.".into(),
                assignee_name: Some("Test Speaker".into()),
                due: Some(42.5),
                due_text: Some("This Friday".into()),
                todo_task_uid: Some("fixture-task".into()),
                calendar_event_id: Some("fixture-event".into()),
            }]
        );
        assert_eq!(
            decode_session(body, "mismatched-uid"),
            Err(RelayError::InvalidMeeting)
        );
    }

    #[test]
    fn decodes_the_swift_wire_without_optional_fields() {
        let body = include_bytes!("../tests/fixtures/session_without_optional_fields.json");
        let meeting = decode_session(body, "watch-fixture_1").unwrap();
        assert_eq!(meeting.summary.meeting_app, None);
        assert_eq!(meeting.rough_markdown, None);
        assert_eq!(meeting.enhanced_markdown, None);
        assert_eq!(meeting.summary_markdown, None);
        assert_eq!(meeting.decisions, None);
        assert_eq!(meeting.action_items, None);
        assert_eq!(meeting.segments[0].speaker_key, None);
        assert_eq!(meeting.segments[0].speaker_name, None);
        assert!(meeting.segments[0].is_final);
    }
}
