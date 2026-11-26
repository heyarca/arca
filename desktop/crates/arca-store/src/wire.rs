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
