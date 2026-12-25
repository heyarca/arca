//! Cloud transcription client for the ARCA transcribe route.
//!
//! Product policy enforced here, not by the server (porting plan §2.5): no
//! audio leaves the device until the profile holds an explicit
//! [`CloudConsent`], and every upload is a `POST` to the exact
//! `<origin>/api/arca/transcribe` URL allowed by the transport policy.

mod client;
mod consent;
mod dtln;
mod echo;
mod error;
mod job;
mod loudspeaker;
mod multipart;
mod queue;
mod run;
mod store;
mod time;
mod wav;

pub use client::{
    Engine, RequestAuthorizer, TRANSCRIBE_PATH, TranscribeClient, TranscribeOptions,
    TranscriptResult, TranscriptSegment, UPLOAD_TIMEOUT,
};
pub use consent::{CONSENT_SCOPE, CloudConsent, TranscriptionPolicy};
pub use error::TranscribeError;
pub use job::{DecoderAudio, RecordingPcm};
pub use queue::PendingQueue;
pub use run::transcribe_recording;
pub use wav::encode_wav;

use crate::pcm::SAMPLE_RATE;

/// Server upload ceiling per clip: `const MAX_BYTES = MAX_AUDIO_UPLOAD`
/// (4 MiB) in app/api/arca/transcribe/route.ts:21, defined in
/// lib/arca/canonical-audio.ts:10 and enforced per clip at route.ts:61-65.
pub const MAX_AUDIO_UPLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Upload chunks are silence-agnostic fixed 120 second cuts. 120 s of 16 kHz
/// mono PCM16 encodes to a 3,840,044-byte WAV, under
/// [`MAX_AUDIO_UPLOAD_BYTES`] with room for the multipart envelope (the route
/// accepts a body of MAX_BYTES plus 256 KiB, route.ts:121). The Swift client
/// cuts at 300 s pauses into 32 kbps AAC; without an AAC encoder the WAV
/// size, not the pause rule, sets the budget.
pub const CHUNK_SECONDS: usize = 120;

pub(crate) const SAMPLES_PER_CHUNK: u64 = SAMPLE_RATE as u64 * CHUNK_SECONDS as u64;

/// A 413 response triggers a split only while both halves would stay at or
/// above one second of audio; smaller chunks fail with
/// [`TranscribeError::TooLarge`].
pub(crate) const MIN_SPLIT_SAMPLES: u64 = 2 * SAMPLE_RATE as u64;
