//! One transcription language per recording: the saved choice, otherwise the language
//! heard in the recording, limited to the languages this person uses.
//!
//! Whisper's own `auto` listens only to the first 30 seconds of a file. When those are
//! quiet it settles on English, and a wrong language does not fail: Korean speech comes
//! back as fluent English. So Arca asks about stretches that contain speech, and the
//! engine is always told the language.
use super::*;
use arca_audio::transcribe::encode_wav;
use tokio::process::Command;

pub(super) const AUTOMATIC: &str = "auto";

/// Every code whisper.cpp accepts. For any other code whisper-cli prints its usage and
/// exits successfully, without a transcript.
const KNOWN: &[&str] = &[
    "af", "am", "ar", "as", "az", "ba", "be", "bg", "bn", "bo", "br", "bs", "ca", "cs", "cy", "da",
    "de", "el", "en", "es", "et", "eu", "fa", "fi", "fo", "fr", "gl", "gu", "ha", "haw", "he",
    "hi", "hr", "ht", "hu", "hy", "id", "is", "it", "ja", "jw", "ka", "kk", "km", "kn", "ko", "la",
    "lb", "ln", "lo", "lt", "lv", "mg", "mi", "mk", "ml", "mn", "mr", "ms", "mt", "my", "ne", "nl",
    "nn", "no", "oc", "pa", "pl", "ps", "pt", "ro", "ru", "sa", "sd", "si", "sk", "sl", "sn", "so",
    "sq", "sr", "su", "sv", "sw", "ta", "te", "tg", "th", "tk", "tl", "tr", "tt", "uk", "ur", "uz",
    "vi", "yi", "yo", "yue", "zh",
];

/// 100 ms of 16 kHz audio, the unit in which speech is looked for.
const FRAME: usize = 1600;
/// One question to the engine hears 20 seconds.
const WINDOW: usize = 200;
/// Questions per recording, spread over its length.
const QUESTIONS: usize = 6;
/// Speech needed before asking is worthwhile: one second.
const ENOUGH: usize = 10;
/// Quieter frames hold no voice (about -58 dB below full scale).
const FLOOR: f32 = 40.0;
/// Below this (about -66 dB) there is nothing to hear: a muted microphone, or computer audio
/// while nothing plays.
pub(super) const AUDIBLE: f32 = 16.0;
/// Noise and silence also get an answer, but never a confident one.
const CONFIDENT: f32 = 0.5;

/// A stretch of 16 kHz mono audio: its length in samples and a way to read a part of it.
pub(super) trait Audio: Sync {
    fn samples(&self) -> u64;
    fn read(&self, start: u64, count: u64) -> Result<Vec<i16>>;
}

/// `ko-KR` and `zh-Hant-TW` as the code whisper.cpp uses, if it knows the language.
pub(super) fn code(tag: &str) -> Option<&'static str> {
    let base = tag.split(['-', '_']).next()?.to_ascii_lowercase();
    let base = match base.as_str() {
        "nb" => "no",
        "fil" => "tl",
        "iw" => "he",
        "in" => "id",
        "jv" => "jw",
        other => other,
    };
    KNOWN.iter().copied().find(|known| *known == base)
}

#[cfg(all(target_os = "macos", not(test)))]
fn preferred() -> Vec<String> {
    objc2_foundation::NSLocale::preferredLanguages()
        .iter()
        .map(|tag| tag.to_string())
        .collect()
}
#[cfg(any(not(target_os = "macos"), test))]
fn preferred() -> Vec<String> {
    vec!["en-KR".into(), "ko-KR".into()]
}

/// Arca's language first, then the Mac's preferred languages in their order.
pub(super) fn spoken_here(prefs: &Preferences) -> Vec<&'static str> {
    let mac = preferred();
    // Without a word from the window yet, follow the rule its "System" language uses.
    let system = match mac.first().and_then(|tag| code(tag)) {
        Some("ko") => "ko",
        _ => "en",
    };
    let app = prefs.app_language.as_deref().and_then(code);
    let mut found = vec![app.unwrap_or(system)];
    for tag in mac {
        if let Some(language) = code(&tag)
            && !found.contains(&language)
        {
            found.push(language);
        }
    }
    found
}

/// What the setting offers besides Automatic: Arca's two languages and the Mac's.
pub(super) fn choices(prefs: &Preferences) -> Vec<&'static str> {
    let mut offered = vec!["ko", "en"];
    offered.extend(
        spoken_here(prefs)
            .into_iter()
            .chain(prefs.transcription_language.as_deref().and_then(code))
            .filter(|language| !["ko", "en"].contains(language)),
    );
    offered.dedup();
    offered
}

/// The language to transcribe this audio in. Never fails: without a usable answer the
/// recording is transcribed in Arca's language.
pub(super) async fn choose(s: &Meetings, model: &FsPath, audio: &[&dyn Audio]) -> &'static str {
    let prefs = s.prefs().unwrap_or_default();
    if let Some(saved) = prefs.transcription_language.as_deref().and_then(code) {
        return saved;
    }
    let usual = spoken_here(&prefs);
    match heard(s, model, audio, &usual).await {
        Ok(Some(language)) => language,
        Ok(None) => usual[0],
        Err(e) => {
            eprintln!("Arca meetings: could not detect the language ({})", e.0);
            usual[0]
        }
    }
}

