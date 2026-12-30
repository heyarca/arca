use super::super::super::{share, tests as meetings};
use super::*;
use std::{os::unix::fs::PermissionsExt, time::Instant};

const WHISPER: &str = "large-v3-turbo-q5_0.bin";

/// A Mac with a fake helper, a fake Whisper and one imported recording.
struct Mac {
    root: tempfile::TempDir,
    s: MeetingsApp,
    m: Meeting,
}

impl Mac {
    fn new(helper: Option<&str>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let offline = share::Share::new(Arc::new(share::Offline));
        let s = meetings::service_with(&state, offline);
        fs::create_dir_all(&s.model_dir).unwrap();
        let m = meetings::fixture(&s);
        let tone: Vec<_> = (0..16_000 * 4)
            .map(|i| if i % 32 < 16 { 900 } else { -900 })
            .collect();
        fs::write(
            s.folder(m.id).join("import.wav"),
            encode_wav(&tone).unwrap(),
        )
        .unwrap();
        let mac = Self { root, s, m };
        if let Some(body) = helper {
            mac.script("speech-transcriber/arca-speech-transcriber", body);
        }
        mac
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn with_whisper(self) -> Self {
        self.script(
            "whisper/whisper-cli",
            r#"while [ $# -gt 0 ]; do
  case "$1" in
    -dl) exit 0 ;;
    -of) out="$2"; shift ;;
  esac
  shift
done
: "${out:?missing output path}"
printf '{"transcription":[{"offsets":{"from":0,"to":900},"text":" from whisper"}]}' > "$out.json""#,
        );
        sparse(&self.s.model_dir.join(WHISPER), MODEL_BYTES);
        self
    }

    fn with_nano(self) -> Self {
        for file in &FILES {
            sparse(&self.s.model_dir.join(FOLDER).join(file.name), file.bytes);
        }
        self
    }

    fn nano_runs(&self) -> usize {
        fs::read_to_string(self.root.path().join("runs")).map_or(0, |log| log.lines().count())
    }

    fn capture(&self, channel: &str, level: i16, tail: i16) {
        let sessions = OwnerSessions::open(&self.s.chat.state, "desktop").unwrap();
        let capture = sessions
            .open_prepared(&self.m.id.to_string())
            .or_else(|_| sessions.create(&self.m.id.to_string()))
            .unwrap();
        let mut caf = super::super::super::live::tests::caf_header();
        for sample in [level, tail, tail, tail] {
            for _ in 0..8000 {
                caf.extend_from_slice(&sample.to_le_bytes());
                caf.extend_from_slice(&(-sample).to_le_bytes());
            }
        }
        fs::write(capture.path().join(channel), caf).unwrap();
        fs::write(capture.path().join("finished"), b"arca-audio-v1\n").unwrap();
        let import = self.s.folder(self.m.id).join("import.wav");
        if import.exists() {
            fs::remove_file(import).unwrap();
        }
    }

    async fn transcribe(&mut self) -> Result<Vec<(i64, i64, String)>> {
        transcribe(
            &self.s,
            &mut self.m,
            &scribe::Approval::Local,
            Default::default(),
        )
        .await?;
        let row = |row: &Segment| (row.start_ms, row.end_ms, row.text.clone());
        Ok(self.m.segments.iter().map(row).collect())
    }
}

/// A live helper that answers one window of 1000 samples.
fn live(ready: &str, reply: &str) -> String {
    format!("echo {ready}\nhead -c 2004 > /dev/null\n{reply}\ncat > /dev/null")
}

/// The right size without the content: an installed model is recognised by size.
fn sparse(path: &FsPath, bytes: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::File::create(path).unwrap().set_len(bytes).unwrap();
}

/// A helper on a supported Mac. It notes each run and then does what the test asks.
fn helper(body: &str) -> String {
    format!("[ \"$1\" = --supported ] && exit 0\necho run >> \"$(dirname \"$0\")/../runs\"\n{body}")
}

const WORDS: &str = r#"printf '{"words":[{"text":" 네,","start":0.2,"end":0.5},{"text":" 좋아요.","start":0.5,"end":1.1},{"text":" 다음","start":1.2,"end":1.6},{"text":" 안건은요?","start":1.6,"end":2.4}]}'"#;

