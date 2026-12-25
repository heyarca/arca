use std::io::Write as _;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

use arca_audio::SAMPLE_RATE;
use arca_audio::transcribe::{
    CHUNK_SECONDS, CloudConsent, Engine, MAX_AUDIO_UPLOAD_BYTES, PendingQueue, RecordingPcm,
    TRANSCRIBE_PATH, TranscribeClient, TranscribeError, TranscribeOptions, TranscriptionPolicy,
    encode_wav, transcribe_recording,
};
use arca_core::arca::DeviceCredential;
use arca_core::transport::{
    HeaderMap, HttpError, HttpRequest, HttpResponse, InProcessTransport, StatusCode,
};
use serde_json::json;
use tempfile::tempdir;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};

const DEVICE_TOKEN: &str = "d1.mockdevice.signature";

fn credential() -> DeviceCredential {
    DeviceCredential::parse(DEVICE_TOKEN.to_owned()).unwrap()
}

/// Writes a finished 16 kHz mono PCM16 CAF part, byte layout as the crate's
/// recorder emits it.
fn write_part(path: &Path, samples: &[i16]) {
    let mut bytes = Vec::with_capacity(68 + samples.len() * 2);
    bytes.extend_from_slice(b"caff\x00\x01\x00\x00");
    bytes.extend_from_slice(b"desc");
    bytes.extend_from_slice(&32u64.to_be_bytes());
    bytes.extend_from_slice(&16000f64.to_be_bytes());
    bytes.extend_from_slice(b"lpcm");
    for field in [2u32, 2, 1, 1, 16] {
        bytes.extend_from_slice(&field.to_be_bytes());
    }
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&u64::MAX.to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    let mut file = std::fs::File::create(path).unwrap();
    file.write_all(&bytes).unwrap();
}

fn seconds_of(seconds: u64) -> Vec<i16> {
    vec![0i16; seconds as usize * SAMPLE_RATE as usize]
}

fn recording_of(samples: &[i16]) -> (tempfile::TempDir, RecordingPcm) {
    let dir = tempdir().unwrap();
    let part = dir.path().join("microphone.caf");
    write_part(&part, samples);
    let recording = RecordingPcm::open(&[part]).unwrap();
    (dir, recording)
}

fn playback_pair() -> (Vec<i16>, Vec<i16>) {
    let mut seed = 987654321u32;
    let playback: Vec<_> = (0..48_000)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as i16 / 2
        })
        .collect();
    let mic = std::iter::repeat_n(0, 903)
        .chain(playback.iter().map(|s| s / 5))
        .take(playback.len())
        .collect();
    (mic, playback)
}

#[test]
fn recognition_reads_only_the_paired_part_and_keeps_raw_pcm_and_offsets() {
    let (mic, playback) = playback_pair();
    let (first, _) = recording_of(&mic);
    let (second, _) = recording_of(&mic);
    let system = first.path().join("systemAudio.caf");
    write_part(&system, &playback);
    let both = RecordingPcm::open(&[
        first.path().join("microphone.caf"),
        second.path().join("microphone.caf"),
    ])
    .unwrap();
    let samples = both.read_for_recognition(31_003, 22_000).unwrap();
    assert_eq!(samples.len(), 22_000);
    assert!(samples[..16_997].iter().all(|s| s.unsigned_abs() <= 4));
    assert_eq!(&samples[16_997..], &mic[..5003]);
    assert_eq!(
        both.read(0, 96_000).unwrap(),
        [mic.as_slice(), mic.as_slice()].concat()
    );
    let remote = RecordingPcm::open(&[system]).unwrap();
    assert_eq!(remote.read_for_recognition(0, 48_000).unwrap(), playback);
}

