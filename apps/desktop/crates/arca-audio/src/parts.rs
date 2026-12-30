use crate::{
    caf,
    joining::Stretch,
    pcm::{Normalizer, SAMPLE_RATE},
    session_fs::{self, SessionDir},
    source::PcmPacket,
};
use cap_std::fs::{Dir, File};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const FINISHED: &str = "finished";
const PENDING: &str = ".finished.pending";
const COMPLETION: &[u8] = b"arca-audio-v1\n";
const PART_PREFIX: &str = "part-";
const RECORDINGS: &str = "recordings";
const OWNERS: &str = "owners";
const SESSIONS: &str = "sessions";
const MANIFEST: &str = "session.json";
const MANIFEST_VERSION: u32 = 1;
const DAMAGED_ATTEMPTS: usize = 32;
const CAPTURE_TIME: &str = "capture-time.json";
const CAPTURE_TIME_PENDING: &str = ".capture-time.pending";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingWindow {
    pub started_at_ms: i64,
    pub ended_at_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct CaptureTime {
    start: i64,
    frozen_end: Option<i64>,
    frozen: bool,
}

impl SessionDir {
    /// Call once the microphone was heard, with the time of its first frame.
    pub fn mark_capture_started(&self, start: i64) -> io::Result<()> {
        self.write_capture_time(CaptureTime {
            start,
            frozen_end: None,
            frozen: false,
        })
    }

    /// When the capture sources started. Known before any sound has been saved.
    pub fn capture_started(&self) -> io::Result<Option<i64>> {
        Ok(self.capture_time()?.map(|timing| timing.start))
    }

    fn capture_time(&self) -> io::Result<Option<CaptureTime>> {
        let Some(file) = session_fs::open_file(&self.root, CAPTURE_TIME, false)? else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_reader(file.take(1024))?))
    }

    /// Track files are append-only during capture. An empty part after resume
    /// contributes no end time, and a paused part's PCM mtime stays unchanged.
    /// Freeze before orphan repair, which can otherwise change track mtimes.
    pub fn recording_window(&self, freeze: bool) -> io::Result<Option<RecordingWindow>> {
        let Some(mut timing) = self.capture_time()? else {
            return Ok(None);
        };
        let end = if timing.frozen {
            timing.frozen_end
        } else {
            PartStore(self.try_clone()?).last_pcm_write()?
        };
        if freeze && !timing.frozen {
            timing.frozen_end = end;
            timing.frozen = true;
            let start = timing.start;
            self.write_capture_time(timing)?;
            return Ok(window(start, end));
        }
        Ok(window(timing.start, end))
    }

    fn write_capture_time(&self, timing: CaptureTime) -> io::Result<()> {
        if session_fs::open_file(&self.root, CAPTURE_TIME_PENDING, false)?.is_some() {
            self.root.remove_file(CAPTURE_TIME_PENDING)?;
        }
        let mut file = session_fs::create_file(&self.root, CAPTURE_TIME_PENDING)?;
        serde_json::to_writer(&mut file, &timing)?;
        file.sync_all()?;
        drop(file);
        self.root
            .rename(CAPTURE_TIME_PENDING, &self.root, CAPTURE_TIME)?;
        session_fs::sync_dir(&self.root)
    }
}

fn window(start: i64, end: Option<i64>) -> Option<RecordingWindow> {
    end.filter(|&end| start > 0 && end > start)
        .map(|end| RecordingWindow {
            started_at_ms: start,
            ended_at_ms: end,
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Microphone,
    SystemAudio,
}

impl Channel {
    pub(crate) fn filename(self) -> &'static str {
        match self {
            Self::Microphone => "microphone.caf",
            Self::SystemAudio => "systemAudio.caf",
        }
    }

    pub fn speaker(self) -> Speaker {
        match self {
            Self::Microphone => Speaker::Me,
            Self::SystemAudio => Speaker::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Speaker {
    Me,
    Other,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LabeledUtterance<T> {
    pub speaker: Speaker,
    pub utterance: T,
}

/// Labels one identified utterance. If both tracks contain that utterance, the
/// direct system track wins over the microphone copy. Matching transcribed
/// utterances across tracks is the caller's job, not a PCM capture operation.
pub fn label_utterance<T>(
    microphone: Option<T>,
    system_audio: Option<T>,
) -> Option<LabeledUtterance<T>> {
    system_audio
        .map(|utterance| LabeledUtterance {
            speaker: Speaker::Other,
            utterance,
        })
        .or_else(|| {
            microphone.map(|utterance| LabeledUtterance {
                speaker: Speaker::Me,
                utterance,
            })
        })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PartFile {
    pub part: usize,
    pub channel: Channel,
    pub path: PathBuf,
    pub frames: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub struct RecordingArtifacts {
    /// In part order. Each channel is independent; neither track is mixed into the other.
    pub files: Vec<PartFile>,
}

impl RecordingArtifacts {
    /// Read-only snapshot for live captions. A partial write can be retried
    /// on the next poll. Never repair or finalize a recording in progress.
    pub fn open_growing(directory: &Path) -> io::Result<Self> {
        PartStore(SessionDir::open(directory, false)?).scan(false, |_, _| Ok(()))
    }

    pub fn open_finished(directory: &Path) -> io::Result<Self> {
        let store = PartStore(SessionDir::open(directory, false)?);
        if !store.is_finished()? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Recording is not finalized",
            ));
        }
        let artifacts = store.scan(false, |_, _| Ok(()))?;
        artifacts.require_audio()?;
        Ok(artifacts)
    }

    /// Sample offsets on the playback clock. Round to milliseconds only
    /// after accumulating complete parts to avoid drift across short pauses.
    pub fn timeline(&self) -> impl Iterator<Item = (u64, &[PartFile])> {
        self.files
            .chunk_by(|a, b| a.part == b.part)
            .scan(0u64, |cursor, part| {
                let start = *cursor;
                *cursor += part
                    .iter()
                    .map(|file| file.frames)
                    .max()
                    .unwrap_or_default();
                Some((start, part))
            })
    }

    pub fn duration(&self, channel: Channel) -> Duration {
        duration(
            self.files
                .iter()
                .filter(|f| f.channel == channel)
                .map(|f| f.frames)
                .sum(),
        )
    }

    /// Parts are sequential, while the two tracks within each part are concurrent.
    pub fn elapsed(&self) -> Duration {
        duration(self.elapsed_frames())
    }

    pub(crate) fn elapsed_frames(&self) -> u64 {
        self.files
            .chunk_by(|a, b| a.part == b.part)
            .filter_map(|files| files.iter().map(|f| f.frames).max())
            .sum()
    }

    fn require_audio(&self) -> io::Result<()> {
        if self.files.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "No audio was captured",
            ));
        }
        Ok(())
    }
}

pub(crate) fn duration(frames: u64) -> Duration {
    let rate = u64::from(SAMPLE_RATE);
    Duration::from_secs(frames / rate) + Duration::from_nanos(frames % rate * 1_000_000_000 / rate)
}

/// One validated session directory of an owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionCandidate {
    pub session_id: String,
    /// True when the completion marker is present and valid.
    pub finished: bool,
    /// Manifest creation time, the deterministic recovery order key.
    pub created_at: SystemTime,
}

