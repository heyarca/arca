use arca_audio::{
    OwnerSessions, SAMPLE_RATE,
    playback::{CHUNK_BYTES, Layout, Playback},
};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Path, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use rustix::fs::{self, FileType, Mode, OFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::{self, BufReader, Read},
    ops::Range,
    path::{Component, Path as FsPath, PathBuf},
    sync::Arc,
};
use tokio::{
    sync::{Mutex, oneshot},
    task::spawn_blocking,
};
use uuid::Uuid;

const CACHED_WAVEFORMS: usize = 8;
const ACCOUNT_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const LOCAL_FILE: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

struct Media {
    account: PathBuf,
    // One scan at a time per account and a small memory-only cache. No PCM is
    // kept in the cache, and every request reopens/verifies its source first.
    cache: Arc<Mutex<VecDeque<Waveform>>>,
}

struct Waveform {
    id: Uuid,
    layout: Layout,
    peaks: Vec<f32>,
}

pub(crate) fn router(account: &FsPath) -> Router {
    Router::new()
        .route("/v3/meetings/{id}/audio", get(metadata))
        .route("/v3/meetings/{id}/audio.wav", get(wav))
        .layer(axum::middleware::map_response(
            |mut response: Response| async move {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, "private, no-store".parse().unwrap());
                response
                    .headers_mut()
                    .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
                response
            },
        ))
        .with_state(Arc::new(Media {
            account: account.to_owned(),
            cache: Default::default(),
        }))
}

#[derive(Clone, Copy, Debug)]
struct MediaError(StatusCode);

impl IntoResponse for MediaError {
    fn into_response(self) -> Response {
        let (code, message) = match self.0 {
            StatusCode::NOT_FOUND => ("notFound", "No local meeting audio"),
            _ => ("internal", "Could not read local meeting audio"),
        };
        (
            self.0,
            Json(serde_json::json!({"code": code, "message": message})),
        )
            .into_response()
    }
}

const UNKNOWN: MediaError = MediaError(StatusCode::NOT_FOUND);
const UNREADABLE: MediaError = MediaError(StatusCode::INTERNAL_SERVER_ERROR);

type MediaResult<T> = Result<T, MediaError>;

fn parse_id(input: &str) -> MediaResult<Uuid> {
    let id = Uuid::parse_str(input).map_err(|_| UNKNOWN)?;
    if id.hyphenated().to_string() != input {
        return Err(UNKNOWN);
    }
    Ok(id)
}

fn effective_uid() -> libc::uid_t {
    // geteuid takes no pointers and cannot fail.
    unsafe { libc::geteuid() }
}

pub(super) fn account_dir(path: &FsPath) -> io::Result<File> {
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut directory = fs::open("/", ACCOUNT_DIR, Mode::empty())?;
    for component in components {
        let Component::Normal(component) = component else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        directory = fs::openat(&directory, component, ACCOUNT_DIR, Mode::empty())?;
    }
    let metadata = fs::fstat(&directory)?;
    if metadata.st_uid != effective_uid() || metadata.st_mode & 0o022 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(directory.into())
}

pub(super) fn owned_dir(parent: &File, name: &str) -> io::Result<File> {
    let directory = fs::openat(parent, name, ACCOUNT_DIR, Mode::empty())?;
    let metadata = fs::fstat(&directory)?;
    if metadata.st_uid != effective_uid() || metadata.st_mode & 0o022 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(directory.into())
}

pub(super) fn owned_file(parent: &File, name: &str) -> io::Result<File> {
    // lstat avoids opening special files; nofollow, nonblocking and fstat
    // verify the actual held file if the entry changes between the calls.
    fn plain(stat: fs::Stat) -> bool {
        FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile
            && stat.st_uid == effective_uid()
            && stat.st_nlink == 1
            && stat.st_mode & 0o022 == 0
    }
    if !plain(fs::statat(parent, name, fs::AtFlags::SYMLINK_NOFOLLOW)?) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let file = fs::openat(parent, name, LOCAL_FILE, Mode::empty())?;
    if !plain(fs::fstat(&file)?) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(file.into())
}