#[test]
fn recognition_falls_back_to_the_mic_when_playback_is_short_broken_or_absent() {
    let (mic, playback) = playback_pair();
    let (dir, pcm) = recording_of(&mic);
    let reference = dir.path().join("systemAudio.caf");
    assert_eq!(pcm.read_for_recognition(0, 48_000).unwrap(), mic);
    write_part(&reference, &playback[..18_111]);
    let samples = pcm.read_for_recognition(0, 48_000).unwrap();
    assert!(samples[..15_360].iter().all(|s| s.unsigned_abs() <= 4));
    assert_eq!(&samples[18_111..], &mic[18_111..]);
    assert_eq!(
        pcm.read_for_recognition(28_000, 10_000).unwrap(),
        mic[28_000..38_000]
    );
    std::fs::write(&reference, b"caff").unwrap();
    assert_eq!(pcm.read_for_recognition(0, 48_000).unwrap(), mic);
}

#[cfg(unix)]
#[test]
fn recognition_will_not_follow_a_playback_symlink() {
    let (mic, playback) = playback_pair();
    let (dir, pcm) = recording_of(&mic);
    let (other, _) = recording_of(&playback);
    std::os::unix::fs::symlink(
        other.path().join("microphone.caf"),
        dir.path().join("systemAudio.caf"),
    )
    .unwrap();
    assert_eq!(pcm.read_for_recognition(0, 48_000).unwrap(), mic);
}

#[cfg(unix)]
#[test]
fn a_resumed_track_does_not_follow_a_replaced_session_directory() {
    let dir = tempdir().unwrap();
    let session = dir.path().join("session");
    let moved = dir.path().join("moved");
    let track = session.join("part-1/microphone.caf");
    std::fs::create_dir_all(track.parent().unwrap()).unwrap();
    write_part(&track, &[123, 456]);
    let recording = RecordingPcm::open(std::slice::from_ref(&track)).unwrap();
    assert_eq!(recording.read(0, 2).unwrap(), [123, 456]);
    std::fs::rename(&session, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &session).unwrap();
    assert!(recording.read(0, 2).is_err());
    assert!(recording.read_for_decoder(0, 2).is_err());
    assert!(RecordingPcm::open(&[track]).is_err());
}

#[test]
fn decoder_only_conditions_the_microphone_on_confirmed_playback() {
    let (mut mic, playback) = playback_pair();
    for (i, x) in mic.iter_mut().enumerate() {
        *x += if i % 2 == 0 { 2 } else { -2 };
        if (24_000..32_000).contains(&i) {
            *x += if i % 40 < 20 { 470 } else { -470 };
        }
    }
    let (dir, pcm) = recording_of(&mic);
    let system = dir.path().join("systemAudio.caf");
    let unpaired = pcm.read_for_decoder(0, 48_000).unwrap();
    assert!(!unpaired.reduced_playback);
    assert_eq!(unpaired.samples, mic);
    write_part(&system, &playback);
    let decoded = pcm.read_for_decoder(0, 48_000).unwrap();
    assert!(decoded.reduced_playback);
    assert!(decoded.samples[5_000..16_000].iter().all(|&x| x == 0));
    let energy = |v: &[i16]| v.iter().map(|s| f32::from(*s).powi(2)).sum::<f32>();
    let voice = pcm.read_for_recognition(0, 48_000).unwrap();
    let gain = (energy(&decoded.samples[24_000..32_000]) / energy(&voice[24_000..32_000])).sqrt();
    assert!((3.9..4.1).contains(&gain), "quiet mic gain {gain}");
    assert_eq!(pcm.read(0, 48_000).unwrap(), mic);
    let remote = RecordingPcm::open(&[system])
        .unwrap()
        .read_for_decoder(0, 48_000)
        .unwrap();
    assert!(!remote.reduced_playback);
    assert_eq!(remote.samples, playback);
}

#[cfg(unix)]
#[test]
fn a_substituted_microphone_is_never_read_by_any_consumer() {
    let (dir, pcm) = recording_of(&[1; 320]);
    let (other, _) = recording_of(&[2; 320]);
    let mic = dir.path().join("microphone.caf");
    std::fs::rename(&mic, dir.path().join("original.caf")).unwrap();
    std::os::unix::fs::symlink(other.path().join("microphone.caf"), &mic).unwrap();
    assert!(pcm.read(0, 320).is_err());
    assert!(pcm.read_for_decoder(0, 320).is_err());
    assert!(pcm.read_for_recognition(0, 320).is_err());
    assert!(RecordingPcm::open(&[mic]).is_err());
}