/// The private per-owner sessions directory under the app data directory:
/// `<app_data>/recordings/owners/<owner key>/sessions`. Every directory it
/// creates has mode 0700, every open refuses symlinks, and every entry must
/// be owned by the current user.
pub struct OwnerSessions {
    dir: Dir,
    path: PathBuf,
    manifest: String,
}

impl OwnerSessions {
    /// Opens the owner's sessions directory, creating the tree if needed.
    /// Symlinked components and directories with group or other permission
    /// bits are refused.
    pub fn open(app_data: &Path, owner_key: &str) -> io::Result<Self> {
        check_component(owner_key)?;
        let root = session_fs::open_trusted(app_data)?;
        let recordings = session_fs::ensure_private_dir(&root, RECORDINGS)?;
        let owners = session_fs::ensure_private_dir(&recordings, OWNERS)?;
        let owner = session_fs::ensure_private_dir(&owners, owner_key)?;
        let dir = session_fs::ensure_private_dir(&owner, SESSIONS)?;
        Ok(Self::verified(
            dir,
            app_data
                .join(RECORDINGS)
                .join(OWNERS)
                .join(owner_key)
                .join(SESSIONS),
            owner_key,
        ))
    }

    /// Opens the owner's existing sessions directory without creating it, so
    /// reads never leave a trace under the app data directory.
    pub fn open_existing(app_data: &Path, owner_key: &str) -> io::Result<Self> {
        check_component(owner_key)?;
        let root = session_fs::open_trusted(app_data)?;
        Self::open_existing_at(app_data, root.into_std_file(), owner_key)
    }

    /// Opens beneath a directory held by the caller, without resolving its path again.
    /// The path is used to reject later replacement of the sessions directory.
    pub fn open_existing_at(
        app_data: &Path,
        root: std::fs::File,
        owner_key: &str,
    ) -> io::Result<Self> {
        check_component(owner_key)?;
        let root = Dir::from_std_file(root);
        let recordings = session_fs::open_private_dir(&root, RECORDINGS)?;
        let owners = session_fs::open_private_dir(&recordings, OWNERS)?;
        let owner = session_fs::open_private_dir(&owners, owner_key)?;
        let dir = session_fs::open_private_dir(&owner, SESSIONS)?;
        Ok(Self::verified(
            dir,
            app_data
                .join(RECORDINGS)
                .join(OWNERS)
                .join(owner_key)
                .join(SESSIONS),
            owner_key,
        ))
    }

    fn verified(dir: Dir, path: PathBuf, owner_key: &str) -> Self {
        Self {
            dir,
            path,
            manifest: manifest_bytes(owner_key),
        }
    }