fn open_source(account: &FsPath, id: Uuid) -> MediaResult<Option<Playback>> {
    let profile = account_dir(account).map_err(|_| UNKNOWN)?;
    let meetings = owned_dir(&profile, "meetings").map_err(|_| UNKNOWN)?;
    let name = id.to_string();
    let folder = owned_dir(&meetings, &name).map_err(|_| UNKNOWN)?;
    let record = owned_file(&folder, "meeting.json").map_err(|_| UNKNOWN)?;
    #[derive(Deserialize)]
    struct Membership {
        id: Uuid,
    }
    let meeting: Membership =
        serde_json::from_reader(BufReader::new(record).take(32 * 1024 * 1024))
            .map_err(|_| UNKNOWN)?;
    if meeting.id != id {
        return Err(UNKNOWN);
    }
    match owned_file(&folder, "import.wav") {
        Ok(import) => return Playback::open_import(import).map_err(|_| UNREADABLE),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(_) => return Err(UNREADABLE),
    }
    // Both capture and inference use this private owner key inside the already
    // account-scoped profile. Opening from the held profile cannot follow a
    // replacement account directory.
    let session = OwnerSessions::open_existing_at(account, profile, "desktop")
        .and_then(|owner| owner.open_prepared(&name));
    match session {
        Ok(session) => Playback::open_capture(session).map_err(|_| UNREADABLE),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(UNREADABLE),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioMetadata {
    duration_seconds: f64,
    channel_ranges_seconds: BTreeMap<&'static str, Vec<Interval>>,
    peaks: Vec<f32>,
}

#[derive(Serialize)]
struct Interval {
    start: f64,
    end: f64,
}

fn seconds(frame: u64) -> f64 {
    frame as f64 / f64::from(SAMPLE_RATE)
}

async fn metadata(
    State(media): State<Arc<Media>>,
    Path(id): Path<String>,
) -> MediaResult<Json<Option<AudioMetadata>>> {
    let id = parse_id(&id)?;
    let mut cache = media.cache.clone().lock_owned().await;
    let (liveness, _until_drop) = oneshot::channel::<()>();
    spawn_blocking(move || {
        let Some(mut source) = open_source(&media.account, id)? else {
            return Ok(Json(None));
        };
        let peaks = if let Some(index) = cache
            .iter()
            .position(|wave| wave.id == id && &wave.layout == source.layout())
        {
            let entry = cache.remove(index).unwrap();
            let peaks = entry.peaks.clone();
            cache.push_back(entry);
            peaks
        } else {
            let peaks = source
                .peaks(|| liveness.is_closed())
                .map_err(|_| UNREADABLE)?;
            cache.retain(|entry| entry.id != id);
            if cache.len() == CACHED_WAVEFORMS {
                cache.pop_front();
            }
            cache.push_back(Waveform {
                id,
                layout: source.layout().clone(),
                peaks: peaks.clone(),
            });
            peaks
        };
        let channel_ranges_seconds = ["mic", "system", "import"]
            .into_iter()
            .zip(source.layout().channel_ranges())
            .filter(|(_, ranges)| !ranges.is_empty())
            .map(|(channel, ranges)| {
                (
                    channel,
                    ranges
                        .into_iter()
                        .map(|r| Interval {
                            start: seconds(r.start),
                            end: seconds(r.end),
                        })
                        .collect(),
                )
            })
            .collect();
        Ok(Json(Some(AudioMetadata {
            duration_seconds: seconds(source.layout().frames()),
            channel_ranges_seconds,
            peaks,
        })))
    })
    .await
    .map_err(|_| UNREADABLE)?
}

fn byte_range(headers: &HeaderMap, len: u64) -> Result<Option<Range<u64>>, ()> {
    let mut values = headers.get_all(header::RANGE).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    // We don't publish a representation validator. Never honor an If-Range.
    if headers.contains_key(header::IF_RANGE) {
        return Ok(None);
    }
    if values.next().is_some() {
        return Err(());
    }
    let value = value.to_str().map_err(|_| ())?;
    let (unit, value) = value.split_once('=').ok_or(())?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return Ok(None);
    }
    let (start, end) = value.split_once('-').ok_or(())?;
    let number = |s: &str| {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(());
        }
        s.parse::<u64>().map_err(|_| ())
    };
    if start.is_empty() {
        let suffix = number(end)?;
        if suffix == 0 {
            return Err(());
        }
        return Ok(Some(len.saturating_sub(suffix)..len));
    }
    let start = number(start)?;
    let end = if end.is_empty() {
        len
    } else {
        number(end)?.saturating_add(1).min(len)
    };
    if start >= end {
        return Err(());
    }
    Ok(Some(start..end))
}