fn whisper_only() -> Vec<(i64, i64, String)> {
    vec![(0, 900, "from whisper".into())]
}

#[tokio::test]
async fn a_supported_mac_gets_one_row_per_sentence_from_nano() {
    let mut mac = Mac::new(Some(&helper(WORDS))).with_nano();
    assert_eq!(
        mac.transcribe().await.unwrap(),
        [
            (200, 1100, "네, 좋아요.".into()),
            (1200, 2400, "다음 안건은요?".into())
        ]
    );
    assert!(mac.m.transcription == Some(scribe::Processing::Local));
    assert!(!mac.s.model_dir.join(WHISPER).exists());
}

#[tokio::test]
async fn an_unsupported_mac_keeps_whisper_and_downloads_nothing_else() {
    for answer in [None, Some("exit 1"), Some("kill -9 $$")] {
        let mut mac = Mac::new(answer).with_whisper();
        assert_eq!(mac.transcribe().await.unwrap(), whisper_only());
        assert!(!mac.s.model_dir.join(FOLDER).exists());
    }
}

#[tokio::test]
async fn both_queued_recordings_use_whisper_while_one_nano_download_waits() {
    let mac = Mac::new(Some(&helper(WORDS))).with_whisper();
    let s = &mac.s;
    write(
        &s.dir.join("preferences.json"),
        &Preferences {
            disabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    let downloading = lock(&s.model_dir).await.unwrap();
    let queue = || {
        let mut m = meetings::fixture(s);
        fs::copy(
            s.folder(mac.m.id).join("import.wav"),
            s.folder(m.id).join("import.wav"),
        )
        .unwrap();
        (m.notes, m.segments, m.phase) = (None, vec![], Phase::Queued);
        s.save(&m).unwrap();
        s.queue(m.id, None, Default::default());
        m.id
    };
    for id in [queue(), queue()] {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let m = s.get(id).unwrap();
                assert!(!matches!(m.phase, Phase::Downloading | Phase::Failed));
                if m.phase == Phase::TranscriptReady {
                    assert_eq!(m.segments[0].text, "from whisper");
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
    assert_eq!(mac.nano_runs(), 0);
    assert!(s.nano_retry.try_lock().is_err());
    // Publish a complete model while holding the file lock, as an installer does.
    let mut mac = mac.with_nano();
    drop(downloading);
    {
        // Ensure the background task has seen the completed install before
        // the temporary profile goes away.
        let retry = mac.s.nano_retry.lock().await;
        assert!(retry.is_none());
    }
    assert_eq!(mac.transcribe().await.unwrap().len(), 2);
    assert_eq!(mac.nano_runs(), 1);
    assert!(mac.s.model_dir.join(WHISPER).exists());
}

#[tokio::test]
async fn an_installed_whisper_keeps_working_during_nano_download_backoff() {
    let mut mac = Mac::new(Some(&helper(WORDS))).with_whisper();
    assert_eq!(mac.transcribe().await.unwrap(), whisper_only());
    assert_eq!(mac.nano_runs(), 0);
    let until = mac.s.nano_retry.lock().await.unwrap();
    assert!(until > Instant::now());
    assert_eq!(downloading(&mac.s.model_dir), Some((0, BYTES)));
    assert_eq!(mac.transcribe().await.unwrap(), whisper_only());
    {
        let mut retry = mac.s.nano_retry.try_lock().unwrap();
        assert_eq!(*retry, Some(until));
        *retry = Some(Instant::now());
    }
    assert_eq!(mac.transcribe().await.unwrap(), whisper_only());
    assert!(mac.s.nano_retry.lock().await.unwrap() > Instant::now());
}

#[tokio::test]
async fn whisper_finishes_a_recording_that_nano_cannot() {
    for failure in ["exit 1", "kill -9 $$", "echo oops", "echo '{}'"] {
        // The second part fails. The first part's words stay.
        let body = format!(
            "[ $(wc -l < \"$(dirname \"$0\")/../runs\") -lt 2 ] && {{ {WORDS}; exit 0; }}\n{failure}"
        );
        let mut mac = Mac::new(Some(&helper(&body))).with_nano().with_whisper();
        let mut samples = vec![0; 3 * CHUNK_SAMPLES + 16_000];
        for start in (0..samples.len()).step_by(CHUNK_SAMPLES) {
            let seconds = if start == 0 { 4 } else { 1 };
            for (i, sample) in samples[start..start + seconds * 16_000]
                .iter_mut()
                .enumerate()
            {
                *sample = if i % 2 == 0 { 900 } else { -900 };
            }
        }
        // Keep the original four-part assertion, now through the recording worker.
        let audio = mac.s.folder(mac.m.id).join("import.wav");
        fs::write(audio, encode_wav(&samples).unwrap()).unwrap();
        let rows = mac.transcribe().await.unwrap();
        let texts: Vec<_> = rows.iter().map(|row| row.2.as_str()).collect();
        assert_eq!(
            texts,
            [
                "네, 좋아요.",
                "다음 안건은요?",
                "from whisper",
                "from whisper",
                "from whisper"
            ],
            "{failure}"
        );
        assert_eq!(
            rows.iter().map(|row| row.0).collect::<Vec<_>>(),
            [200, 1200, 300_000, 600_000, 900_000],
            "{failure}"
        );
        assert!(mac.m.missing.is_empty(), "{failure}");
        // Nano is not asked again after it failed.
        assert_eq!(mac.nano_runs(), 2, "{failure}");
    }
}

#[tokio::test]
async fn nano_drops_invented_words_on_recorded_silence() {
    let reply = r#"printf '{"words":[{"text":"Hello.","start":0.1,"end":0.8},{"text":" Okay.","start":2.5,"end":3.5}]}'"#;
    for tail in [0, 10] {
        let mut mac = Mac::new(Some(&helper(reply))).with_nano();
        mac.capture("microphone.caf", 900, tail);
        mac.capture("systemAudio.caf", tail, tail);
        assert_eq!(
            mac.transcribe().await.unwrap(),
            [(100, 800, "Hello.".into())]
        );
        assert_eq!(mac.m.segments[0].channel.as_deref(), Some("mic"));
        assert_eq!(mac.nano_runs(), 1);
        assert!(mac.m.missing.is_empty());
    }
}

#[tokio::test]
async fn a_saved_language_is_passed_to_nano_or_uses_whisper_if_unsupported() {
    let mac = Mac::new(Some(&helper(&format!(
        r#"echo "$3" > "$0.language"
{WORDS}"#
    ))))
    .with_nano();
    let mut mac = mac.with_whisper();
    for requested in ["ja", "ru"] {
        write(
            &mac.s.dir.join("preferences.json"),
            &Preferences {
                transcription_language: Some(requested.into()),
                ..Preferences::default()
            },
        )
        .unwrap();
        let rows = mac.transcribe().await.unwrap();
        assert_eq!(mac.m.language.as_deref(), Some(requested));
        if requested == "ja" {
            assert_eq!(rows.len(), 2);
            let args = mac
                .root
                .path()
                .join("speech-transcriber/arca-speech-transcriber.language");
            assert_eq!(fs::read_to_string(args).unwrap().trim(), "ja");
        } else {
            assert_eq!(rows, whisper_only());
        }
        assert_eq!(mac.nano_runs(), 1);
    }
}

#[tokio::test]
async fn a_failed_whisper_download_saves_the_partial_transcript_for_speaker_separation() {
    let body = format!("[ $(wc -l < \"$(dirname \"$0\")/../runs\") -ne 2 ] || exit 1\n{WORDS}");
    let mut mac = Mac::new(Some(&helper(&body))).with_nano();
    let mut samples = vec![0; 2 * CHUNK_SAMPLES + 4 * 16_000];
    for start in (0..samples.len()).step_by(CHUNK_SAMPLES) {
        for (i, sample) in samples[start..start + 4 * 16_000].iter_mut().enumerate() {
            *sample = if i % 2 == 0 { 900 } else { -900 };
        }
    }
    let audio = mac.s.folder(mac.m.id).join("import.wav");
    fs::write(audio, encode_wav(&samples).unwrap()).unwrap();
    mac.m.notes = None;
    mac.m.segments.clear();
    mac.transcribe().await.unwrap();
    let saved = mac.s.get(mac.m.id).unwrap();
    assert!(saved.phase == Phase::Transcribing);
    assert_eq!(
        saved
            .segments
            .iter()
            .map(|row| row.start_ms)
            .collect::<Vec<_>>(),
        [200, 1200, 600_200, 601_200]
    );
    assert_eq!(mac.nano_runs(), 3);
    assert_eq!(saved.missing.len(), 1);
    assert!(!mac.s.model_dir.join(WHISPER).exists());
    assert_eq!(progress(&mac.s.model_dir), (0, MODEL_BYTES));
}

#[tokio::test]
async fn a_whisper_download_sets_the_phase_while_it_is_starting() {
    let mut mac = Mac::new(None);
    let s = &mac.s;
    let id = mac.m.id;
    let result = model(&s.model_dir, || {
        start_download(s, &mut mac.m)?;
        assert!(s.get(id).unwrap().phase == Phase::Downloading);
        assert_eq!(progress(&s.model_dir), (0, MODEL_BYTES));
        Ok(())
    })
    .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn captions_do_not_download_whisper_after_a_failed_nano_install() {
    let mac = Mac::new(Some(&helper(WORDS)));
    mac.script("whisper/talk-decoder", "echo ready");
    fs::create_dir(mac.s.model_dir.join("served")).unwrap();
    fs::write(mac.s.model_dir.join("served/index.json"), "corrupt").unwrap();
    assert_eq!(live_download(&mac.s).await, Some(BYTES));
    let error = prepare_live(&mac.s).await.unwrap_err();
    assert_eq!(error.0, "speech model checksum mismatch");
    assert!(!mac.s.model_dir.join(WHISPER).exists());
}

#[tokio::test]
async fn a_helper_that_hangs_is_stopped() {
    let mac = Mac::new(Some("sleep 60"));
    let nano = Nano {
        helper: mac
            .root
            .path()
            .join("speech-transcriber/arca-speech-transcriber"),
        model: mac.s.model_dir.join(FOLDER),
        language: None,
        limit: Duration::from_millis(200),
    };
    let failure = nano.recognize(FsPath::new("part.wav")).await.err().unwrap();
    assert_eq!(failure.0, "local speech engine timed out");
}

#[tokio::test]
async fn a_model_gets_its_name_only_after_every_file_passed() {
    // The digests of "hello" and "abc".
    let files = [
        File {
            name: "index.json",
            bytes: 5,
            sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        },
        File {
            name: "weights.bin",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        },
    ];
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let folder = dir.join(FOLDER);
    fs::create_dir(dir.join("served")).unwrap();
    fs::write(dir.join(WHISPER), "kept").unwrap();
    fs::write(dir.join("served/index.json"), "hello").unwrap();
    // Missing, altered, too short, too long.
    for weights in [None, Some("abd"), Some("ab"), Some("abcd")] {
        if let Some(weights) = weights {
            fs::write(dir.join("served/weights.bin"), weights).unwrap();
        }
        assert!(
            install(dir, &files, FOREGROUND_SPEED, || Ok(()))
                .await
                .is_err()
        );
        assert!(!folder.exists());
        assert_eq!(
            fs::read(dir.join(STAGING).join("index.json")).unwrap(),
            b"hello"
        );
    }
    // A folder that lost a file is fetched again. A partial transfer resumes.
    fs::write(dir.join("served/weights.bin"), "abc").unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("index.json"), "hello").unwrap();
    fs::write(dir.join(STAGING).join("weights.bin"), "ab").unwrap();
    assert_eq!(
        install(dir, &files, FOREGROUND_SPEED, || Ok(()))
            .await
            .unwrap(),
        folder
    );
    assert_eq!(fs::read(folder.join("weights.bin")).unwrap(), b"abc");
    assert!(complete(&folder, &files) && !dir.join(STAGING).exists());
    assert_eq!(fs::read(dir.join(WHISPER)).unwrap(), b"kept");
}

#[tokio::test]
async fn an_installed_model_does_not_wait_for_the_download_of_the_other() {
    let mac = Mac::new(None).with_whisper().with_nano();
    let dir = &mac.s.model_dir;
    let _downloading = lock(dir).await.unwrap();
    let soon = Duration::from_secs(5);
    let whisper = tokio::time::timeout(soon, model(dir, || panic!("Whisper is installed")))
        .await
        .unwrap();
    assert_eq!(whisper.unwrap(), dir.join(WHISPER));
    let nano = tokio::time::timeout(
        soon,
        install(dir, &FILES, FOREGROUND_SPEED, || {
            panic!("Nano is installed")
        }),
    )
    .await;
    assert_eq!(nano.unwrap().unwrap(), dir.join(FOLDER));
}

#[test]
fn the_total_belongs_to_the_model_that_is_downloading() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    assert_eq!(progress(dir), (0, MODEL_BYTES));
    sparse(&dir.join("download.part"), 70);
    assert_eq!(progress(dir), (70, MODEL_BYTES));
    sparse(&dir.join(STAGING).join("index.json"), FILES[0].bytes);
    sparse(&dir.join(STAGING).join("weights.bin"), 1000);
    assert_eq!(downloading(dir), Some((94_690, 485_747_865)));
}

#[tokio::test]
async fn a_whisper_attempt_preserves_the_nano_partial() {
    let mac = Mac::new(None);
    let dir = &mac.s.model_dir;
    sparse(&dir.join(STAGING).join("weights.bin"), 1000);
    assert!(model(dir, || Ok(())).await.is_err());
    assert_eq!(downloading(dir), Some((1000, BYTES)));
}

#[tokio::test]
async fn an_upload_does_not_ask_whether_nano_runs_here() {
    let mut mac = Mac::new(Some("echo asked > \"$0.asked\""));
    // Nothing is sent from a silent recording, and no engine is needed.
    let audio = mac.s.folder(mac.m.id).join("import.wav");
    fs::write(audio, encode_wav(&[0; 16_000]).unwrap()).unwrap();
    let cloud = Scribe::new("http://127.0.0.1:9/".into()).ok();
    let result = transcribe_with(&mac.s, &mut mac.m, &scribe::Approval::Local, cloud).await;
    assert_eq!(result.err().unwrap().0, "no speech recognized");
    let asked = "speech-transcriber/arca-speech-transcriber.asked";
    assert!(!mac.root.path().join(asked).exists());
}

#[tokio::test]
async fn captions_and_dictation_use_the_model_of_saved_recordings() {
    let reply = WORDS.replace("]}'", "],\"language\":\"ko\"}\\n'");
    let mac = Mac::new(Some(&helper(&live("ready", &reply)))).with_nano();
    let s = &mac.s;
    assert!(local_ready(s).await);
    assert!(live_download(s).await.is_none());
    let mut decoder = TalkDecoder::open(s, None, None, false).await.unwrap();
    assert_eq!(
        decoder.transcribe(&[5; 2000]).await.unwrap(),
        json!({"text": "네, 좋아요. 다음 안건은요?", "language": "ko", "segments": [
            {"text": "네, 좋아요.", "startMs": 200, "endMs": 1100},
            {"text": "다음 안건은요?", "startMs": 1200, "endMs": 2400},
        ]})
    );
    let wav = encode_wav(&[5; 1000]).unwrap();
    let Json(said) = talk(State(s.clone()), wav.into()).await.unwrap();
    assert_eq!(
        said,
        json!({"text": "네, 좋아요. 다음 안건은요?", "language": "ko"})
    );
}

#[tokio::test]
async fn a_supported_mac_is_offered_the_smaller_download_once() {
    let mac = Mac::new(Some(&helper("exit 1")));
    assert!(!local_ready(&mac.s).await);
    assert_eq!(live_download(&mac.s).await, Some(485_747_865));
    assert!(TalkDecoder::open(&mac.s, None, None, false).await.is_err());
    // Asking for captions does not download.
    assert!(!mac.s.model_dir.join("model.lock").exists());
    // A Whisper that is already here is enough.
    let mac = mac.with_whisper();
    mac.script("whisper/talk-decoder", "echo ready");
    assert!(local_ready(&mac.s).await);
    assert!(live_download(&mac.s).await.is_none());
}

#[tokio::test]
async fn an_installed_whisper_takes_over_when_the_live_helper_does_not_start() {
    let heard = json!({"text": "from whisper", "segments": [], "language": "en"});
    for failure in ["exit 1", "kill -9 $$", "echo no"] {
        let mac = Mac::new(Some(&helper(failure))).with_nano();
        assert!(TalkDecoder::open(&mac.s, None, None, false).await.is_err());
        let mac = mac.with_whisper();
        mac.script(
            "whisper/talk-decoder",
            &live("ready", &format!("echo '{heard}'")),
        );
        let mut decoder = TalkDecoder::open(&mac.s, None, None, false).await.unwrap();
        assert_eq!(decoder.transcribe(&[5; 2000]).await.unwrap(), heard);
    }
}

#[tokio::test]
async fn an_installed_whisper_takes_over_when_nano_starts_but_cannot_answer() {
    let mac = Mac::new(Some(&helper(&live("ready", "exit 1")))).with_nano();
    let wav = encode_wav(&[5; 1000]).unwrap();
    assert!(
        talk(State(mac.s.clone()), wav.clone().into())
            .await
            .is_err()
    );
    assert_eq!(mac.nano_runs(), 2);
    let mac = mac.with_whisper();
    mac.script(
        "whisper/talk-decoder",
        r#"echo ready
while [ "$(head -c 2004 | wc -c)" -eq 2004 ]; do
    echo '{"text":"from whisper","segments":[],"language":"en"}'
done"#,
    );
    for _ in 0..2 {
        let Json(said) = talk(State(mac.s.clone()), wav.clone().into())
            .await
            .unwrap();
        assert_eq!(said, json!({"text": "from whisper", "language": "en"}));
        // Two more tries at first. After that Nano is not asked again.
        assert_eq!(mac.nano_runs(), 4);
    }
}

#[tokio::test]
async fn three_recording_starts_respect_backoff_when_whisper_works() {
    let mac = Mac::new(Some(&helper(WORDS))).with_whisper();
    mac.script("whisper/talk-decoder", "exit 0");
    let served = mac.root.path().join("served");
    fs::create_dir(&served).unwrap();
    sparse(&served.join("index.json"), FILES[0].bytes);
    prefetch::Prefetch::warm(&mac.s, false);
    assert!(mac.s.nano_retry.lock().await.unwrap() > Instant::now());
    let staging = mac.s.model_dir.join(STAGING);
    assert!(staging.is_dir());
    fs::remove_dir_all(&staging).unwrap();
    for _ in 0..3 {
        prefetch::Prefetch::warm(&mac.s, true);
        assert!(mac.s.nano_retry.lock().await.unwrap() > Instant::now());
        mac.s.prefetch.recording_ended();
        assert!(!staging.exists());
    }
}

#[tokio::test]
async fn paused_models_only_download_for_a_recording_with_no_engine() {
    let mut mac = Mac::new(Some(&helper("exit 1"))).with_nano();
    let pause: prefetch::Pause = serde_json::from_value(json!({"paused": true})).unwrap();
    let Json(paused) = prefetch::set(State(mac.s.clone()), None, Json(pause))
        .await
        .unwrap();
    assert_eq!(paused["paused"], true);
    mac.capture("microphone.caf", 900, 900);
    assert_eq!(
        mac.transcribe().await.unwrap_err().0,
        "speech model download is paused"
    );
    assert!(!mac.s.model_dir.join("model.lock").exists());

    fs::remove_dir_all(mac.s.model_dir.join(FOLDER)).unwrap();
    fs::create_dir(mac.s.model_dir.join("served")).unwrap();
    fs::write(mac.s.model_dir.join("served/index.json"), "corrupt").unwrap();
    assert_eq!(
        prepare_live(&mac.s).await.unwrap_err().0,
        "speech model checksum mismatch"
    );
    let s = mac.s.clone();
    let needed = prefetch::Prefetch::download(&s, true, None, BYTES, async {
        let status = prefetch::get(State(s.clone()), None).await.unwrap().0;
        assert_eq!(status["paused"], true);
        assert_eq!(status["downloading"], true);
        assert_eq!(prefetch::progress(&s).unwrap()["total"], BYTES);
        Err(Failure("test transfer ended"))
    })
    .await;
    assert_eq!(needed.unwrap_err().0, "test transfer ended");
    let status = prefetch::get(State(s.clone()), None).await.unwrap().0;
    assert_eq!(status["downloading"], false);
    let mut called = false;
    let _ = prefetch::Prefetch::download(&s, false, None, BYTES, async {
        called = true;
        Err(Failure("test transfer ended"))
    })
    .await;
    assert!(!called);
}