    /// The sessions directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Creates a session directory with its manifest and returns it held
    /// open, so capture writes through verified descriptors instead of
    /// re-walking a path. The name must be a canonical UUID, so a discovered
    /// directory is never a guessed path.
    pub fn create(&self, session_id: &str) -> io::Result<SessionDir> {
        self.verify_held()?;
        if !is_canonical_uuid(session_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Recording sessions are named by canonical UUIDs",
            ));
        }
        // The session leaf is created exclusively: a pre-existing directory is
        // never adopted and stamped with a manifest. Existing sessions are
        // opened deliberately through `open_prepared`.
        session_fs::create_dir(&self.dir, Path::new(session_id))?;
        let dir = session_fs::open_private_dir(&self.dir, session_id)?;
        let mut file = session_fs::create_file(&dir, MANIFEST)?;
        file.write_all(self.manifest.as_bytes())?;
        file.sync_all()?;
        session_fs::sync_dir(&dir)?;
        session_fs::sync_dir(&self.dir)?;
        Ok(SessionDir::from_parts(
            self.path.join(session_id),
            self.dir.try_clone()?,
            dir,
        ))
    }

    /// Opens an already prepared session from the held parent: no symlinks,
    /// privacy and ownership rechecked, and this owner's manifest required.
    /// Returns it held open for capture or recovery.
    pub fn open_prepared(&self, session_id: &str) -> io::Result<SessionDir> {
        self.verify_held()?;
        if !is_canonical_uuid(session_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Recording sessions are named by canonical UUIDs",
            ));
        }
        let dir = session_fs::open_private_dir(&self.dir, session_id)?;
        if !self.manifest_matches(&dir) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Recording session has no manifest of this owner",
            ));
        }
        Ok(SessionDir::from_parts(
            self.path.join(session_id),
            self.dir.try_clone()?,
            dir,
        ))
    }

    /// A held handle whose directory was renamed or substituted on disk is
    /// refused: the descriptors must still match the validated path.
    fn verify_held(&self) -> io::Result<()> {
        #[cfg(unix)]
        {
            use cap_std::fs::MetadataExt as _;
            use std::os::unix::fs::MetadataExt as _;
            let held = self.dir.dir_metadata()?;
            let on_disk = std::fs::symlink_metadata(&self.path)?;
            if (held.dev(), held.ino()) != (on_disk.dev(), on_disk.ino()) {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "Recording sessions directory no longer matches the validated path",
                ));
            }
        }
        Ok(())
    }

    /// Validated sessions of this owner, in directory order. Symlinks, names
    /// that are not canonical UUIDs, and directories without this app's
    /// manifest are not sessions and are ignored.
    pub fn candidates(&self) -> io::Result<Vec<SessionCandidate>> {
        let mut found = Vec::new();
        for entry in self.dir.entries()? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let Some(session_id) = name.to_str().filter(|name| is_canonical_uuid(name)) else {
                continue;
            };
            // Discovery applies the same validation as opening: a candidate
            // that would refuse `open_prepared` is skipped without modification.
            let Ok(dir) = session_fs::open_private_dir(&self.dir, session_id) else {
                continue;
            };
            let Some(created_at) = self.manifest_time(&dir) else {
                continue;
            };
            let finished = read_marker(&dir).unwrap_or(false);
            found.push(SessionCandidate {
                session_id: session_id.to_owned(),
                finished,
                created_at,
            });
        }
        Ok(found)
    }

    /// Removes a session whose complete contents are this app's manifest and
    /// track files with no PCM and a verified header, if present. Any other entry, including a non-empty track,
    /// a foreign file or a damaged track, leaves everything untouched and
    /// returns false, so ambiguous data always survives for recovery.
    pub fn remove_empty_session(&self, session_id: &str) -> io::Result<bool> {
        if !is_canonical_uuid(session_id) {
            return Ok(false);
        }
        let Ok(dir) = session_fs::open_dir(&self.dir, Path::new(session_id)) else {
            return Ok(false);
        };
        if !self.manifest_matches(&dir) {
            return Ok(false);
        }
        let Some((files, parts)) = empty_artifacts(&dir) else {
            return Ok(false);
        };
        for name in &files {
            dir.remove_file(name)?;
        }
        for name in &parts {
            dir.remove_dir(name)?;
        }
        self.dir.remove_dir(session_id)?;
        session_fs::sync_dir(&self.dir)?;
        Ok(true)
    }

    /// Whether a recovery could find anything here. A track that cannot be read counts until a
    /// recovery has set it aside. A session that is kept only because of a foreign file does not.
    pub fn may_have_audio(&self, session_id: &str) -> io::Result<bool> {
        let session = self.open_prepared(session_id)?;
        let root = session.root.try_clone()?;
        for (index, name) in PartStore(session).parts()? {
            let handle;
            let part = if index == 0 {
                &root
            } else {
                handle = session_fs::open_dir(&root, &name)?;
                &handle
            };
            for channel in [Channel::Microphone, Channel::SystemAudio] {
                let name = channel.filename();
                if part.symlink_metadata(name).is_ok() && !empty_track(part, name) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Checks that a missing or existing capture session can be removed without touching
    /// unrecognized files. Capture callers must hold their recording lock through removal.
    pub fn verify_removable(&self, session_id: &str) -> io::Result<()> {
        self.removable_session(session_id).map(|_| ())
    }

    pub fn remove_recording(&self, session_id: &str) -> io::Result<()> {
        let dir = match self.removable_session(session_id) {
            Ok(Some(dir)) => dir,
            Ok(None) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // The delete marker already committed, and a prior cleanup may have
                // unlinked the manifest as its last file before the process stopped.
                self.verify_held()?;
                let empty = session_fs::open_private_dir(&self.dir, session_id)?;
                if empty.entries()?.next().transpose()?.is_some() {
                    return Err(error);
                }
                self.dir.remove_dir(session_id)?;
                return session_fs::sync_dir(&self.dir);
            }
            Err(error) => return Err(error),
        };
        // Keep the manifest until everything else is gone so an interrupted cleanup can retry.
        for entry in dir.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            if name == MANIFEST {
                continue;
            }
            if entry.file_type()?.is_dir() {
                dir.remove_dir_all(&name)?;
            } else {
                dir.remove_file(&name)?;
            }
        }
        dir.remove_file(MANIFEST)?;
        self.dir.remove_dir(session_id)?;
        session_fs::sync_dir(&self.dir)
    }

    fn removable_session(&self, session_id: &str) -> io::Result<Option<Dir>> {
        self.verify_held()?;
        if !is_canonical_uuid(session_id) {
            return Err(io::Error::other("invalid recording session"));
        }
        match self.dir.symlink_metadata(session_id) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        let dir = self.open_prepared(session_id)?.root;
        let invalid = || io::Error::other("unrecognized file in recording session");
        for entry in dir.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or_else(invalid)?;
            if entry.file_type()?.is_dir() && is_part_dir(name) {
                let part = session_fs::open_dir(&dir, Path::new(name))?;
                for track in part.entries()? {
                    let name = track?.file_name();
                    let name = name.to_str().ok_or_else(invalid)?;
                    if !is_recorded_track(name)
                        || session_fs::open_file(&part, name, false)?.is_none()
                    {
                        return Err(invalid());
                    }
                }
            } else if (matches!(
                name,
                MANIFEST | FINISHED | PENDING | CAPTURE_TIME | CAPTURE_TIME_PENDING
            ) || is_recorded_track(name))
                && session_fs::open_file(&dir, name, false)?.is_some()
            {
                continue;
            } else {
                return Err(invalid());
            }
        }
        Ok(Some(dir))
    }

    fn manifest_matches(&self, dir: &Dir) -> bool {
        session_fs::open_file(dir, MANIFEST, false)
            .ok()
            .flatten()
            .and_then(|file| read_exact_string(&file))
            .is_some_and(|contents| contents == self.manifest)
    }

    fn manifest_time(&self, dir: &Dir) -> Option<SystemTime> {
        let file = session_fs::open_file(dir, MANIFEST, false).ok()??;
        let contents = read_exact_string(&file)?;
        if contents != self.manifest {
            return None;
        }
        let metadata = file.metadata().ok()?;
        let raw = match metadata.created() {
            Ok(created) => created,
            Err(_) => metadata.modified().ok()?,
        };
        // Project to the standard clock: recovery only compares moments.
        let since_epoch = raw
            .duration_since(cap_std::time::SystemClock::UNIX_EPOCH)
            .unwrap_or_default();
        Some(std::time::SystemTime::UNIX_EPOCH + since_epoch)
    }
}

fn read_exact_string(file: &File) -> Option<String> {
    let mut contents = String::new();
    file.take(1024).read_to_string(&mut contents).ok()?;
    Some(contents)
}

fn manifest_bytes(owner_key: &str) -> String {
    format!("{{\"formatVersion\":{MANIFEST_VERSION},\"owner\":\"{owner_key}\"}}")
}

fn check_component(name: &str) -> io::Result<()> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Recording owner keys and session names are plain directory names",
        ));
    }
    Ok(())
}

/// A canonical UUID is the lowercase hyphenated 8-4-4-4-12 form.
fn is_canonical_uuid(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 36
        && [8, 13, 18, 23].iter().all(|&at| bytes[at] == b'-')
        && bytes.iter().enumerate().all(|(at, byte)| {
            [8, 13, 18, 23].contains(&at) || matches!(byte, b'0'..=b'9' | b'a'..=b'f')
        })
}

pub(crate) fn is_part_dir(name: &str) -> bool {
    name.strip_prefix(PART_PREFIX)
        .and_then(|index| index.parse::<usize>().ok())
        .is_some_and(|index| index > 0 && name == format!("{PART_PREFIX}{index}"))
}

fn is_track_name(name: &str) -> bool {
    name == Channel::Microphone.filename() || name == Channel::SystemAudio.filename()
}

