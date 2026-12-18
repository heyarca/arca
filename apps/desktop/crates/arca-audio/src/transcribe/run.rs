use std::path::Path;

use super::{
    client::{RequestAuthorizer, TranscribeClient, TranscribeOptions},
    consent::TranscriptionPolicy,
    error::TranscribeError,
    job::RecordingPcm,
    queue::PendingQueue,
    wav::encode_wav,
};

/// Drives one channel of a finished recording through the queue:
///
/// - Fails with [`TranscribeError::ConsentRequired`] before any network
///   use when the profile has not consented.
/// - Uploads chunks in order, persisting each completion before the next
///   upload so a crash or a stop never re-sends a finished chunk.
/// - On a 413 splits the chunk and continues while halves stay splittable.
/// - On a transport timeout returns `TimedOut` with the chunk still pending:
///   resuming the run retries only what is left.
/// - Stops on every other error (401, 429, 5xx, transport), keeping the
///   remaining chunks pending in the queue file; the caller honors
///   `RateLimited { retry_after }` by waiting before resuming.
pub async fn transcribe_recording(
    client: &TranscribeClient,
    authorizer: &dyn RequestAuthorizer,
    policy: &TranscriptionPolicy,
    options: &TranscribeOptions,
    recording: &RecordingPcm,
    queue_path: &Path,
) -> Result<(), TranscribeError> {
    policy.require_consent()?;
    let mut queue = PendingQueue::resume(recording.total_samples(), queue_path)?;
    while let Some((sequence, start, samples)) = queue.next_pending() {
        let clip = recording.read(start, samples)?;
        let wav = encode_wav(&clip)?;
        let filename = format!("clip-{sequence}.wav");
        let seconds = samples as f64 / f64::from(crate::pcm::SAMPLE_RATE);
        let result = client
            .transcribe(authorizer, options, &filename, &wav, seconds)
            .await;
        match result {
            Ok(_) => queue.mark_done(sequence, queue_path)?,
            Err(TranscribeError::TooLarge) => {
                if !queue.split(sequence, queue_path)? {
                    return Err(TranscribeError::TooLarge);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