#[test]
fn all_readers_use_the_actual_caf_data_offset() {
    let samples = [-300, 256, 13, 700];
    let (dir, _) = recording_of(&samples);
    let mic = dir.path().join("microphone.caf");
    let mut file = std::fs::read(&mic).unwrap();
    file.splice(52..52, *b"free\0\0\0\0\0\0\0\x04test");
    std::fs::write(&mic, file).unwrap();
    let pcm = RecordingPcm::open(&[mic]).unwrap();
    assert_eq!(pcm.read(0, 4).unwrap(), samples);
    assert_eq!(pcm.read_for_recognition(1, 2).unwrap(), samples[1..3]);
    assert_eq!(pcm.read_for_decoder(0, 4).unwrap().samples, samples);
}

#[test]
fn shared_clock_reads_across_missing_parts_but_never_extends_the_active_tail() {
    use arca_audio::{Channel, RecordingArtifacts};
    let (dir, _) = recording_of(&[1; 17]);
    std::fs::create_dir(dir.path().join("part-1")).unwrap();
    write_part(&dir.path().join("part-1/microphone.caf"), &[2; 33]);
    std::fs::create_dir(dir.path().join("part-2")).unwrap();
    write_part(&dir.path().join("part-2/microphone.caf"), &[3; 65]);
    write_part(&dir.path().join("part-2/systemAudio.caf"), &[9; 16]);
    let art = RecordingArtifacts::open_growing(dir.path()).unwrap();
    let files = art
        .timeline()
        .flat_map(|(start, part)| {
            part.iter()
                .filter(|p| p.channel == Channel::SystemAudio)
                .map(move |p| (start, p.clone()))
        })
        .collect();
    let remote = RecordingPcm::on_timeline(files).unwrap();
    assert_eq!(remote.total_samples(), 66);
    assert_eq!(remote.read(0, 50).unwrap(), vec![0; 50]);
    assert_eq!(
        remote.read_for_recognition(48, 5).unwrap(),
        vec![0, 0, 9, 9, 9]
    );
    assert_eq!(remote.read(61, 5).unwrap(), vec![9; 5]);
    assert!(remote.read(66, 1).is_err());
}

#[test]
fn an_upload_is_the_recording_unless_the_speaker_is_heard_in_it() {
    // A voice with a wandering pitch, in syllables.
    let playback: Vec<_> = (0..16_000 * 12)
        .map(|i| {
            let turn = std::f32::consts::TAU * i as f32 / 16_000.;
            let bend = 3. * (0.7 * turn).sin() + 2. * (1.9 * turn).sin();
            let tones = (1..24).map(|k| k as f32);
            let tones = tones.map(|k| (k * (140. * turn + bend) + k).sin() / k);
            (2_600. * tones.sum::<f32>() * (3.1 * turn).sin().max(0.)) as i16
        })
        .collect();
    let mic: Vec<_> = std::iter::repeat_n(0, 903)
        .chain(playback.iter().map(|s| s / 3))
        .take(playback.len())
        .collect();
    let (dir, pcm) = recording_of(&mic);
    let len = mic.len() as u64;
    let system = dir.path().join("systemAudio.caf");
    assert_eq!(pcm.read_for_upload(0, len).unwrap().samples, mic);
    let unrelated: Vec<_> = playback.iter().rev().copied().collect();
    write_part(&system, &unrelated);
    let upload = pcm.read_for_upload(0, len).unwrap();
    assert!(!upload.reduced_playback);
    assert_eq!(upload.samples, mic);
    write_part(&system, &playback);
    let upload = pcm.read_for_upload(0, len).unwrap();
    assert!(upload.reduced_playback);
    let left = upload.samples.iter().filter(|s| s.unsigned_abs() > 100);
    assert!(left.count() < 8_000);
    assert_eq!(pcm.read(0, len).unwrap(), mic);
    let remote = RecordingPcm::open(&[system]).unwrap();
    assert_eq!(remote.read_for_upload(0, len).unwrap().samples, playback);
}