fn is_recorded_track(name: &str) -> bool {
    is_track_name(name)
        || name.split_once(".damaged").is_some_and(|(track, attempt)| {
            is_track_name(track)
                && (attempt.is_empty()
                    || (2..=DAMAGED_ATTEMPTS).any(|n| attempt == format!("-{n}")))
        })
}

/// The verified-empty contents of a session directory: the manifest and
/// track files with no PCM and a verified header, if present, including those in part directories, plus the
/// then-empty part directories. Any other entry makes the whole session
/// non-removable.
fn empty_artifacts(dir: &Dir) -> Option<(Vec<String>, Vec<String>)> {
    let mut files = Vec::new();
    let mut parts = Vec::new();
    for entry in dir.entries().ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(file_type) = entry.file_type() else {
            return None;
        };
        if file_type.is_dir() {
            if !is_part_dir(&name) {
                return None;
            }
            let part = dir.open_dir(Path::new(&name)).ok()?;
            for sub in part.entries().ok()? {
                let sub = sub.ok()?;
                let sub_name = sub.file_name().to_string_lossy().into_owned();
                let Ok(sub_type) = sub.file_type() else {
                    return None;
                };
                if sub_type.is_dir() || !is_track_name(&sub_name) {
                    return None;
                }
                if !empty_track(&part, &sub_name) {
                    return None;
                }
                files.push(format!("{name}/{sub_name}"));
            }
            parts.push(name);
        } else if matches!(
            name.as_str(),
            MANIFEST | CAPTURE_TIME | CAPTURE_TIME_PENDING
        ) {
            session_fs::open_file(dir, &name, false).ok()??;
            files.push(name);
        } else if is_track_name(&name) {
            if !empty_track(dir, &name) {
                return None;
            }
            files.push(name);
        } else {
            return None;
        }
    }
    Some((files, parts))
}

fn empty_track(dir: &Dir, name: &str) -> bool {
    session_fs::open_file(dir, name, false)
        .ok()
        .flatten()
        .is_some_and(|file| caf::is_empty(&file).unwrap_or(false))
}

/// Reads the completion marker: true only for the exact completion bytes.
/// A missing or unreadable marker leaves the session unfinished.
fn read_marker(dir: &Dir) -> io::Result<bool> {
    let Some(file) = session_fs::open_file(dir, FINISHED, false)? else {
        return Ok(false);
    };
    let mut bytes = Vec::with_capacity(COMPLETION.len() + 1);
    (&file)
        .take((COMPLETION.len() + 1) as u64)
        .read_to_end(&mut bytes)?;
    Ok(bytes == COMPLETION)
}

pub(crate) struct PartStore(pub(crate) SessionDir);

