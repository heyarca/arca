//! Cohere Transcribe 2.0 Nano, the on-device engine for Macs with macOS 26 and an M3 or later.
//! The speech-transcriber helper runs the model. This module finds the helper, installs the model
//! and reads back timed words, which become rows the way the cloud engine's words do.

use super::*;
use std::{process::Stdio, time::Duration};

#[derive(Clone)]
struct File {
    name: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const SOURCE: &str = "https://huggingface.co/mmimazin/cohere-transcribe-2.0-nano-ios/resolve/e8dfa935828fb05f1bd5cb79ab25fa544ba460f4/8bit";
/// The folder names the pinned revision, so another revision never mixes with this one.
const FOLDER: &str = "cohere-nano-8bit-e8dfa935";
pub(super) const STAGING: &str = "cohere-nano.part";
const FILES: [File; 4] = [
    File {
        name: "index.json",
        bytes: 93_690,
        sha256: "af3daac0b9a218d74a8322bbe0f0896d6de3fcbc5a801ad195973d39fe0bb9e0",
    },
    File {
        name: "vocab.json",
        bytes: 170_589,
        sha256: "71fdbd5e26b07d5310d59ab46e3dda6e2bc9f143e9ed21a4c47b14ab1604517e",
    },
    // The word times need this one.
    File {
        name: "alignment.json",
        bytes: 599_106,
        sha256: "8d9588869cf05c4244e33fd797fafb38677d30ff9fc18f27f50a805d228551f3",
    },
    File {
        name: "weights.bin",
        bytes: 484_884_480,
        sha256: "611d35c61de34ddea2b4671a5b60ee4dd01d93dd563df1a953e6f509bd55629e",
    },
];
pub(super) const BYTES: u64 = FILES[0].bytes + FILES[1].bytes + FILES[2].bytes + FILES[3].bytes;

/// The on-device engine of one recording.
pub(super) enum Engine {
    Nano(Nano),
    Whisper(PathBuf),
}

impl Engine {
    /// Nano where it runs and its files are here or can be fetched. Whisper everywhere else.
    pub(super) async fn choose(s: &MeetingsApp) -> Result<Self> {
        if let Some(helper) = helper(s).await {
            match install(&s.model_dir, &FILES).await {
                Ok(model) => return Ok(Self::Nano(Nano::new(helper, model, chosen(s)))),
                Err(e) => eprintln!("Arca meetings: using Whisper ({})", e.0),
            }
        }
        Ok(Self::Whisper(model(&s.model_dir).await?))
    }

    /// What dictation and captions can use right away.
    pub(super) async fn installed(s: &MeetingsApp) -> Option<Self> {
        let model = s.model_dir.join(FOLDER);
        if let Some(helper) = helper(s).await
            && complete(&model, &FILES)
        {
            return Some(Self::Nano(Nano::new(helper, model, chosen(s))));
        }
        decoder(s)?;
        installed_model(s).map(Self::Whisper)
    }
}

pub(super) struct Nano {
    helper: PathBuf,
    model: PathBuf,
    /// The language the person chose for recordings. Without one the model hears it itself.
    pub(super) language: Option<&'static str>,
    limit: Duration,
}

impl Nano {
    fn new(helper: PathBuf, model: PathBuf, language: Option<&'static str>) -> Self {
        Self {
            helper,
            model,
            language,
            // Five minutes of speech take about a second. The first run on a
            // Mac also compiles the shaders.
            limit: Duration::from_secs(120),
        }
    }

    /// Stays running and answers one speech window after another.
    pub(super) fn live(&self, language: Option<&str>) -> Command {
        let mut command = Command::new(&self.helper);
        command.arg(&self.model).arg("--live").args(language);
        command
    }