#[test]
fn decoder_preserves_far_reply_after_playback_stops() {
    let (mut mic, mut playback) = playback_pair();
    mic.resize(16_000 * 18, 0);
    playback.resize(mic.len(), 0);
    let mut seed = 42u32;
    let mut noise = |amp: i32| -> i16 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 16) as i16 as i32 * amp / 32768) as i16
    };
    for (i, x) in mic.iter_mut().enumerate() {
        *x += noise(26);
        if (4 * 16_000..8 * 16_000).contains(&i) {
            *x += noise(5000);
        }
        if (10 * 16_000..15 * 16_000).contains(&i) {
            *x += noise(70);
        }
    }
    let (dir, pcm) = recording_of(&mic);
    write_part(&dir.path().join("systemAudio.caf"), &playback);
    let decoded = pcm.read_for_decoder(0, mic.len() as u64).unwrap();
    assert!(decoded.reduced_playback);
    assert!(
        decoded.playback_rms[60..250]
            .iter()
            .all(|&level| level > 100.)
    );
    assert!(decoded.playback_rms[400..].iter().all(|&level| level == 0.));
    let reply = 10 * 16_000..15 * 16_000;
    assert!(
        decoded.samples[reply.clone()] == mic[reply],
        "a far local reply was lost"
    );
}

#[test]
fn quiet_backchannel_is_not_conditioned_out_under_playback() {
    let (mut mic, mut playback) = playback_pair();
    mic.resize(16_000 * 9, 0);
    playback.resize(mic.len(), 0);
    let reply = 20_000..24_800;
    let mut seed = 42u32;
    for (i, x) in mic.iter_mut().enumerate() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed >> 16) as i16;
        *x += noise / 1280;
        if (4 * 16_000..7 * 16_000).contains(&i) {
            *x += noise / 6;
        }
        if reply.contains(&i) {
            *x += if i % 80 < 40 { 35 } else { -35 };
        }
    }
    let (dir, pcm) = recording_of(&mic);
    write_part(&dir.path().join("systemAudio.caf"), &playback);
    let decoded = pcm.read_for_decoder(0, mic.len() as u64).unwrap();
    assert!(decoded.reduced_playback);
    let speech = &decoded.samples[reply];
    let projection = speech
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            if i % 80 < 40 {
                f32::from(v)
            } else {
                -f32::from(v)
            }
        })
        .sum::<f32>()
        / speech.len() as f32;
    assert!(
        (30.0..40.0).contains(&projection),
        "quiet backchannel level {projection}"
    );
    let power = speech.iter().map(|&s| f32::from(s).powi(2)).sum::<f32>() / speech.len() as f32;
    assert!(power.sqrt() < 80., "speaker playback remained");
}

fn consented_policy(dir: &Path) -> TranscriptionPolicy {
    let path = dir.join("consent.json");
    let mut policy = TranscriptionPolicy::load(&path).unwrap();
    policy
        .record_consent(CloudConsent::grant_now().unwrap(), &path)
        .unwrap();
    policy
}

async fn client_for(server: &MockServer) -> TranscribeClient {
    TranscribeClient::with_transport(
        &server.uri(),
        arca_core::transport::ReqwestTransport::new().unwrap(),
    )
    .unwrap()
}

fn success_body() -> serde_json::Value {
    json!({
        "text": "hello there",
        "language": "ko",
        "segments": [
            {"text": "hello", "start": 0.0, "end": 0.5, "speaker": "speaker_1"},
            {"text": "there", "start": 0.5, "end": 1.0}
        ]
    })
}

