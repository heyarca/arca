use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

/// A client-to-server Effect RPC frame
/// (Effect 4.1.5 `RpcMessage.FromClientEncoded`, JSON serialization).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum ClientFrame {
    #[serde(rename = "Request")]
    Request {
        id: String,
        tag: String,
        payload: Value,
        headers: [Value; 0],
    },
    #[serde(rename = "Ack")]
    Ack { request_id: String },
    #[serde(rename = "Interrupt")]
    Interrupt { request_id: String },
}

/// One cause element of an Exit failure (`RpcMessage.ExitEncoded`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum ExitCauseElement {
    #[serde(rename = "Fail")]
    Fail { error: RpcErrorEnvelope },
    #[serde(rename = "Die")]
    Die { defect: Value },
    #[serde(rename = "Interrupt")]
    Interrupt { fiber_id: Option<i64> },
}

/// A typed error envelope from an Exit failure. Effect encodes
/// `Schema.TaggedError` classes with their `_tag` and fields; unknown shapes
/// stay observable through `raw`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RpcErrorEnvelope {
    pub tag: Option<String>,
    pub message: Option<String>,
    pub raw: Value,
}

impl<'de> Deserialize<'de> for RpcErrorEnvelope {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = Value::deserialize(deserializer)?;
        let tag = raw.get("_tag").and_then(Value::as_str).map(str::to_string);
        let message = raw
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string);
        Ok(Self { tag, message, raw })
    }
}

/// The failure side of `RpcMessage.ExitEncoded`: a non-empty cause array.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct RpcExitFailure {
    #[serde(default)]
    pub errors: Vec<RpcErrorEnvelope>,
}

impl RpcExitFailure {
    fn from_cause(cause: Vec<ExitCauseElement>) -> Self {
        let mut errors = Vec::new();
        for element in cause {
            match element {
                ExitCauseElement::Fail { error } => errors.push(error),
                ExitCauseElement::Die { defect } => errors.push(RpcErrorEnvelope {
                    tag: Some("Die".to_string()),
                    message: defect.as_str().map(str::to_string),
                    raw: defect,
                }),
                ExitCauseElement::Interrupt { fiber_id } => errors.push(RpcErrorEnvelope {
                    tag: Some("Interrupt".to_string()),
                    message: fiber_id.map(|id| id.to_string()),
                    raw: Value::Null,
                }),
            }
        }
        Self { errors }
    }
}

/// The terminal Exit of a request (`RpcMessage.ExitEncoded`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "_tag")]
pub enum RpcExit {
    #[serde(rename = "Success")]
    Success {
        #[serde(default)]
        value: Option<Value>,
    },
    #[serde(rename = "Failure")]
    Failure {
        #[serde(default)]
        cause: Vec<ExitCauseElement>,
    },
}

impl RpcExit {
    pub fn into_outcome(self) -> Result<Option<Value>, RpcExitFailure> {
        match self {
            Self::Success { value } => Ok(value),
            Self::Failure { cause } => Err(RpcExitFailure::from_cause(cause)),
        }
    }

    /// The failure cause when this Exit failed.
    pub fn failure(self) -> Option<RpcExitFailure> {
        match self {
            Self::Success { .. } => None,
            Self::Failure { cause } => Some(RpcExitFailure::from_cause(cause)),
        }
    }
}

/// A server-to-client Effect RPC frame (`RpcMessage.FromServerEncoded`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum ServerFrame {
    #[serde(rename = "Chunk")]
    Chunk {
        request_id: String,
        values: Vec<Value>,
    },
    #[serde(rename = "Exit")]
    Exit { request_id: String, exit: RpcExit },
    #[serde(rename = "Pong")]
    Pong,
    #[serde(rename = "Ping")]
    Ping,
    #[serde(rename = "Defect")]
    Defect { defect: Value },
}

pub fn decode_server_frame_value(value: Value) -> Result<ServerFrame, (String, String)> {
    let tag = value
        .get("_tag")
        .and_then(Value::as_str)
        .unwrap_or("frame")
        .to_string();
    serde_json::from_value(value).map_err(|error| (tag, format!("undecodable frame: {error}")))
}
