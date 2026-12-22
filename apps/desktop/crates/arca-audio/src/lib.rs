//! Device-local audio capture and processing.

mod caf;
mod joining;
mod lifecycle;
mod opening;
mod parts;
mod pcm;
pub mod playback;
mod recording;
mod session_fs;
mod source;
pub mod transcribe;

#[cfg(target_os = "macos")]
pub mod macos;

pub use lifecycle::{Phase, Snapshot};
pub use opening::Opening;
pub use parts::{
    Channel, LabeledUtterance, OwnerSessions, PartFile, RecordingArtifacts, RecordingWindow,
    SessionCandidate, Speaker, label_utterance,
};
pub use pcm::SAMPLE_RATE;
pub use recording::Recording;
pub use session_fs::SessionDir;
pub use source::{
    AudioSource, CaptureGate, Clock, MicrophoneSource, MonotonicClock, PcmPacket, SourceEvent,
    SystemAudioSource, fake,
};