async fn wav(
    State(media): State<Arc<Media>>,
    Path(id): Path<String>,
    method: Method,
    headers: HeaderMap,
) -> MediaResult<Response> {
    let id = parse_id(&id)?;
    let source = spawn_blocking(move || open_source(&media.account, id))
        .await
        .map_err(|_| UNREADABLE)??
        .ok_or(UNKNOWN)?;
    let len = source.wav_len();
    let response = Response::builder()
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::ACCEPT_RANGES, "bytes");
    let requested = if method == Method::GET {
        byte_range(&headers, len)
    } else {
        Ok(None)
    };
    let (range, response) = match requested {
        Ok(Some(r)) => {
            let header = format!("bytes {}-{}/{len}", r.start, r.end - 1);
            (
                r,
                response
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_RANGE, header),
            )
        }
        Ok(None) => (0..len, response.status(StatusCode::OK)),
        Err(()) => {
            return Ok(response
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .header(header::CONTENT_LENGTH, 0)
                .body(Body::empty())
                .unwrap());
        }
    };
    let content_length = range.end - range.start;
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from_stream(futures_util::stream::try_unfold(
            (source, range),
            |(mut source, mut range)| async move {
                if range.is_empty() {
                    return Ok::<_, io::Error>(None);
                }
                spawn_blocking(move || {
                    let bytes = source.read_wav(
                        range.start,
                        (range.end - range.start).min(CHUNK_BYTES as u64),
                    )?;
                    if bytes.is_empty() {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    range.start += bytes.len() as u64;
                    Ok(Some((Bytes::from(bytes), (source, range))))
                })
                .await
                .map_err(io::Error::other)?
            },
        ))
    };
    Ok(response
        .header(header::CONTENT_LENGTH, content_length)
        .body(body)
        .unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt as _;
    use std::{fs, os::unix::fs::symlink};

    fn meeting(root: &FsPath, id: Uuid, phase: &str) -> PathBuf {
        let folder = root.join("meetings").join(id.to_string());
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("meeting.json"),
            format!(r#"{{"id":"{id}","phase":"{phase}"}}"#),
        )
        .unwrap();
        folder
    }

    fn capture(root: &FsPath, id: Uuid) -> PathBuf {
        let sessions = OwnerSessions::open(root, "desktop").unwrap();
        let dir = sessions.create(&id.to_string()).unwrap();
        dir.path().to_owned()
    }

    fn caf(path: &FsPath, value: i16, count: usize) {
        let mut bytes = b"caff\0\x01\0\0desc".to_vec();
        bytes.extend(32u64.to_be_bytes());
        bytes.extend(16000.0f64.to_be_bytes());
        bytes.extend(b"lpcm");
        for field in [2u32, 2, 1, 1, 16] {
            bytes.extend(field.to_be_bytes());
        }
        bytes.extend(b"data");
        bytes.extend(u64::MAX.to_be_bytes());
        bytes.extend([0; 4]);
        bytes.extend((0..count).flat_map(|_| value.to_le_bytes()));
        fs::write(path, bytes).unwrap();
    }

    async fn server(root: &FsPath) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes = router(root);
        tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        format!("http://{addr}/v3/meetings")
    }

    #[tokio::test]
    async fn failed_capture_mixes_both_tracks_preserves_part_gaps_and_serves_exact_ranges() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let id = Uuid::new_v4();
        meeting(&root, id, "failed");
        let session = capture(&root, id);
        let mic = session.join("microphone.caf");
        caf(&mic, 2000, 32);
        caf(&session.join("systemAudio.caf"), 10000, 40);
        let part = session.join("part-1");
        fs::create_dir(&part).unwrap();
        caf(&part.join("microphone.caf"), -16000, 50);
        let original = fs::read(&mic).unwrap();
        let base = server(&root).await;
        let client = reqwest::Client::new();
        let metadata = format!("{base}/{id}/audio");
        let wav = format!("{metadata}.wav");

        // Unfinished source is not served, even if the app knows the UUID.
        let response = client.get(&metadata).send().await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.text().await.unwrap(), "null");
        assert_eq!(client.get(&wav).send().await.unwrap().status(), 404);
        fs::write(session.join("finished"), "arca-audio-v1\n").unwrap();

        let response = client.get(&metadata).send().await.unwrap();
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
        let meta: serde_json::Value =
            serde_json::from_str(&response.text().await.unwrap()).unwrap();
        assert_eq!(meta["durationSeconds"], 90.0 / 16000.0);
        assert_eq!(
            meta["channelRangesSeconds"],
            serde_json::json!({
                "mic": [{"start": 0.0, "end": 32.0 / 16000.0}, {"start": 40.0 / 16000.0, "end": 90.0 / 16000.0}],
                "system": [{"start": 0.0, "end": 40.0 / 16000.0}],
            })
        );
        let peaks = meta["peaks"].as_array().unwrap();
        assert_eq!(peaks.len(), 90);
        assert_eq!(peaks[31].as_f64().unwrap() as f32, 6000.0 / 32768.0);
        assert_eq!(peaks[32].as_f64().unwrap() as f32, 10000.0 / 32768.0);
        assert_eq!(peaks[40].as_f64().unwrap() as f32, 16000.0 / 32768.0);

        let incoming = client.get(&wav).send().await.unwrap();
        assert_eq!(incoming.status(), 200);
        assert_eq!(incoming.headers()[header::CONTENT_TYPE], "audio/wav");
        assert_eq!(incoming.headers()[header::ACCEPT_RANGES], "bytes");
        let bytes = incoming.bytes().await.unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 224);
        let expected: Vec<u8> = [(6000i16, 32), (10000, 8), (-16000, 50)]
            .into_iter()
            .flat_map(|(sample, count)| (0..count).flat_map(move |_| sample.to_le_bytes()))
            .collect();
        assert_eq!(bytes[44..], expected);
        assert_eq!(fs::read(&mic).unwrap(), original);

        let response = client
            .get(&wav)
            .header(header::RANGE, "bytes=103-126")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers()[header::CONTENT_RANGE],
            "bytes 103-126/224"
        );
        assert_eq!(&response.bytes().await.unwrap()[..], &bytes[103..127]);
        let response = client
            .get(&wav)
            .header(header::RANGE, "bytes=-3")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(&response.bytes().await.unwrap()[..], &bytes[221..]);
        let response = client
            .head(&wav)
            .header(header::RANGE, "bytes=220-")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "224");
        assert_eq!(response.bytes().await.unwrap().len(), 0);
        let response = client
            .get(&wav)
            .header(header::RANGE, "bytes=224-")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 416);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */224");
        let response = client
            .get(&wav)
            .header(header::RANGE, "bytes=0-1,4-6")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 416);
    }

    #[tokio::test]
    async fn imported_and_transcript_only_meetings_do_not_leak_between_profiles_or_through_links() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let other = root.join("other-owner");
        let remote_id = Uuid::new_v4();
        let imported_audio = arca_audio::transcribe::encode_wav(&[i16::MIN, 7]).unwrap();
        let remote_audio = meeting(&other, remote_id, "failed").join("import.wav");
        fs::write(&remote_audio, &imported_audio).unwrap();
        let base = server(&root).await;
        let client = reqwest::Client::new();
        let remote_meta = format!("{base}/{remote_id}/audio");
        let remote_wav = format!("{remote_meta}.wav");
        assert_eq!(client.get(&remote_meta).send().await.unwrap().status(), 404);
        assert_eq!(
            client
                .get(format!("{base}/not-a-uuid/audio.wav"))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
        let folder = meeting(&root, remote_id, "transcriptReady");
        // Merely a synced transcript is legitimate but has no on-device audio.
        assert_eq!(
            client
                .get(&remote_meta)
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            "null"
        );
        assert_eq!(client.get(&remote_wav).send().await.unwrap().status(), 404);
        symlink(&remote_audio, folder.join("import.wav")).unwrap();
        let denied = client.get(&remote_wav).send().await.unwrap();
        assert_eq!(denied.status(), 500);
        assert_eq!(
            denied.text().await.unwrap(),
            r#"{"code":"internal","message":"Could not read local meeting audio"}"#
        );
        fs::remove_file(folder.join("import.wav")).unwrap();
        fs::hard_link(&remote_audio, folder.join("import.wav")).unwrap();
        assert_eq!(client.get(&remote_wav).send().await.unwrap().status(), 500);
        fs::remove_file(folder.join("import.wav")).unwrap();

        let import = folder.join("import.wav");
        // Unknown RIFF chunk (including its odd-size padding) is not PCM.
        let mut with_junk = imported_audio.clone();
        with_junk.splice(12..12, *b"JUNK\x01\0\0\0\x42\0");
        let size = (with_junk.len() - 8) as u32;
        with_junk[4..8].copy_from_slice(&size.to_le_bytes());
        fs::write(&import, &with_junk).unwrap();
        let meta = |url: String| async {
            serde_json::from_str::<serde_json::Value>(
                &reqwest::get(url).await.unwrap().text().await.unwrap(),
            )
            .unwrap()
        };
        let imported = meta(remote_meta.clone()).await;
        assert_eq!(imported["peaks"][0], 1.0);
        assert_eq!(
            imported["channelRangesSeconds"]["import"][0]["end"],
            2.0 / 16000.0
        );
        let wav = client
            .get(&remote_wav)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(&wav[..], &imported_audio);
        assert_eq!(fs::read(&import).unwrap(), with_junk);
        // A cached waveform cannot bypass missing or replaced source verification.
        fs::remove_file(&import).unwrap();
        let new_wav = arca_audio::transcribe::encode_wav(&[0, -3000]).unwrap();
        fs::write(&import, new_wav).unwrap();
        assert_eq!(meta(remote_meta.clone()).await["peaks"][0], 0.0);
        fs::remove_file(folder.join("meeting.json")).unwrap();
        symlink(
            other
                .join("meetings")
                .join(remote_id.to_string())
                .join("meeting.json"),
            folder.join("meeting.json"),
        )
        .unwrap();
        assert_eq!(client.get(&remote_wav).send().await.unwrap().status(), 404);
    }

    #[tokio::test]
    async fn long_capture_produces_only_bounded_stream_chunks_and_rejects_track_substitution() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let id = Uuid::new_v4();
        meeting(&root, id, "failed");
        let session = capture(&root, id);
        let mic = session.join("microphone.caf");
        caf(&mic, 1000, 1);
        let frames = 74 * 60 * u64::from(SAMPLE_RATE);
        fs::OpenOptions::new()
            .write(true)
            .open(&mic)
            .unwrap()
            .set_len(68 + frames * 2)
            .unwrap();
        fs::write(session.join("finished"), "arca-audio-v1\n").unwrap();
        let media = Arc::new(Media {
            account: root.clone(),
            cache: Default::default(),
        });
        let response = wav(
            State(media.clone()),
            Path(id.to_string()),
            Method::GET,
            HeaderMap::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            response.headers()[header::CONTENT_LENGTH],
            (44 + frames * 2).to_string()
        );
        let mut body = response.into_body().into_data_stream();
        assert_eq!(body.next().await.unwrap().unwrap().len(), CHUNK_BYTES);
        assert_eq!(body.next().await.unwrap().unwrap().len(), CHUNK_BYTES);
        drop(body);
        let moved = root.join("personal.caf");
        fs::rename(&mic, &moved).unwrap();
        symlink(moved, &mic).unwrap();
        assert_eq!(
            wav(
                State(media),
                Path(id.to_string()),
                Method::GET,
                HeaderMap::new()
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}