/// The language heard in the audio so far, or `None` without a confident answer.
pub(super) async fn heard(
    s: &Meetings,
    model: &FsPath,
    audio: &[&dyn Audio],
    usual: &[&'static str],
) -> Result<Option<&'static str>> {
    if let [only] = usual {
        return Ok(Some(*only));
    }
    let mut levels = Vec::new();
    for track in audio {
        levels.push(loudness(*track));
    }
    let work = workspace(s)?;
    let mut files = Vec::new();
    for (track, start) in speech(&levels) {
        let from = (start * FRAME) as u64;
        let count = audio[track].samples().min(from + (WINDOW * FRAME) as u64) - from;
        let path = work.path().join(format!("speech-{}.wav", files.len()));
        let wav = encode_wav(&audio[track].read(from, count)?)
            .map_err(|_| Failure("could not convert PCM"))?;
        fs::write(&path, wav)?;
        files.push(path);
    }
    if files.is_empty() {
        return Ok(None);
    }
    Ok(tally(&ask(s, model, &files).await?, usual))
}

/// Working files of one transcription. They are not part of the recording, so they stay
/// out of its folder and disappear with this value; `clear_workspaces` covers a crash.
pub(super) fn workspace(s: &Meetings) -> Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new()
        .prefix(WORKSPACE)
        .tempdir_in(&s.dir)?)
}
const WORKSPACE: &str = ".transcribing-";

pub(super) fn clear_workspaces(dir: &FsPath) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(WORKSPACE)
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The level of every 100 ms. An unreadable stretch counts as silence.
fn loudness(audio: &dyn Audio) -> Vec<f32> {
    const READ: u64 = 60 * 16_000;
    let mut out = Vec::new();
    for start in (0..audio.samples()).step_by(READ as usize) {
        let count = READ.min(audio.samples() - start);
        let samples = audio
            .read(start, count)
            .unwrap_or_else(|_| vec![0; count as usize]);
        out.extend(levels(&samples));
    }
    out
}

pub(super) fn levels(samples: &[i16]) -> Vec<f32> {
    let level = |frame: &[i16]| {
        let power: f32 = frame.iter().map(|v| f32::from(*v).powi(2)).sum();
        (power / frame.len() as f32).sqrt()
    };
    samples.chunks(FRAME).map(level).collect()
}

/// True when anything can be heard between two moments of a chunk with these levels.
pub(super) fn audible(levels: &[f32], from_ms: i64, to_ms: i64) -> bool {
    let first = (from_ms.max(0) / 100) as usize;
    let last = (to_ms.max(0) as usize).div_ceil(100).min(levels.len());
    levels
        .get(first..last)
        .is_some_and(|heard| heard.iter().any(|level| *level >= AUDIBLE))
}

/// Up to `QUESTIONS` stretches with the most speech, as (track, first frame), one from each
/// part of the recording. Counting loud frames keeps one slammed door from winning.
fn speech(levels: &[Vec<f32>]) -> Vec<(usize, usize)> {
    let mut sorted: Vec<f32> = levels.iter().flatten().copied().collect();
    sorted.sort_unstable_by(f32::total_cmp);
    let Some(voice) = sorted.get(sorted.len() * 95 / 100) else {
        return vec![];
    };
    let voiced = (voice / 8.0).max(FLOOR);
    let mut found: Vec<(usize, usize, usize)> = levels
        .iter()
        .enumerate()
        .flat_map(|(track, levels)| {
            levels.chunks(WINDOW).enumerate().map(move |(i, window)| {
                let loud = window.iter().filter(|level| **level >= voiced).count();
                (track, i * WINDOW, loud)
            })
        })
        .filter(|(_, _, loud)| *loud >= ENOUGH)
        .collect();
    // The same moment on both tracks belongs to the same part of the recording.
    found.sort_by_key(|(track, start, _)| (*start, *track));
    let group = found.len().div_ceil(QUESTIONS).max(1);
    found
        .chunks(group)
        .filter_map(|part| part.iter().max_by_key(|(_, _, loud)| *loud))
        .map(|(track, start, _)| (*track, *start))
        .collect()
}

