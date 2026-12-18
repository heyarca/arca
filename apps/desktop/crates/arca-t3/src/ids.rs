use serde::Serialize;

macro_rules! entity_id {
    ($(#[$meta:meta])* $name:ident, $doc:literal) => {
        $(#[$meta])*
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, serde::Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

entity_id!(
    CommandId,
    "Client-generated command identifier (T3 `CommandId`, a trimmed non-empty string)."
);
entity_id!(
    ThreadId,
    "T3 thread identifier (`ThreadId`, a trimmed non-empty string)."
);
entity_id!(
    ProjectId,
    "T3 project identifier (`ProjectId`, a trimmed non-empty string)."
);
entity_id!(
    MessageId,
    "T3 message identifier (`MessageId`, a trimmed non-empty string)."
);
entity_id!(
    RunId,
    "T3 run identifier (`RunId`, a trimmed non-empty string)."
);
entity_id!(
    RuntimeRequestId,
    "T3 runtime request identifier (`RuntimeRequestId`, a trimmed non-empty string)."
);
entity_id!(
    EventId,
    "T3 domain event identifier (`EventId`, a trimmed non-empty string)."
);
entity_id!(
    ProviderInstanceId,
    "T3 provider instance identifier (`ProviderInstanceId`, a slug string)."
);
