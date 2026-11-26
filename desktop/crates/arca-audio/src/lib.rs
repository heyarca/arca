//! Device-local audio capture and processing.

mod caf;
mod lifecycle;
mod parts;
mod pcm;
mod recording;
mod source;

#[cfg(target_os = "macos")]
pub mod macos;

pub use lifecycle::{Phase, Snapshot};
pub use parts::{
    Channel, LabeledUtterance, PartFile, RecordingArtifacts, Speaker, label_utterance,
};
pub use pcm::SAMPLE_RATE;
pub use recording::Recording;
pub use source::{
    AudioSource, Clock, MicrophoneSource, MonotonicClock, PcmPacket, SourceEvent,
    SystemAudioSource, fake,
};