#[tokio::test]
async fn no_consent_starts_no_request() {
    let requests = Arc::new(AtomicUsize::new(0));
    let client = TranscribeClient::with_transport(
        "https://arca.example",
        InProcessTransport::new({
            let requests = requests.clone();
            move |_| {
                requests.fetch_add(1, Ordering::Relaxed);
                Err::<HttpResponse, HttpError>(HttpError::RequestFailed)
            }
        }),
    )
    .unwrap();
    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(1));
    let policy = TranscriptionPolicy::load(&dir.path().join("consent.json")).unwrap();
    let error = transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &dir.path().join("queue.json"),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, TranscribeError::ConsentRequired));
    assert_eq!(requests.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn success_returns_typed_segments_and_completes_the_queue() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body()))
        .mount(&server)
        .await;
    let client = client_for(&server).await;
    let result = client
        .transcribe(
            &credential(),
            &TranscribeOptions::default(),
            "clip-0.wav",
            &encode_wav(&[1, 2]).unwrap(),
            0.0,
        )
        .await
        .unwrap();
    assert_eq!(result.text, "hello there");
    assert_eq!(result.language.as_deref(), Some("ko"));
    assert_eq!(result.segments.len(), 2);
    assert_eq!(result.segments[0].speaker.as_deref(), Some("speaker_1"));
    assert_eq!(result.segments[0].start, 0.0);
    assert_eq!(result.segments[0].end, 0.5);
    assert_eq!(result.segments[1].speaker, None);
    assert_eq!(result.segments[1].end, 1.0);

    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(1));
    let policy = consented_policy(dir.path());
    let queue_path = dir.path().join("queue.json");
    transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &queue_path,
    )
    .await
    .unwrap();
    let queue = PendingQueue::load(&queue_path).unwrap().unwrap();
    assert_eq!(queue.pending_chunks(), 0);
}

#[tokio::test]
async fn unauthorized_stops_the_queue_and_keeps_chunks() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let client = client_for(&server).await;
    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(121));
    let policy = consented_policy(dir.path());
    let queue_path = dir.path().join("queue.json");
    let error = transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &queue_path,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, TranscribeError::Unauthorized));
    let queue = PendingQueue::load(&queue_path).unwrap().unwrap();
    assert_eq!(queue.total_chunks(), 2);
    assert_eq!(queue.pending_chunks(), 2);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn rate_limited_reports_the_retry_after_value() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "7"))
        .mount(&server)
        .await;
    let client = client_for(&server).await;
    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(1));
    let policy = consented_policy(dir.path());
    let error = transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &dir.path().join("queue.json"),
    )
    .await
    .unwrap_err();
    let TranscribeError::RateLimited { retry_after } = error else {
        panic!("expected RateLimited, got {error:?}");
    };
    assert_eq!(retry_after, Duration::from_secs(7));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn too_large_splits_the_chunk_then_succeeds() {
    let server = MockServer::start().await;
    // wiremock serves the first matching mock in mount order; the first mock
    // answers only the full-chunk upload, the catch-all the two halves.
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(413))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body()))
        .mount(&server)
        .await;
    let client = client_for(&server).await;
    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(3));
    let policy = consented_policy(dir.path());
    let queue_path = dir.path().join("queue.json");
    transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &queue_path,
    )
    .await
    .unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);
    assert!(String::from_utf8_lossy(&requests[0].body).contains("filename=\"clip-0.wav\""));
    assert!(String::from_utf8_lossy(&requests[1].body).contains("filename=\"clip-1.wav\""));
    assert!(String::from_utf8_lossy(&requests[2].body).contains("filename=\"clip-2.wav\""));
    let queue = PendingQueue::load(&queue_path).unwrap().unwrap();
    assert_eq!(queue.pending_chunks(), 0);
}