/// The language with the most confident answers among those this person uses.
fn tally(answers: &[(String, f32)], usual: &[&'static str]) -> Option<&'static str> {
    let mut best = None;
    let mut most = 0.0;
    for language in usual {
        let votes: f32 = answers
            .iter()
            .filter(|(answer, sure)| answer == language && *sure >= CONFIDENT)
            .map(|(_, sure)| sure)
            .sum();
        if votes > most {
            most = votes;
            best = Some(*language);
        }
    }
    best
}

/// Asks the engine about every file in one run, so the model loads once.
async fn ask(s: &Meetings, model: &FsPath, files: &[PathBuf]) -> Result<Vec<(String, f32)>> {
    let mut command = Command::new(inference::engine(s, "whisper-cli")?);
    command.kill_on_drop(true).arg("-m").arg(model).arg("-dl");
    for file in files {
        command.arg("-f").arg(file);
    }
    let output = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .output()
        .await?;
    if !output.status.success() {
        return Err(Failure("local speech engine failed"));
    }
    Ok(answers(&String::from_utf8_lossy(&output.stderr)))
}

fn answers(log: &str) -> Vec<(String, f32)> {
    log.lines()
        .filter_map(|line| {
            let (language, rest) = line
                .split_once("auto-detected language: ")?
                .1
                .split_once(" (p = ")?;
            Some((language.to_owned(), rest.split(')').next()?.parse().ok()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_language_tags_become_codes_the_engine_accepts() {
        for (tag, expected) in [
            ("ko-KR", Some("ko")),
            ("en-KR", Some("en")),
            ("zh-Hant-TW", Some("zh")),
            ("yue-Hant-HK", Some("yue")),
            ("nb-NO", Some("no")),
            ("fil-PH", Some("tl")),
            ("JA", Some("ja")),
            ("tlh", None),
            ("auto", None),
            ("", None),
        ] {
            assert_eq!(code(tag), expected, "{tag}");
        }
    }

    #[test]
    fn arcas_language_leads_and_the_macs_languages_follow() {
        let prefs = |app: Option<&str>, saved: Option<&str>| Preferences {
            app_language: app.map(str::to_owned),
            transcription_language: saved.map(str::to_owned),
            ..Default::default()
        };
        assert_eq!(spoken_here(&prefs(None, None)), ["en", "ko"]);
        assert_eq!(spoken_here(&prefs(Some("ko"), None)), ["ko", "en"]);
        assert_eq!(choices(&prefs(Some("ko"), None)), ["ko", "en"]);
        assert_eq!(choices(&prefs(None, Some("ja"))), ["ko", "en", "ja"]);
    }

    #[test]
    fn questions_go_to_speech_spread_over_the_recording_and_never_to_silence() {
        let silence = |seconds: usize| vec![8.0; seconds * 10];
        let talk = |seconds: usize| -> Vec<f32> {
            (0..seconds * 10)
                .map(|i| if i % 3 == 0 { 30.0 } else { 900.0 })
                .collect()
        };
        assert!(speech(&[]).is_empty());
        assert!(speech(&[silence(300)]).is_empty());
        // A quiet start and one loud bang do not attract a question.
        let mut quiet_start = silence(60);
        quiet_start[100] = 20_000.0;
        let asked = speech(&[[quiet_start, talk(40), silence(60)].concat()]);
        assert_eq!(asked, [(0, 600), (0, 800)]);
        // A long call is sampled along its whole length, on whichever side speaks.
        let mic = [talk(600), silence(600)].concat();
        let system = [silence(600), talk(600)].concat();
        let asked = speech(&[mic, system]);
        assert_eq!(asked.len(), QUESTIONS);
        assert!(asked.iter().any(|(track, _)| *track == 0));
        assert!(asked.iter().any(|(track, _)| *track == 1));
        assert!(
            asked
                .iter()
                .all(|(track, start)| (*start >= 6000) == (*track == 1))
        );
        // A short memo is one question about all of it.
        assert_eq!(speech(&[talk(4)]), [(0, 0)]);
    }

    #[test]
    fn only_confident_answers_in_a_usual_language_count() {
        let said = |rows: &[(&str, f32)]| -> Vec<(String, f32)> {
            rows.iter().map(|(l, p)| ((*l).to_owned(), *p)).collect()
        };
        let usual = ["en", "ko"];
        // Values measured on noisy Korean room audio: one stretch sounded Japanese.
        let noisy = said(&[("ko", 0.93), ("ja", 0.64), ("en", 0.40), ("ko", 0.59)]);
        assert_eq!(tally(&noisy, &usual), Some("ko"));
        assert_eq!(tally(&said(&[("en", 0.40), ("ja", 0.99)]), &usual), None);
        assert_eq!(
            tally(&said(&[("ko", 0.9), ("en", 0.9)]), &usual),
            Some("en")
        );
        assert_eq!(tally(&[], &usual), None);
    }

    #[test]
    fn the_engines_log_lines_are_read_in_order() {
        let log = "whisper_init: loading\n\
            whisper_full_with_state: auto-detected language: ko (p = 0.999206)\n\
            main: processing 'speech-1.wav'\n\
            whisper_full_with_state: auto-detected language: en (p = 0.402207)\n";
        assert_eq!(
            answers(log),
            [("ko".to_owned(), 0.999206), ("en".to_owned(), 0.402207)]
        );
        assert!(answers("auto-detected language: ").is_empty());
    }

    #[test]
    fn working_files_left_by_a_crash_are_cleared_and_recordings_are_not() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(format!("{WORKSPACE}abc"))).unwrap();
        let recording = dir.path().join(Uuid::new_v4().to_string());
        fs::create_dir(&recording).unwrap();
        clear_workspaces(dir.path());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(recording.is_dir());
    }
}