impl PartStore {
    /// Starts capture in a prepared, held session directory. Finalized
    /// artifacts refuse capture: a session with a completion marker is never
    /// reopened for writing.
    pub(crate) fn create(directory: &SessionDir) -> io::Result<Self> {
        if read_marker(&directory.root)? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Recording is already finalized",
            ));
        }
        Ok(Self(directory.try_clone()?))
    }

    pub(crate) fn recover(directory: &SessionDir) -> io::Result<(Self, RecordingArtifacts)> {
        let store = Self(directory.try_clone()?);
        if store.is_finished()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Recording is already finalized",
            ));
        }
        let artifacts = store.scan(true, |_, _| Ok(()))?;
        Ok((store, artifacts))
    }

    pub(crate) fn is_finished(&self) -> io::Result<bool> {
        let Some(file) = session_fs::open_file(&self.0.root, FINISHED, false)? else {
            return Ok(false);
        };
        let mut bytes = Vec::with_capacity(COMPLETION.len() + 1);
        file.take((COMPLETION.len() + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes != COMPLETION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid recording completion marker",
            ));
        }
        Ok(true)
    }

    pub(crate) fn parts(&self) -> io::Result<Vec<(usize, PathBuf)>> {
        let mut parts = vec![(0, PathBuf::new())];
        for entry in self.0.root.entries()? {
            let name = entry?.file_name();
            if let Some(index) = name
                .to_str()
                .and_then(|s| s.strip_prefix(PART_PREFIX))
                .and_then(|s| s.parse::<usize>().ok())
                && index > 0
                && name == format!("{PART_PREFIX}{index}").as_str()
            {
                parts.push((index, name.into()));
            }
        }
        parts.sort_unstable_by_key(|(index, _)| *index);
        Ok(parts)
    }

    fn last_pcm_write(&self) -> io::Result<Option<i64>> {
        let root = &self.0.root;
        let mut last = None;
        for (index, name) in self.parts()? {
            let handle;
            let part = if index == 0 {
                root
            } else {
                handle = session_fs::open_dir(root, &name)?;
                &handle
            };
            for channel in [Channel::Microphone, Channel::SystemAudio] {
                let Some(file) = session_fs::open_file(part, channel.filename(), false)? else {
                    continue;
                };
                match caf::frames(&file, false) {
                    Ok(0) => continue,
                    Ok(_) => {}
                    // A damaged part may have contained later audio. Do not
                    // use an earlier part as a trusted end in that case.
                    Err(_) => return Ok(None),
                }
                let ms = file
                    .metadata()?
                    .modified()?
                    .duration_since(cap_std::time::SystemClock::UNIX_EPOCH)
                    .ok()
                    .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok());
                last = last.max(ms);
            }
        }
        Ok(last)
    }

    pub(crate) fn new_part(&self) -> io::Result<Part> {
        let root = &self.0.root;
        let parts = self.parts()?;
        let root_unused = parts.len() == 1
            && session_fs::open_file(root, Channel::Microphone.filename(), false)?.is_none()
            && session_fs::open_file(root, Channel::SystemAudio.filename(), false)?.is_none();
        let dir;
        let directory = if root_unused {
            root
        } else {
            let index = parts
                .last()
                .unwrap()
                .0
                .checked_add(1)
                .ok_or_else(|| io::Error::other("Too many recording parts"))?;
            let next = PathBuf::from(format!("{PART_PREFIX}{index}"));
            session_fs::create_dir(root, &next)?;
            dir = session_fs::open_dir(root, &next)?;
            &dir
        };
        Ok(Part {
            microphone: Track::create(directory, Channel::Microphone)?,
            sound_until: 0,
            mic_time: None,
            system_audio: None,
            directory: directory.try_clone()?,
        })
    }

    fn scan(
        &self,
        repair: bool,
        mut sync: impl FnMut(SyncPoint, SyncHandle<'_>) -> io::Result<()>,
    ) -> io::Result<RecordingArtifacts> {
        let root = &self.0.root;
        let mut files = Vec::new();
        for (part, name) in self.parts()? {
            let handle;
            let directory = if part == 0 {
                root
            } else {
                handle = session_fs::open_dir(root, &name)?;
                &handle
            };
            for channel in [Channel::Microphone, Channel::SystemAudio] {
                let Some(file) = session_fs::open_file(directory, channel.filename(), repair)?
                else {
                    continue;
                };
                let frames = match caf::frames(&file, repair) {
                    Ok(frames) => frames,
                    Err(error) if repair && error.kind() == io::ErrorKind::InvalidData => {
                        set_track_aside(directory, channel.filename())?;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                if repair && frames == 0 {
                    // Positively verified empty: the header may go, so a
                    // recovery pass can remove the file as an empty artifact.
                    file.set_len(0)?;
                    file.sync_all()?;
                }
                if frames > 0 {
                    sync(SyncPoint::Audio, SyncHandle::File(&file))?;
                    files.push(PartFile {
                        part,
                        channel,
                        frames,
                        path: self.0.path.join(&name).join(channel.filename()),
                    });
                }
            }
            if part != 0 {
                sync(SyncPoint::Part, SyncHandle::Dir(directory))?;
            }
        }
        Ok(RecordingArtifacts { files })
    }

    pub(crate) fn finish(&self) -> io::Result<RecordingArtifacts> {
        self.finish_with(|_, handle| handle.sync())
    }

    fn finish_with(
        &self,
        mut sync: impl FnMut(SyncPoint, SyncHandle<'_>) -> io::Result<()>,
    ) -> io::Result<RecordingArtifacts> {
        let root = &self.0.root;
        let artifacts = self.scan(false, &mut sync)?;
        artifacts.require_audio()?;
        sync(SyncPoint::Session, SyncHandle::Dir(root))?;
        sync(SyncPoint::Parent, SyncHandle::Dir(&self.0.parent))?;
        if session_fs::open_file(root, PENDING, false)?.is_some() {
            root.remove_file(PENDING)?;
        }
        let mut marker = session_fs::create_file(root, PENDING)?;
        marker.write_all(COMPLETION)?;
        sync(SyncPoint::Marker, SyncHandle::File(&marker))?;
        drop(marker);
        root.rename(PENDING, root, FINISHED)?;
        if let Err(error) = sync(SyncPoint::Published, SyncHandle::Dir(root)) {
            // Do not acknowledge completion if the rename cannot be made durable.
            let _ = root.remove_file(FINISHED);
            let _ = session_fs::sync_dir(root);
            return Err(error);
        }
        Ok(artifacts)
    }
}

/// Moves an undecodable app-written track beside its old name, so strict
/// scans ignore it while its bytes stay on disk for inspection.
fn set_track_aside(directory: &Dir, name: &str) -> io::Result<()> {
    for attempt in 1..=DAMAGED_ATTEMPTS {
        let damaged = if attempt == 1 {
            format!("{name}.damaged")
        } else {
            format!("{name}.damaged-{attempt}")
        };
        if directory.symlink_metadata(Path::new(&damaged)).is_err() {
            return directory.rename(Path::new(name), directory, Path::new(&damaged));
        }
    }
    Err(io::Error::other("Too many damaged recording tracks"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncPoint {
    Audio,
    Part,
    Session,
    Parent,
    Marker,
    Published,
}

enum SyncHandle<'a> {
    File(&'a File),
    Dir(&'a Dir),
}

impl SyncHandle<'_> {
    fn sync(self) -> io::Result<()> {
        match self {
            Self::File(file) => file.sync_all(),
            Self::Dir(dir) => session_fs::sync_dir(dir),
        }
    }
}

/// Ten seconds of digital silence. A muted headset or a closed MacBook delivers nothing else.
const SILENT_MICROPHONE: u64 = 10 * SAMPLE_RATE as u64;

pub(crate) struct Part {
    directory: Dir,
    microphone: Track,
    /// Where the microphone's last packet ended that was not digital silence.
    sound_until: u64,
    /// Capture time and file position of the latest microphone buffer.
    mic_time: Option<(Duration, u64)>,
    /// Created with the first sound. A recording nobody else is heard in keeps one track.
    system_audio: Option<Track>,
}

impl Part {
    pub(crate) fn write(&mut self, packet: PcmPacket) -> io::Result<()> {
        // Asked before it is saved, because 16 bits round a quiet room to zero as well.
        let silent = packet.is_silent();
        self.microphone.write(packet)?;
        if !silent {
            self.sound_until = self.microphone.frames;
        }
        Ok(())
    }

    /// Every microphone has a part of its own, so a pause or another microphone starts this again.
    pub(crate) fn microphone_silent(&self) -> bool {
        self.microphone.frames - self.sound_until >= SILENT_MICROPHONE
    }

    pub(crate) fn anchor_microphone(&mut self, time: Option<Duration>) {
        self.mic_time = time.map(|t| (t, self.microphone.frames));
    }

    /// Anchor new stretches to the same host clock, even if the tap
    /// worker handed them over several microphone buffers late.
    fn system_start(&self, captured: Option<Duration>, fallback: u64) -> u64 {
        let Some(((mic, frame), tap)) = self.mic_time.zip(captured) else {
            return fallback;
        };
        // Bound the correction to the native queue capacity. A bad time
        // must not create a large sparse file.
        let delta = mic.abs_diff(tap);
        if delta > Duration::from_secs(5) {
            return fallback;
        }
        let offset =
            (delta.as_nanos() as u64 * u64::from(SAMPLE_RATE) + 500_000_000) / 1_000_000_000;
        if tap < mic {
            frame.saturating_sub(offset)
        } else {
            frame.saturating_add(offset)
        }
    }

    /// Add system audio, filling gaps with silence.
    pub(crate) fn join(&mut self, stretches: Vec<Stretch>) -> io::Result<()> {
        // The part begins with the microphone's first frame. Anything earlier has no place in it.
        if self.microphone.frames == 0 {
            return Ok(());
        }
        let joined = self.write_system_audio(stretches);
        if joined.is_err()
            && let Some(track) = &mut self.system_audio
        {
            // Half a sample left by a failed write would make the whole recording unreadable.
            caf::resize(&mut track.file, track.frames)?;
        }
        joined
    }

    fn write_system_audio(&mut self, stretches: Vec<Stretch>) -> io::Result<()> {
        let mut left = stretches.iter().map(Stretch::frames).sum::<u64>();
        for stretch in stretches {
            let start = self.system_start(
                stretch.captured,
                self.microphone.frames.saturating_sub(left),
            );
            left -= stretch.frames();
            let track = match &mut self.system_audio {
                Some(track) => {
                    if stretch.gap {
                        track.line_up(start)?;
                    }
                    track
                }
                None if stretch.is_silent() => continue,
                None => {
                    let mut track = Track::create(&self.directory, Channel::SystemAudio)?;
                    track.line_up(start)?;
                    self.system_audio.insert(track)
                }
            };
            for packet in stretch.packets {
                track.write(packet)?;
            }
        }
        Ok(())
    }

    pub(crate) fn frames(&self) -> u64 {
        self.microphone
            .frames
            .max(self.system_audio.as_ref().map_or(0, |track| track.frames))
    }

    pub(crate) fn close(self) -> io::Result<()> {
        let mic = self.microphone.file.sync_all();
        let system = self
            .system_audio
            .map_or(Ok(()), |track| track.file.sync_all());
        mic.and(system)
    }
}

struct Track {
    file: File,
    normalizer: Normalizer,
    frames: u64,
}

impl Track {
    fn create(directory: &Dir, channel: Channel) -> io::Result<Self> {
        Ok(Self {
            file: caf::initialize(session_fs::create_file(directory, channel.filename())?)?,
            normalizer: Normalizer::default(),
            frames: 0,
        })
    }

    fn write(&mut self, packet: PcmPacket) -> io::Result<()> {
        let samples = self.normalizer.convert(packet)?;
        caf::write(&mut self.file, &samples)?;
        self.frames += samples.len() as u64;
        Ok(())
    }

    /// Continues at `start`. What follows may come from another device with its own sample rate.
    fn line_up(&mut self, start: u64) -> io::Result<()> {
        self.normalizer = Normalizer::default();
        if start > self.frames {
            caf::resize(&mut self.file, start)?;
            self.frames = start;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn damaged_later_part_never_turns_an_earlier_end_into_a_trusted_window() {
        let parent = tempdir().unwrap();
        let directory = prepared(parent.path(), "00000000-0000-4000-8000-000000000001");
        directory.mark_capture_started(1).unwrap();
        let store = PartStore::create(&directory).unwrap();
        let mut first = store.new_part().unwrap();
        first.write(packet(160)).unwrap();
        first.close().unwrap();
        assert!(directory.recording_window(false).unwrap().is_some());
        let second = store.new_part().unwrap();
        second.close().unwrap();
        let damaged = directory.path().join("part-1/microphone.caf");
        fs::write(&damaged, b"damaged").unwrap();
        assert_eq!(directory.recording_window(true).unwrap(), None);
        // A later recovery may quarantine the damaged track. Its absence does
        // not make the earlier track trustworthy for calendar matching.
        fs::remove_file(damaged).unwrap();
        assert_eq!(directory.recording_window(false).unwrap(), None);
    }

    #[test]
    fn completion_requires_every_sync_before_and_after_marker_rename() {
        use SyncPoint::*;
        let order = [Audio, Audio, Part, Session, Parent, Marker, Published];
        let parent = tempdir().unwrap();
        for fail_at in 0..=order.len() {
            let session_id = format!("00000000-0000-4000-8000-{fail_at:012}");
            let path = prepared(parent.path(), &session_id);
            let store = PartStore::create(&path).unwrap();
            for _ in 0..2 {
                let mut part = store.new_part().unwrap();
                part.write(packet(1)).unwrap();
                // Exercise completion after a crash without going through Part::close.
                drop(part);
            }
            let mut points = Vec::new();
            let result = store.finish_with(|point, handle| {
                assert_eq!(store.is_finished().unwrap(), point == Published);
                points.push(point);
                if points.len() - 1 == fail_at {
                    return Err(io::Error::other("Injected sync failure"));
                }
                handle.sync()
            });
            if fail_at == order.len() {
                assert_eq!(points, order);
                assert_eq!(
                    RecordingArtifacts::open_finished(path.path()).unwrap(),
                    result.unwrap()
                );
            } else {
                assert_eq!(points, order[..=fail_at]);
                assert!(result.is_err());
                assert!(!store.is_finished().unwrap());
                let (recovered, _) = PartStore::recover(&path).unwrap();
                assert_eq!(recovered.finish().unwrap().files.len(), 2);
            }
        }
    }

    /// Prepares a manifest-bearing session via the owner's held directory.
    fn prepared(parent: &Path, session_id: &str) -> SessionDir {
        let sessions = OwnerSessions::open(parent, "tests").unwrap();
        sessions.create(session_id).unwrap()
    }

    fn packet(samples: usize) -> PcmPacket {
        PcmPacket {
            sample_rate: SAMPLE_RATE,
            channels: 1,
            samples: vec![0.25; samples],
        }
    }

    fn stretch(gap: bool, packet: PcmPacket) -> Stretch {
        Stretch {
            gap,
            packets: vec![packet],
            captured: None,
        }
    }

    /// The system track as (silent frames before the sound, frames of sound, silent frames after).
    fn heard(path: &Path) -> (usize, usize, usize) {
        let bytes = fs::read(path.join("systemAudio.caf")).unwrap();
        let samples = bytes[68..].as_chunks::<2>().0;
        let silent = |sample: &&[u8; 2]| **sample == [0, 0];
        let before = samples.iter().take_while(silent).count();
        let after = samples.iter().rev().take_while(silent).count();
        (before, samples.len() - before - after, after)
    }

    #[test]
    fn tap_time_is_relative_to_this_part_and_invalid_clocks_use_the_queue_length() {
        let parent = tempdir().unwrap();
        let path = prepared(parent.path(), "00000000-0000-4000-8000-000000000001");
        let store = PartStore::create(&path).unwrap();
        let mut part = store.new_part().unwrap();
        part.write(packet(1280)).unwrap();
        part.anchor_microphone(Some(Duration::from_millis(10_080)));
        part.write(packet(320)).unwrap();
        let mut tap = stretch(true, packet(320));
        tap.captured = Some(Duration::from_millis(10_060));
        part.join(vec![tap]).unwrap();
        assert_eq!(heard(path.path()), (960, 320, 0));
        part.close().unwrap();

        let mut part = store.new_part().unwrap();
        part.anchor_microphone(Some(Duration::from_millis(17_000)));
        part.write(packet(1600)).unwrap();
        let mut tap = stretch(true, packet(320));
        tap.captured = Some(Duration::from_secs(60_000));
        part.join(vec![tap]).unwrap();
        assert_eq!(heard(&path.path().join("part-1")), (1280, 320, 0));
    }

    #[test]
    fn system_audio_that_joins_late_starts_where_the_microphone_is() {
        let parent = tempdir().unwrap();
        let path = prepared(parent.path(), "00000000-0000-4000-8000-000000000001");
        let store = PartStore::create(&path).unwrap();
        let mut part = store.new_part().unwrap();
        // A second of microphone, then 100 ms of system audio at the device's own rate.
        part.write(packet(16_000)).unwrap();
        let native = PcmPacket {
            sample_rate: 48_000,
            channels: 2,
            samples: vec![0.25; 9_600],
        };
        part.join(vec![stretch(true, native)]).unwrap();
        assert_eq!(heard(path.path()), (14_400, 1_600, 0));
        // What follows continues it, whatever the microphone did in the meantime.
        part.write(packet(3_000)).unwrap();
        let native = PcmPacket {
            sample_rate: 48_000,
            channels: 2,
            samples: vec![0.25; 9_600],
        };
        part.join(vec![stretch(false, native)]).unwrap();
        assert_eq!(heard(path.path()), (14_400, 3_200, 0));
        part.close().unwrap();
        let artifacts = store.finish().unwrap();
        assert_eq!(artifacts.elapsed_frames(), 19_000);
    }

    #[test]
    fn system_audio_lines_up_again_after_every_gap_even_from_another_device() {
        let parent = tempdir().unwrap();
        let path = prepared(parent.path(), "00000000-0000-4000-8000-000000000001");
        let store = PartStore::create(&path).unwrap();
        let mut part = store.new_part().unwrap();
        part.write(packet(1_600)).unwrap();
        part.join(vec![stretch(true, packet(1_600))]).unwrap();
        part.write(packet(8_000)).unwrap();
        // Two stretches were waiting: the first is older by the length of the second.
        let headset = PcmPacket {
            sample_rate: 24_000,
            channels: 1,
            samples: vec![0.25; 2_400],
        };
        part.join(vec![
            stretch(true, headset.clone()),
            stretch(false, headset),
        ])
        .unwrap();
        let bytes = fs::read(path.path().join("systemAudio.caf")).unwrap();
        let samples = bytes[68..].as_chunks::<2>().0;
        assert_eq!(samples.len(), 9_600);
        assert!(samples[..1_600].iter().all(|sample| *sample != [0, 0]));
        assert!(samples[1_600..6_400].iter().all(|sample| *sample == [0, 0]));
        assert!(samples[6_400..].iter().all(|sample| *sample != [0, 0]));
        part.close().unwrap();
        assert_eq!(store.finish().unwrap().files.len(), 2);
    }

    #[test]
    fn silence_alone_and_audio_from_before_the_microphone_leave_no_system_track() {
        let parent = tempdir().unwrap();
        let path = prepared(parent.path(), "00000000-0000-4000-8000-000000000001");
        let store = PartStore::create(&path).unwrap();
        let mut part = store.new_part().unwrap();
        part.join(vec![stretch(true, packet(1_600))]).unwrap();
        part.write(packet(1_600)).unwrap();
        let mut silence = packet(1_600);
        silence.samples.fill(0.0);
        part.join(vec![stretch(true, silence)]).unwrap();
        part.close().unwrap();
        let artifacts = store.finish().unwrap();
        assert_eq!(artifacts.files.len(), 1);
        assert!(!path.path().join("systemAudio.caf").exists());
    }

    fn manifest_for(owner: &str) -> String {
        format!("{{\"formatVersion\":1,\"owner\":\"{owner}\"}}")
    }

    #[cfg(unix)]
    #[test]
    fn owner_sessions_creates_a_private_tree_and_refuses_substitution() {
        use std::os::unix::fs::MetadataExt as _;

        let app_data = tempdir().unwrap();
        let sessions = OwnerSessions::open(app_data.path(), "0123abcdef").unwrap();
        let euid = unsafe { libc::geteuid() };
        let mut path = app_data.path().to_path_buf();
        for component in ["recordings", "owners", "0123abcdef", "sessions"] {
            path.push(component);
            let metadata = fs::metadata(&path).unwrap();
            assert_eq!(metadata.mode() & 0o777, 0o700, "mode of {path:?}");
            assert_eq!(metadata.uid(), euid, "owner of {path:?}");
        }
        assert_eq!(sessions.path(), path);

        let outside = tempdir().unwrap();
        let substituted = tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), substituted.path().join("recordings")).unwrap();
        assert!(OwnerSessions::open(substituted.path(), "0123abcdef").is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn discovery_only_counts_owned_manifest_sessions() {
        let app_data = tempdir().unwrap();
        let sessions = OwnerSessions::open(app_data.path(), "key-a").unwrap();
        let first = "00000000-0000-4000-8000-000000000001";
        sessions.create(first).unwrap();

        let stray = sessions.path().join("notes");
        fs::create_dir(&stray).unwrap();
        fs::write(stray.join("session.json"), manifest_for("key-a")).unwrap();
        fs::create_dir(sessions.path().join("00000000-0000-4000-8000-000000000002")).unwrap();
        let foreign = sessions.path().join("00000000-0000-4000-8000-000000000003");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("session.json"), manifest_for("key-b")).unwrap();

        let candidates = sessions.candidates().unwrap();
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.session_id.as_str())
                .collect::<Vec<_>>(),
            [first]
        );
        assert!(!candidates[0].finished);
    }

    #[test]
    fn cleanup_removes_only_verified_empty_sessions() {
        let app_data = tempdir().unwrap();
        let sessions = OwnerSessions::open(app_data.path(), "key-a").unwrap();
        let empty = "00000000-0000-4000-8000-000000000001";
        sessions.create(empty).unwrap();
        fs::write(sessions.path().join(empty).join("microphone.caf"), b"").unwrap();
        let part = sessions.path().join(empty).join("part-1");
        fs::create_dir(&part).unwrap();
        let part = sessions
            .dir
            .open_dir(Path::new(&format!("{empty}/part-1")))
            .unwrap();
        caf::initialize(session_fs::create_file(&part, "systemAudio.caf").unwrap()).unwrap();
        assert!(sessions.remove_empty_session(empty).unwrap());
        assert!(!sessions.path().join(empty).exists());

        let with_notes = "00000000-0000-4000-8000-000000000002";
        sessions.create(with_notes).unwrap();
        fs::write(
            sessions.path().join(with_notes).join("notes.txt"),
            "evidence",
        )
        .unwrap();
        assert!(!sessions.remove_empty_session(with_notes).unwrap());
        assert!(sessions.path().join(with_notes).join("notes.txt").is_file());
        assert!(
            sessions
                .path()
                .join(with_notes)
                .join("session.json")
                .is_file()
        );

        let with_audio = "00000000-0000-4000-8000-000000000003";
        sessions.create(with_audio).unwrap();
        fs::write(
            sessions.path().join(with_audio).join("microphone.caf"),
            b"payload",
        )
        .unwrap();
        assert!(!sessions.remove_empty_session(with_audio).unwrap());
        assert_eq!(
            fs::read(sessions.path().join(with_audio).join("microphone.caf")).unwrap(),
            b"payload"
        );
    }

    #[test]
    fn a_start_that_heard_nothing_leaves_a_session_that_is_removed() {
        let app_data = tempdir().unwrap();
        let sessions = OwnerSessions::open(app_data.path(), "key-a").unwrap();
        let id = "00000000-0000-4000-8000-000000000001";
        // What a hung start left on a real Mac: the start time and two tracks of 68 bytes.
        let session = sessions.create(id).unwrap();
        for channel in [Channel::Microphone, Channel::SystemAudio] {
            caf::initialize(session_fs::create_file(&session.root, channel.filename()).unwrap())
                .unwrap();
        }
        session.mark_capture_started(1).unwrap();
        assert!(!sessions.may_have_audio(id).unwrap());
        assert!(sessions.remove_empty_session(id).unwrap());
        assert!(!session.path().exists());
    }

    #[test]
    fn a_foreign_file_keeps_a_session_but_is_not_audio() {
        let app_data = tempdir().unwrap();
        let sessions = OwnerSessions::open(app_data.path(), "key-a").unwrap();
        let id = "00000000-0000-4000-8000-000000000001";
        let session = sessions.create(id).unwrap();
        let store = PartStore::create(&session).unwrap();
        store.new_part().unwrap().close().unwrap();
        fs::write(session.path().join(".DS_Store"), b"Finder was here").unwrap();
        assert!(!sessions.remove_empty_session(id).unwrap());
        assert!(!sessions.may_have_audio(id).unwrap());

        let mut part = store.new_part().unwrap();
        part.write(packet(16)).unwrap();
        part.close().unwrap();
        assert!(sessions.may_have_audio(id).unwrap());

        // Unreadable audio is worth one recovery, which sets it aside.
        fs::write(session.path().join("part-1/microphone.caf"), [0x11; 100]).unwrap();
        assert!(sessions.may_have_audio(id).unwrap());
        PartStore::recover(&session).unwrap();
        assert!(!sessions.may_have_audio(id).unwrap());
    }

    #[test]
    fn repair_sets_a_corrupt_track_aside_and_keeps_its_bytes() {
        let parent = tempdir().unwrap();
        let path = prepared(parent.path(), "00000000-0000-4000-8000-000000000001");
        let store = PartStore::create(&path).unwrap();
        let mut part = store.new_part().unwrap();
        part.write(packet(2)).unwrap();
        part.join(vec![stretch(true, packet(1))]).unwrap();
        part.close().unwrap();
        drop(store);

        let corrupt = vec![0x11; 100];
        fs::write(path.path().join("systemAudio.caf"), &corrupt).unwrap();
        let (store, _) = PartStore::recover(&path).unwrap();
        let artifacts = store.finish().unwrap();
        assert_eq!(artifacts.files.len(), 1);
        assert_eq!(artifacts.files[0].channel, Channel::Microphone);
        assert!(!path.path().join("systemAudio.caf").exists());
        assert_eq!(
            fs::read(path.path().join("systemAudio.caf.damaged")).unwrap(),
            corrupt
        );
        assert!(path.path().join("finished").is_file());
    }

    #[test]
    fn start_refuses_finished_artifacts() {
        let parent = tempdir().unwrap();
        let path = prepared(parent.path(), "00000000-0000-4000-8000-000000000002");
        fs::write(path.path().join("finished"), COMPLETION).unwrap();
        let error = PartStore::create(&path)
            .err()
            .expect("Finished artifacts refuse capture");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn creating_a_session_never_adopts_a_preexisting_directory() {
        let parent = tempdir().unwrap();
        let sessions = OwnerSessions::open(parent.path(), "tests").unwrap();
        let session_id = "00000000-0000-4000-8000-000000000001";
        // A pre-existing private UUID directory without a manifest, as an
        // interrupted run or another process might leave behind.
        let dir = sessions.path().join(session_id);
        fs::create_dir(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let error = sessions
            .create(session_id)
            .err()
            .expect("A pre-existing directory is never adopted and stamped");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(
            !dir.join("session.json").exists(),
            "no manifest is stamped onto the adopted directory"
        );

        // Creating the same session again stays refused, and no manifest
        // appears either way.
        let error = sessions
            .create(session_id)
            .err()
            .expect("An existing session leaf is never adopted");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(!dir.join("session.json").exists());
    }

    #[test]
    fn discovery_applies_the_same_validation_as_opening() {
        let parent = tempdir().unwrap();
        let sessions = OwnerSessions::open(parent.path(), "tests").unwrap();
        // The oldest candidate is not private, so opening it would refuse:
        // discovery must skip it without modifying anything.
        let foreign = sessions.path().join("00000000-0000-4000-8000-000000000001");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("session.json"), manifest_for("tests")).unwrap();
        sessions
            .create("00000000-0000-4000-8000-000000000002")
            .unwrap();

        let candidates = sessions.candidates().unwrap();
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.session_id.as_str())
                .collect::<Vec<_>>(),
            ["00000000-0000-4000-8000-000000000002"]
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let mode = fs::metadata(&foreign).unwrap().mode() & 0o777;
            assert_eq!(mode, 0o755, "the skipped candidate stays untouched");
        }
        assert!(foreign.join("session.json").is_file());
        assert!(
            sessions
                .open_prepared("00000000-0000-4000-8000-000000000001")
                .is_err()
        );
    }

    #[test]
    fn an_open_prepared_session_refuses_a_renamed_parent() {
        let parent = tempdir().unwrap();
        let sessions = OwnerSessions::open(parent.path(), "tests").unwrap();
        let session_id = "00000000-0000-4000-8000-000000000003";
        let path = sessions.create(session_id).unwrap();
        let renamed = parent.path().join("renamed");
        fs::rename(sessions.path(), &renamed).unwrap();
        let error = sessions
            .open_prepared(session_id)
            .err()
            .expect("A renamed parent refuses to open a prepared session");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let error = sessions
            .create(session_id)
            .err()
            .expect("A renamed parent refuses to create a session");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        drop(path);
        assert!(renamed.join(session_id).is_dir(), "nothing was recreated");
    }
}