#[tokio::test]
async fn restart_resumes_without_reuploading_finished_chunks() {
    let first = MockServer::start().await;
    // wiremock serves the first matching mock in mount order; the first mock
    // answers chunk 0 only, and every later upload is refused.
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body()))
        .up_to_n_times(1)
        .mount(&first)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&first)
        .await;
    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(121));
    let policy = consented_policy(dir.path());
    let queue_path = dir.path().join("queue.json");
    let client = client_for(&first).await;
    let error = transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &queue_path,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, TranscribeError::Unauthorized));
    assert_eq!(first.received_requests().await.unwrap().len(), 2);

    // A restart with the same queue file only uploads what is still pending.
    let second = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body()))
        .mount(&second)
        .await;
    let client = client_for(&second).await;
    transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &queue_path,
    )
    .await
    .unwrap();
    let requests = second.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let body = String::from_utf8_lossy(&requests[0].body);
    assert!(body.contains("filename=\"clip-1.wav\""));
    assert!(!body.contains("filename=\"clip-0.wav\""));
    let queue = PendingQueue::load(&queue_path).unwrap().unwrap();
    assert_eq!(queue.pending_chunks(), 0);
    assert_eq!(queue.total_chunks(), 2);
}

#[tokio::test]
async fn request_matches_the_route_format() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body()))
        .mount(&server)
        .await;
    let client = client_for(&server).await;
    let samples = seconds_of(1);
    let wav = encode_wav(&samples).unwrap();
    client
        .transcribe(
            &credential(),
            &TranscribeOptions::default(),
            "clip-0.wav",
            &wav,
            1.0,
        )
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method.as_str(), "POST");
    assert_eq!(request.url.path(), TRANSCRIBE_PATH);
    let token = request
        .headers
        .get("x-arca-device")
        .and_then(|value| value.to_str().ok())
        .unwrap();
    assert_eq!(token, DEVICE_TOKEN);
    let content_type = request
        .headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap()
        .to_owned();
    assert!(content_type.starts_with("multipart/form-data; boundary=arca-transcribe-"));
    let boundary = content_type.rsplit('=').next().unwrap();
    let body = String::from_utf8_lossy(&request.body);
    for (field, value) in [
        ("model", "scribe_v2"),
        ("engine", "scribe"),
        ("audioSeconds", "1.0"),
    ] {
        let name = format!("name=\"{field}\"");
        let start = body.find(&name).unwrap();
        let value_start = start + name.len() + "\r\n\r\n".len();
        assert_eq!(
            &body[value_start..value_start + value.len()],
            value,
            "field {field}"
        );
    }
    assert!(
        body.contains("Content-Disposition: form-data; name=\"file\"; filename=\"clip-0.wav\"")
    );
    assert!(body.contains("Content-Type: audio/wav"));
    let closing = format!("\r\n--{boundary}--\r\n");
    let expected_tail = [&wav[..], closing.as_bytes()].concat();
    assert!(request.body.ends_with(closing.as_bytes()));
    assert!(request.body.ends_with(&expected_tail));
}

#[tokio::test]
async fn whisper_engine_sends_the_route_whisper_fields() {
    let captured: Arc<std::sync::Mutex<Option<HttpRequest>>> =
        Arc::new(std::sync::Mutex::new(None));
    let client = TranscribeClient::with_transport(
        "https://arca.example",
        InProcessTransport::new({
            let captured = captured.clone();
            move |request: HttpRequest| {
                let observed = HttpRequest {
                    method: request.method.clone(),
                    url: request.url.clone(),
                    headers: request.headers.clone(),
                    body: request.body.clone(),
                    response_body_limit: request.response_body_limit,
                };
                *captured.lock().unwrap() = Some(observed);
                Ok(HttpResponse {
                    status: StatusCode::OK,
                    headers: HeaderMap::new(),
                    body: success_body().to_string().into_bytes(),
                })
            }
        }),
    )
    .unwrap();
    let options = TranscribeOptions {
        engine: Engine::Whisper,
        language: None,
        prompt: Some("민성, TestFlight".to_owned()),
        keyterms: vec![],
    };
    client
        .transcribe(
            &credential(),
            &options,
            "clip-0.wav",
            &encode_wav(&[7]).unwrap(),
            2.0,
        )
        .await
        .unwrap();
    let guard = captured.lock().unwrap();
    let request = guard.as_ref().unwrap();
    assert_eq!(request.method.as_str(), "POST");
    assert_eq!(
        request.url.as_str(),
        "https://arca.example/api/arca/transcribe"
    );
    let body = String::from_utf8_lossy(&request.body);
    for expected in [
        "name=\"model\"",
        "whisper-1",
        "name=\"response_format\"",
        "verbose_json",
        "name=\"temperature\"",
        "0",
        "name=\"language\"",
        "auto",
        "name=\"audioSeconds\"",
        "2.0",
        "name=\"prompt\"",
        "민성, TestFlight",
    ] {
        assert!(body.contains(expected), "missing {expected:?}");
    }
}