    pub(super) async fn recognize(&self, audio: &FsPath) -> Result<ScribeResponse> {
        let run = Command::new(&self.helper)
            .arg(&self.model)
            .arg(audio)
            .args(self.language)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .output();
        let output = tokio::time::timeout(self.limit, run)
            .await
            .map_err(|_| Failure("local speech engine timed out"))??;
        if !output.status.success() {
            return Err(Failure("local speech engine failed"));
        }
        // No words is silence. A reply without the field is not a result.
        #[derive(Deserialize)]
        struct Reply {
            words: Vec<ScribeWord>,
        }
        let reply: Reply =
            serde_json::from_slice(&output.stdout).map_err(|_| Failure("invalid speech result"))?;
        Ok(ScribeResponse { words: reply.words })
    }
}

/// Turns the helper's timed words into the phrases Whisper's decoder answers with.
pub(super) fn phrases(mut reply: Value) -> Result<Value> {
    let Some(words) = reply.get_mut("words").map(Value::take) else {
        return Ok(reply);
    };
    let words = serde_json::from_value(words).map_err(|_| Failure("invalid speech result"))?;
    let rows = scribe_segments(ScribeResponse { words }, None, 0);
    let text: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
    let phrase =
        |row: &Segment| json!({"text": row.text, "startMs": row.start_ms, "endMs": row.end_ms});
    Ok(json!({
        "text": text.join(" "),
        "segments": rows.iter().map(phrase).collect::<Vec<_>>(),
        "language": reply["language"],
    }))
}

/// The languages of the model, as `ModelLanguages` in the helper lists them.
const LANGUAGES: [&str; 14] = [
    "ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh",
];

fn chosen(s: &Meetings) -> Option<&'static str> {
    let saved = s.prefs().ok()?.transcription_language?;
    language::code(&saved)
}

/// The helper, when this build ships it and it says that this Mac can run the model.
/// A helper that is missing, crashes or hangs means no until the daemon starts again.
/// So does a chosen language that the model does not know.
pub(super) async fn helper(s: &MeetingsApp) -> Option<PathBuf> {
    if chosen(s).is_some_and(|language| !LANGUAGES.contains(&language)) {
        return None;
    }
    let helper = s
        .chat
        .binary
        .parent()?
        .parent()?
        .join("speech-transcriber/arca-speech-transcriber");
    let supported = s.nano.get_or_init(async || {
        let check = Command::new(&helper)
            .arg("--supported")
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let answer = tokio::time::timeout(Duration::from_secs(30), check).await;
        matches!(answer, Ok(Ok(status)) if status.success())
    });
    supported.await.then_some(helper)
}

fn complete(folder: &FsPath, files: &[File]) -> bool {
    files.iter().all(|file| {
        fs::metadata(folder.join(file.name)).is_ok_and(|m| m.is_file() && m.len() == file.bytes)
    })
}

/// Goes away with a failed or cancelled download. The next one removes what a crash left.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The model folder. It gets its name only after every file in it has passed its check.
async fn install(dir: &FsPath, files: &[File]) -> Result<PathBuf> {
    let folder = dir.join(FOLDER);
    if complete(&folder, files) {
        return Ok(folder);
    }
    let lock = lock(dir).await?;
    if complete(&folder, files) {
        return Ok(folder);
    }
    // On its own, like the download of Whisper.
    let (dir, files) = (dir.to_owned(), files.to_vec());
    tokio::spawn(async move {
        let _lock = lock;
        download(&dir, &files).await
    })
    .await
    .map_err(|_| Failure("speech model download failed"))?
}

async fn download(dir: &FsPath, files: &[File]) -> Result<PathBuf> {
    let folder = dir.join(FOLDER);
    let staging = Staging(dir.join(STAGING));
    for stale in [&staging.0, &folder] {
        if stale.exists() {
            fs::remove_dir_all(stale)?;
        }
    }
    fs::create_dir(&staging.0)?;
    for file in files {
        let path = staging.0.join(file.name);
        // Below 270 kB/s the weights miss curl's 30 minutes, and curl would then start over twice.
        // End each try after one slow minute instead, so that Whisper can take over.
        let patience = ["--speed-limit", "270000", "--speed-time", "60"];
        fetch(
            &format!("{SOURCE}/{}", file.name),
            &path,
            file.bytes,
            &patience,
        )
        .await?;
        verify(&path, file.bytes, file.sha256).await?;
    }
    fs::rename(&staging.0, &folder)?;
    Ok(folder)
}

/// Bytes so far and in total, while this model is being downloaded.
pub(super) fn downloading(dir: &FsPath) -> Option<(u64, u64)> {
    let staging = dir.join(STAGING);
    let size = |file: &File| fs::metadata(staging.join(file.name)).map_or(0, |m| m.len());
    staging
        .is_dir()
        .then(|| (FILES.iter().map(size).sum(), BYTES))
}

#[cfg(test)]
mod tests;