#[test]
fn recording_reads_samples_across_parts() {
    let dir = tempdir().unwrap();
    let one_second = seconds_of(1);
    let mut first = one_second.clone();
    first[0] = -3;
    let mut second = seconds_of(1);
    second[7] = 321;
    let first_path = dir.path().join("part-1/microphone.caf");
    let second_path = dir.path().join("part-2/microphone.caf");
    std::fs::create_dir(dir.path().join("part-1")).unwrap();
    std::fs::create_dir(dir.path().join("part-2")).unwrap();
    write_part(&first_path, &first);
    write_part(&second_path, &second);
    let recording = RecordingPcm::open(&[first_path, second_path]).unwrap();
    assert_eq!(recording.total_samples(), 2 * SAMPLE_RATE as u64);
    let mut expected = first;
    expected.extend(second);
    assert_eq!(
        recording.read(0, recording.total_samples()).unwrap(),
        expected
    );
    let mid = SAMPLE_RATE as u64 - 3;
    assert_eq!(
        recording.read(mid, 6).unwrap(),
        expected[mid as usize..(mid + 6) as usize]
    );
    assert!(recording.read(mid, SAMPLE_RATE as u64 * 2).is_err());
}

#[test]
fn a_full_chunk_wav_stays_under_the_route_limit() {
    let samples = vec![0i16; SAMPLE_RATE as usize * CHUNK_SECONDS];
    let wav = encode_wav(&samples).unwrap();
    assert!(wav.len() <= MAX_AUDIO_UPLOAD_BYTES);
}

#[tokio::test]
async fn timeout_maps_to_a_retryable_error_and_keeps_the_chunk_pending() {
    let client = TranscribeClient::with_transport(
        "https://arca.example",
        InProcessTransport::new(|_| Err::<HttpResponse, HttpError>(HttpError::Timeout)),
    )
    .unwrap();
    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(1));
    let policy = consented_policy(dir.path());
    let queue_path = dir.path().join("queue.json");
    let error = transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &queue_path,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, TranscribeError::TimedOut));
    assert!(!format!("{error:?}").contains(DEVICE_TOKEN));
    let queue = PendingQueue::load(&queue_path).unwrap().unwrap();
    assert_eq!(queue.total_chunks(), 1);
    assert_eq!(queue.pending_chunks(), 1);
}

#[tokio::test]
async fn client_and_error_debug_output_never_contain_the_device_token() {
    let client = TranscribeClient::new("https://arca.example").unwrap();
    assert!(!format!("{client:?}").contains(DEVICE_TOKEN));

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let client = client_for(&server).await;
    let dir = tempdir().unwrap();
    let (_audio, recording) = recording_of(&seconds_of(1));
    let policy = consented_policy(dir.path());
    let error = transcribe_recording(
        &client,
        &credential(),
        &policy,
        &TranscribeOptions::default(),
        &recording,
        &dir.path().join("queue.json"),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, TranscribeError::Unauthorized));
    assert!(!format!("{error:?}").contains(DEVICE_TOKEN));
    assert!(!format!("{client:?}").contains(DEVICE_TOKEN));
}
