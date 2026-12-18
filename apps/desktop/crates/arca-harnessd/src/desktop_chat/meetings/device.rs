//! Account relay transfers are pulls from one explicitly paired phone. The relay
//! supplies the principal; neither a body field nor a local HTTP header can.
use super::super::idle::FromPhone;
use super::*;
use arca_audio::{Channel, OwnerSessions, RecordingArtifacts};
use arca_relay_link::MeetingPeer;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    time::{Duration, Instant},
};

const CHUNK: u64 = 96 * 1024;
const AUDIO_LIMIT: u64 = 256 * 1024 * 1024;
const MAX_FILES: usize = 24;
const PAIR_LIMIT: usize = 8;
const ONCE_LIMIT: usize = 32;
const PAGE: usize = 16;
const PAIR_WINDOW: Duration = Duration::from_secs(300);
const ONCE_WINDOW: Duration = Duration::from_secs(3600);
const UNAVAILABLE: Failure = Failure("this private transfer is not available");
pub(super) const ADMISSION_FILE: &str = "device-transfer-admission.json";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Kind {
    AudioSync,
    DraftSync,
}

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Self::AudioSync => "audioSync",
            Self::DraftSync => "draftSync",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Pair {
    id: Uuid,
    account: String,
    host: String,
    device: String,
    label: String,
}

impl Pair {
    fn matches(&self, peer: &MeetingPeer) -> bool {
        self.account == peer.account && self.host == peer.host && self.device == peer.device
    }

    fn label(&self) -> String {
        format!("{} (iPhone, {})", self.label, &self.id.to_string()[..8])
    }
}

struct Invite {
    host: String,
    code: String,
    label: String,
    expires: Instant,
}

struct Once {
    id: Uuid,
    pair: Uuid,
    meeting: Uuid,
    kind: Kind,
    revision: String,
    expires: Instant,
}

#[derive(Default)]
pub(super) struct Pending {
    invite: Option<Invite>,
    once: Vec<Once>,
}

fn pairs_path(s: &Meetings) -> PathBuf {
    s.dir.join("private-transfer-devices.json")
}

fn pairs(s: &Meetings) -> Result<Vec<Pair>> {
    let path = pairs_path(s);
    if path.try_exists()? {
        read(&path)
    } else {
        Ok(Vec::new())
    }
}

fn relay_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn host() -> Option<String> {
    // The host identifier is the public portion of the fresh device lease. Pairing
    // also independently matches the authenticated host in the relay's extension.
    let credential = arca_relay_link::device_credential()?;
    let id = credential.split('.').nth(1)?;
    relay_id(id).then(|| id.to_owned())
}

pub(super) async fn scopes(s: &MeetingsApp) -> Vec<auto_yes::Scope> {
    let Some(host) = host() else {
        return Vec::new();
    };
    pairs(s)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.host == host && p.account == s.chat.owner)
        .flat_map(|p| {
            let id = p.id.to_string();
            let label = p.label();
            [
                auto_yes::Scope::new(Kind::AudioSync.key(), &id, &label),
                auto_yes::Scope::new(Kind::DraftSync.key(), &id, &label),
            ]
        })
        .collect()
}

/// Recurring transfers may use only grants present when this source was admitted.
/// A missing record (old data, interrupted admission, or no grants) denies automation.
#[derive(Serialize, Deserialize)]
pub(super) struct Admission(Vec<String>);

impl Admission {
    pub(super) fn snapshot(s: &Meetings) -> Self {
        let mut ids = Vec::new();
        for pair in pairs(s).unwrap_or_default() {
            if pair.account != s.chat.owner {
                continue;
            }
            let pair_id = pair.id.to_string();
            for kind in [Kind::AudioSync, Kind::DraftSync] {
                if let Some(grant) = auto_yes::grant(s, kind.key(), &pair_id) {
                    ids.push(grant.id);
                }
            }
        }
        Self(ids)
    }

    pub(super) fn persist(&self, s: &Meetings, meeting: Uuid) -> Result<()> {
        if !self.0.is_empty() {
            let folder = s.folder(meeting);
            fs::create_dir_all(&folder)?;
            write(&folder.join(ADMISSION_FILE), self)?;
        }
        Ok(())
    }

    fn admitted(s: &Meetings, meeting: Uuid, grant: &str) -> bool {
        read::<Self>(&s.folder(meeting).join(ADMISSION_FILE))
            .is_ok_and(|admission| admission.0.iter().any(|id| id == grant))
    }
}

fn view(s: &Meetings, code: Option<String>) -> Result<Json<Value>> {
    let host = host();
    let devices: Vec<_> = pairs(s)?
        .into_iter()
        .filter(|p| p.account == s.chat.owner)
        .map(|p| json!({"id": p.id, "label": p.label(), "available": host.as_ref() == Some(&p.host)}))
        .collect();
    Ok(Json(
        json!({"devices": devices, "canPair": host.is_some(), "pairingCode": code}),
    ))
}

pub(super) async fn get(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<FromPhone>>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    view(&s, None)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Update {
    Start { label: String },
    Revoke { id: Uuid },
}

pub(super) async fn update(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<FromPhone>>,
    Json(body): Json<Update>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    let mut pending = s.devices.lock().await;
    match body {
        Update::Start { label } => {
            let host = host().ok_or(UNAVAILABLE)?;
            let label = label.trim();
            if label.is_empty() || label.len() > 80 || label.chars().any(char::is_control) {
                return Err(Failure("enter a name for the iPhone"));
            }
            if pairs(&s)?.len() >= PAIR_LIMIT {
                return Err(Failure("remove a paired iPhone before adding another"));
            }
            let code = format!("{host}.{}", Uuid::new_v4().simple());
            pending.invite = Some(Invite {
                host,
                label: label.to_owned(),
                code: code.clone(),
                expires: Instant::now() + PAIR_WINDOW,
            });
            view(&s, Some(code))
        }
        Update::Revoke { id } => {
            revoke(&s, &mut pending, id)?;
            view(&s, None)
        }
    }
}

fn revoke(s: &Meetings, pending: &mut Pending, id: Uuid) -> Result<()> {
    let mut devices = pairs(s)?;
    devices.retain(|p| p.id != id);
    write(&pairs_path(s), &devices)?;
    pending.once.retain(|permission| permission.pair != id);
    Ok(())
}

fn pair(
    s: &Meetings,
    pending: &mut Pending,
    peer: &MeetingPeer,
    code: &str,
) -> Result<Json<Value>> {
    let mut devices = pairs(s)?;
    // A retry after the pairing reply was lost can confirm the same principal,
    // but does not consume another invite or create a new approval ID.
    if devices.iter().any(|p| p.matches(peer)) {
        return Ok(Json(json!({"paired": true})));
    }
    let invite = pending
        .invite
        .as_ref()
        .filter(|i| i.expires > Instant::now() && i.code == code && i.host == peer.host)
        .ok_or(UNAVAILABLE)?;
    if devices.len() >= PAIR_LIMIT || peer.device == peer.host {
        return Err(UNAVAILABLE);
    }
    devices.push(Pair {
        id: Uuid::new_v4(),
        account: peer.account.clone(),
        host: peer.host.clone(),
        device: peer.device.clone(),
        label: invite.label.clone(),
    });
    write(&pairs_path(s), &devices)?;
    pending.invite = None;
    Ok(Json(json!({"paired": true})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AllowOnce {
    meeting: Uuid,
    kind: Kind,
    id: Uuid,
}

pub(super) async fn once(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<FromPhone>>,
    Json(body): Json<AllowOnce>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    let mut pending = s.devices.lock().await;
    let host = host().ok_or(UNAVAILABLE)?;
    let pair = pairs(&s)?
        .into_iter()
        .find(|p| p.id == body.id && p.host == host && p.account == s.chat.owner)
        .ok_or(UNAVAILABLE)?;
    let source = source(&s, body.meeting, body.kind)?;
    if delivered(&s, pair.id, body.meeting, body.kind) {
        return Ok(Json(json!({"queued": false})));
    }
    let now = Instant::now();
    pending.once.retain(|p| {
        p.expires > now && !(p.pair == pair.id && p.meeting == body.meeting && p.kind == body.kind)
    });
    if pending.once.len() >= ONCE_LIMIT {
        return Err(Failure("too many pending private transfers"));
    }
    pending.once.push(Once {
        id: Uuid::new_v4(),
        pair: pair.id,
        meeting: body.meeting,
        kind: body.kind,
        revision: source.revision,
        expires: now + ONCE_WINDOW,
    });
    Ok(Json(json!({"queued": true})))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Request {
    Pair {
        code: String,
    },
    Unpair,
    List {
        kind: Kind,
        after: Option<(i64, Uuid)>,
    },
    Get {
        kind: Kind,
        meeting: Uuid,
        ticket: String,
        file: usize,
        offset: u64,
    },
    Validate {
        kind: Kind,
        meeting: Uuid,
        ticket: String,
    },
    Ack {
        kind: Kind,
        meeting: Uuid,
        ticket: String,
        occupied: bool,
    },
}

pub(super) async fn exchange(
    State(s): State<MeetingsApp>,
    Extension(_): Extension<FromPhone>,
    Extension(peer): Extension<MeetingPeer>,
    Json(body): Json<Request>,
) -> Result<Json<Value>> {
    if peer.account != s.chat.owner
        || !relay_id(&peer.device)
        || host().as_deref() != Some(peer.host.as_str())
    {
        return Err(UNAVAILABLE);
    }
    handle(&s, &peer, body).await
}

async fn handle(s: &Meetings, peer: &MeetingPeer, body: Request) -> Result<Json<Value>> {
    let mut pending = s.devices.lock().await;
    if let Request::Pair { code } = &body {
        return pair(s, &mut pending, peer, code);
    }
    let pair = pairs(s)?
        .into_iter()
        .find(|p| p.matches(peer))
        .ok_or(UNAVAILABLE)?;
    match body {
        Request::Pair { .. } => unreachable!(),
        Request::Unpair => {
            revoke(s, &mut pending, pair.id)?;
            Ok(Json(json!({"paired": false})))
        }
        Request::List { kind, after } => list(s, &pending, &pair, kind, after),
        Request::Get {
            kind,
            meeting,
            ticket,
            file,
            offset,
        } => {
            let (source, before) = authorized(s, &pending, &pair, kind, meeting, &ticket)?;
            let bytes = source.files.get(file).ok_or(UNAVAILABLE)?.chunk(offset)?;
            // Pause and per-item exclusion can change independently of the pairing lock.
            let after = permit(s, &pending, &pair, kind, meeting, &source).ok_or(UNAVAILABLE)?;
            if before.id != after.id || recording_tools::is_deleted(s, meeting)? {
                return Err(UNAVAILABLE);
            }
            Ok(Json(
                json!({"offset": offset, "data": STANDARD.encode(bytes)}),
            ))
        }
        Request::Validate {
            kind,
            meeting,
            ticket,
        } => {
            authorized(s, &pending, &pair, kind, meeting, &ticket)?;
            Ok(Json(json!({"valid": true})))
        }
        Request::Ack {
            kind,
            meeting,
            ticket,
            occupied,
        } => {
            let path = delivered_path(s, pair.id, meeting, kind);
            if read::<Delivery>(&path)
                .ok()
                .is_some_and(|d| d.ticket == ticket)
            {
                return Ok(Json(json!({"received": true})));
            }
            let (source, p) = authorized(s, &pending, &pair, kind, meeting, &ticket)?;
            fs::create_dir_all(s.dir.join("private-transfer-receipts"))?;
            write(
                &path,
                &Delivery {
                    revision: source.revision,
                    ticket,
                },
            )?;
            if let Some(once) = p.once {
                pending.once.retain(|o| o.id != once);
            }
            if let Some(grant) = &p.grant {
                auto_yes::record(s, grant, if occupied { "skipped" } else { "completed" });
            }
            Ok(Json(json!({"received": true})))
        }
    }
}

struct Permit {
    id: String,
    once: Option<Uuid>,
    grant: Option<auto_yes::Grant>,
}

fn permit(
    s: &Meetings,
    pending: &Pending,
    pair: &Pair,
    kind: Kind,
    meeting: Uuid,
    source: &Source,
) -> Option<Permit> {
    if auto_yes::private(s, meeting) {
        return None;
    }
    if let Some(once) = pending.once.iter().find(|p| {
        p.pair == pair.id
            && p.meeting == meeting
            && p.kind == kind
            && p.expires > Instant::now()
            && p.revision == source.revision
    }) {
        return Some(Permit {
            id: once.id.to_string(),
            once: Some(once.id),
            grant: None,
        });
    }
    let grant = auto_yes::grant(s, kind.key(), &pair.id.to_string())?;
    Admission::admitted(s, meeting, &grant.id).then_some(Permit {
        id: grant.id.clone(),
        once: None,
        grant: Some(grant),
    })
}

fn ticket(pair: &Pair, kind: Kind, meeting: Uuid, revision: &str, permit: &Permit) -> String {
    let value = format!(
        "{}:{}:{meeting}:{revision}:{}",
        pair.id,
        kind.key(),
        permit.id
    );
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

#[derive(Serialize, Deserialize)]
struct Delivery {
    revision: String,
    ticket: String,
}

fn delivered_path(s: &Meetings, id: Uuid, meeting: Uuid, kind: Kind) -> PathBuf {
    s.dir
        .join("private-transfer-receipts")
        .join(format!("{meeting}-{id}-{}.json", kind.key()))
}

fn delivered(s: &Meetings, id: Uuid, meeting: Uuid, kind: Kind) -> bool {
    read::<Delivery>(&delivered_path(s, id, meeting, kind)).is_ok()
}

fn authorized(
    s: &Meetings,
    pending: &Pending,
    pair: &Pair,
    kind: Kind,
    meeting: Uuid,
    expected: &str,
) -> Result<(Source, Permit)> {
    if !has_permission(s, pending, pair, kind, meeting) || auto_yes::private(s, meeting) {
        return Err(UNAVAILABLE);
    }
    let source = source(s, meeting, kind)?;
    let permit = permit(s, pending, pair, kind, meeting, &source).ok_or(UNAVAILABLE)?;
    if ticket(pair, kind, meeting, &source.revision, &permit) != expected
        || delivered(s, pair.id, meeting, kind)
    {
        return Err(UNAVAILABLE);
    }
    Ok((source, permit))
}

fn has_permission(s: &Meetings, pending: &Pending, pair: &Pair, kind: Kind, meeting: Uuid) -> bool {
    pending.once.iter().any(|p| {
        p.pair == pair.id && p.meeting == meeting && p.kind == kind && p.expires > Instant::now()
    }) || auto_yes::grant(s, kind.key(), &pair.id.to_string()).is_some()
}

fn list(
    s: &Meetings,
    pending: &Pending,
    pair: &Pair,
    kind: Kind,
    after: Option<(i64, Uuid)>,
) -> Result<Json<Value>> {
    use std::ops::Bound::{Excluded, Included, Unbounded};
    let grant = auto_yes::grant(s, kind.key(), &pair.id.to_string());
    let mut keys = std::collections::BTreeSet::new();
    for p in pending
        .once
        .iter()
        .filter(|p| p.pair == pair.id && p.kind == kind && p.expires > Instant::now())
    {
        if let Ok(m) = s.get(p.meeting) {
            keys.insert((m.created_at, m.id));
        }
    }
    if let Some(grant) = grant {
        let start = (grant.since, Uuid::nil());
        let bound = match after {
            Some(after) if after >= start => Excluded(after),
            _ => Included(start),
        };
        let index = s.recent.read().map_err(|_| UNAVAILABLE)?;
        keys.extend(
            index
                .range((bound, Unbounded))
                .filter(|(_, entry)| !entry.local_only)
                .take(PAGE + 1)
                .map(|(key, _)| *key),
        );
    }
    keys.retain(|key| after.is_none_or(|after| *key > after));
    let next = (keys.len() > PAGE)
        .then(|| keys.iter().nth(PAGE - 1).copied())
        .flatten();
    let mut rows = Vec::new();
    for (_, meeting) in keys.into_iter().take(PAGE) {
        if delivered(s, pair.id, meeting, kind) || auto_yes::private(s, meeting) {
            continue;
        }
        let Ok(source) = source(s, meeting, kind) else {
            continue;
        };
        let Some(permit) = permit(s, pending, pair, kind, meeting, &source) else {
            continue;
        };
        rows.push(json!({"uid": meeting, "revision": source.revision,
            "ticket": ticket(pair, kind, meeting, &source.revision, &permit),
            "files": source.files.iter().map(|file| json!({"format": file.format, "size": file.size})).collect::<Vec<_>>() }));
    }
    Ok(Json(json!({"rows": rows, "next": next})))
}

struct Source {
    revision: String,
    files: Vec<Asset>,
}

struct Asset {
    format: &'static str,
    size: u64,
    contents: Content,
}

enum Content {
    Draft(Vec<u8>),
    Audio { file: fs::File, stamp: String },
}

impl Asset {
    fn chunk(&self, offset: u64) -> Result<Vec<u8>> {
        if offset >= self.size || !offset.is_multiple_of(CHUNK) {
            return Err(UNAVAILABLE);
        }
        let mut result = vec![0; (self.size - offset).min(CHUNK) as usize];
        match &self.contents {
            Content::Draft(bytes) => {
                let end = offset as usize + result.len();
                result.copy_from_slice(&bytes[offset as usize..end]);
            }
            Content::Audio { file, stamp } => {
                let mut file = file;
                if stamp != &format_at(self.format, &file.metadata()?) {
                    return Err(UNAVAILABLE);
                }
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(&mut result)?;
                if stamp != &format_at(self.format, &file.metadata()?) {
                    return Err(UNAVAILABLE);
                }
            }
        }
        Ok(result)
    }
}

fn open_asset(path: &FsPath) -> std::io::Result<fs::File> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("invalid local file"))?;
    let dir = fs::symlink_metadata(parent)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !dir.is_dir() || !meta.is_file() || meta.uid() != dir.uid() {
        return Err(std::io::Error::other("invalid local file"));
    }
    Ok(file)
}

fn audio_asset(path: &FsPath, format: &'static str, digest: &mut Sha256) -> Result<Asset> {
    let file = open_asset(path)?;
    let metadata = file.metadata()?;
    let size = metadata.len();
    if size == 0 || size > AUDIO_LIMIT {
        return Err(UNAVAILABLE);
    }
    let stamp = format_at(format, &metadata);
    digest.update(&stamp);
    Ok(Asset {
        format,
        size,
        contents: Content::Audio { file, stamp },
    })
}

fn format_at(format: &str, m: &fs::Metadata) -> String {
    format!(
        "{format}:{}:{}:{}:{}:{}:{}:{};",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    )
}

fn source(s: &Meetings, meeting: Uuid, kind: Kind) -> Result<Source> {
    if auto_yes::private(s, meeting) || recording_tools::is_deleted(s, meeting)? {
        return Err(UNAVAILABLE);
    }
    let m = s.get(meeting)?;
    if m.id != meeting
        || !sync::locally_authored_for_sharing(s, &m)
        || !matches!(m.phase, Phase::Complete | Phase::TranscriptReady)
    {
        return Err(UNAVAILABLE);
    }
    let mut digest = Sha256::new();
    let files = match kind {
        Kind::DraftSync => {
            let mut raw = Vec::new();
            open_asset(&s.folder(meeting).join("draft.json"))?
                .take((draft::MAX_BYTES * 6 + 1024) as u64)
                .read_to_end(&mut raw)?;
            let draft: draft::NoteDraft = serde_json::from_slice(&raw).map_err(|_| UNAVAILABLE)?;
            let bytes = draft.text.into_bytes();
            if bytes.is_empty() || bytes.len() > draft::MAX_BYTES {
                return Err(UNAVAILABLE);
            }
            digest.update(&bytes);
            vec![Asset {
                format: "txt",
                size: bytes.len() as u64,
                contents: Content::Draft(bytes),
            }]
        }
        Kind::AudioSync => {
            let import = s.folder(meeting).join("import.wav");
            if import.symlink_metadata().is_ok() {
                vec![audio_asset(&import, "wav", &mut digest)?]
            } else {
                let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop")?;
                let dir = sessions.open_prepared(&meeting.to_string())?;
                let artifacts = RecordingArtifacts::open_finished(dir.path())?;
                if artifacts.files.len() > MAX_FILES {
                    return Err(UNAVAILABLE);
                }
                let mut assets = Vec::new();
                let mut total = 0;
                for file in artifacts.files {
                    let format = match file.channel {
                        Channel::Microphone => "mic.caf",
                        Channel::SystemAudio => "system.caf",
                    };
                    digest.update(format!("{};", file.part));
                    let asset = audio_asset(&file.path, format, &mut digest)?;
                    total += asset.size;
                    if total > AUDIO_LIMIT {
                        return Err(UNAVAILABLE);
                    }
                    assets.push(asset);
                }
                assets
            }
        }
    };
    if files.is_empty() {
        return Err(UNAVAILABLE);
    }
    Ok(Source {
        revision: format!("{:x}", digest.finalize()),
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, service_with};
    use super::*;

    fn peer(device: &str) -> MeetingPeer {
        MeetingPeer {
            account: "local".into(),
            host: "mac".into(),
            device: device.into(),
        }
    }

    async fn enroll(s: &MeetingsApp) -> Uuid {
        let code = "mac.synthetic-invite".to_string();
        s.devices.lock().await.invite = Some(Invite {
            host: "mac".into(),
            code: code.clone(),
            label: "Work iPhone".into(),
            expires: Instant::now() + PAIR_WINDOW,
        });
        let mut foreign = peer("unapproved");
        foreign.host = "wrong-host".into();
        assert!(
            handle(s, &foreign, Request::Pair { code: code.clone() })
                .await
                .is_err()
        );
        let paired = handle(s, &peer("phone"), Request::Pair { code: code.clone() })
            .await
            .unwrap();
        assert_eq!(paired.0["paired"], true);
        assert!(
            handle(s, &peer("unapproved"), Request::Pair { code })
                .await
                .is_err()
        );
        pairs(s).unwrap()[0].id
    }

    fn sourced(s: &MeetingsApp, created_at: i64, admission: Admission) -> Uuid {
        let mut m = fixture(s);
        admission.persist(s, m.id).unwrap();
        m.created_at = created_at;
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        fs::write(
            s.folder(m.id).join("import.wav"),
            vec![42; CHUNK as usize + 10],
        )
        .unwrap();
        write(
            &s.folder(m.id).join("draft.json"),
            &draft::NoteDraft {
                text: "synthetic private draft".into(),
                include_in_notes: false,
            },
        )
        .unwrap();
        m.id
    }

    async fn rows(s: &Meetings, kind: Kind) -> Vec<Value> {
        handle(s, &peer("phone"), Request::List { kind, after: None })
            .await
            .unwrap()
            .0["rows"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn get_chunk(kind: Kind, meeting: Uuid, ticket: &str, offset: u64) -> Request {
        Request::Get {
            kind,
            meeting,
            ticket: ticket.to_owned(),
            file: 0,
            offset,
        }
    }

    #[tokio::test]
    async fn only_enrolled_principal_and_selected_kind_receive_prospective_items() {
        let temp = tempfile::tempdir().unwrap();
        let s = service_with(temp.path(), share::Share::new(Arc::new(share::Offline)));
        let id = enroll(&s).await;
        let old_admission = Admission::snapshot(&s);
        assert!(rows(&s, Kind::DraftSync).await.is_empty());
        assert!(rows(&s, Kind::AudioSync).await.is_empty());
        auto_yes::allow_test(&s, "draftSync", &id.to_string(), 200);
        // Both records stop after approval. Only the second started after approval.
        let old = sourced(&s, 299, old_admission);
        let new = sourced(&s, 300, Admission::snapshot(&s));
        assert!(rows(&s, Kind::AudioSync).await.is_empty());
        let rows = rows(&s, Kind::DraftSync).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["uid"], new.to_string());
        let ticket = rows[0]["ticket"].as_str().unwrap();
        for outsider in [
            MeetingPeer {
                account: "elsewhere".into(),
                ..peer("phone")
            },
            peer("new-phone"),
            MeetingPeer {
                host: "elsewhere".into(),
                ..peer("phone")
            },
        ] {
            assert!(
                handle(&s, &outsider, get_chunk(Kind::DraftSync, new, ticket, 0))
                    .await
                    .is_err()
            );
        }
        assert!(
            handle(
                &s,
                &peer("phone"),
                get_chunk(Kind::DraftSync, old, ticket, 0)
            )
            .await
            .is_err()
        );
        assert!(
            handle(
                &s,
                &peer("phone"),
                get_chunk(Kind::AudioSync, new, ticket, 0)
            )
            .await
            .is_err()
        );
        let chunk = handle(
            &s,
            &peer("phone"),
            get_chunk(Kind::DraftSync, new, ticket, 0),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(
            STANDARD.decode(chunk["data"].as_str().unwrap()).unwrap(),
            b"synthetic private draft"
        );
        auto_yes::set_private(&s, new, true).unwrap();
        assert!(
            handle(
                &s,
                &peer("phone"),
                get_chunk(Kind::DraftSync, new, ticket, 0)
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn swift_archive_origin_is_excluded_even_from_private_transfer_cursors() {
        let temp = tempfile::tempdir().unwrap();
        let s = service_with(temp.path(), share::Share::new(Arc::new(share::Offline)));
        let pair = enroll(&s).await;
        for kind in [Kind::AudioSync, Kind::DraftSync] {
            auto_yes::allow_test(&s, kind.key(), &pair.to_string(), 100);
        }
        // Even if an imported copy had native admission and transfer-shaped files,
        // the persisted origin is enough to refuse it. It must not occupy page slots.
        for offset in 0..=PAGE {
            let id = sourced(&s, 200 + offset as i64, Admission::snapshot(&s));
            let mut m = s.get(id).unwrap();
            m.origin = Some(Origin::SwiftArchive {
                source_key: format!("{offset:064x}"),
            });
            s.save(&m).unwrap();
            for kind in [Kind::AudioSync, Kind::DraftSync] {
                assert!(source(&s, id, kind).is_err());
            }
        }
        let native = sourced(&s, 300, Admission::snapshot(&s));
        for kind in [Kind::AudioSync, Kind::DraftSync] {
            let view = handle(&s, &peer("phone"), Request::List { kind, after: None })
                .await
                .unwrap()
                .0;
            assert_eq!(view["rows"].as_array().unwrap().len(), 1);
            assert_eq!(view["rows"][0]["uid"], json!(native));
            assert_eq!(view["next"], Value::Null);
        }
    }

    #[tokio::test]
    async fn chunks_stop_on_pause_and_revoke_and_delivery_is_idempotent_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let s = service_with(temp.path(), share::Share::new(Arc::new(share::Offline)));
        let pair = enroll(&s).await;
        auto_yes::allow_test(&s, "audioSync", &pair.to_string(), 100);
        let meeting = sourced(&s, 300, Admission::snapshot(&s));
        let first = rows(&s, Kind::AudioSync).await;
        let old_ticket = first[0]["ticket"].as_str().unwrap();
        let chunk = handle(
            &s,
            &peer("phone"),
            get_chunk(Kind::AudioSync, meeting, old_ticket, 0),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(
            STANDARD.decode(chunk["data"].as_str().unwrap()).unwrap(),
            vec![42; CHUNK as usize]
        );
        auto_yes::pause_test(&s);
        assert!(
            handle(
                &s,
                &peer("phone"),
                get_chunk(Kind::AudioSync, meeting, old_ticket, CHUNK)
            )
            .await
            .is_err()
        );
        auto_yes::allow_test(&s, "audioSync", &pair.to_string(), 200);
        assert!(
            handle(
                &s,
                &peer("phone"),
                get_chunk(Kind::AudioSync, meeting, old_ticket, CHUNK)
            )
            .await
            .is_err()
        );
        assert!(rows(&s, Kind::AudioSync).await.is_empty());
        // A replacement grant never adopts the previous recording, even on restart.
        let meeting = sourced(&s, 301, Admission::snapshot(&s));
        let list = rows(&s, Kind::AudioSync).await;
        assert_eq!(list.len(), 1);
        let current = list[0]["ticket"].as_str().unwrap();
        assert!(
            handle(
                &s,
                &peer("phone"),
                get_chunk(Kind::AudioSync, meeting, current, 1)
            )
            .await
            .is_err()
        );
        let chunk = handle(
            &s,
            &peer("phone"),
            get_chunk(Kind::AudioSync, meeting, current, CHUNK),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(
            STANDARD.decode(chunk["data"].as_str().unwrap()).unwrap(),
            vec![42; 10]
        );
        let ack = || Request::Ack {
            kind: Kind::AudioSync,
            meeting,
            ticket: current.to_owned(),
            occupied: false,
        };
        assert_eq!(
            handle(&s, &peer("phone"), ack()).await.unwrap().0["received"],
            true
        );
        assert!(rows(&s, Kind::AudioSync).await.is_empty());
        drop(s);
        let reopened = service_with(temp.path(), share::Share::new(Arc::new(share::Offline)));
        assert_eq!(
            handle(&reopened, &peer("phone"), ack()).await.unwrap().0["received"],
            true
        );
        let unpaired = handle(&reopened, &peer("phone"), Request::Unpair)
            .await
            .unwrap();
        assert_eq!(unpaired.0["paired"], false);
        assert!(handle(&reopened, &peer("phone"), ack()).await.is_err());
        assert!(reopened.folder(meeting).join("import.wav").is_file());
    }

    #[tokio::test]
    async fn one_time_permission_is_revision_bound_and_does_not_grant_another_item() {
        let temp = tempfile::tempdir().unwrap();
        let s = service_with(temp.path(), share::Share::new(Arc::new(share::Offline)));
        let meeting = sourced(&s, 300, Admission::snapshot(&s));
        let other = sourced(&s, 301, Admission::snapshot(&s));
        let pair = enroll(&s).await;
        let kind = Kind::DraftSync;
        let original = source(&s, meeting, kind).unwrap().revision;
        s.devices.lock().await.once.push(Once {
            id: Uuid::new_v4(),
            pair,
            meeting,
            kind,
            revision: original,
            expires: Instant::now() + ONCE_WINDOW,
        });
        let first = rows(&s, kind).await;
        assert_eq!(first.len(), 1);
        let ticket = first[0]["ticket"].as_str().unwrap();
        assert!(
            handle(&s, &peer("phone"), get_chunk(kind, other, ticket, 0))
                .await
                .is_err()
        );
        write(
            &s.folder(meeting).join("draft.json"),
            &draft::NoteDraft {
                text: "edited synthetic draft".into(),
                include_in_notes: false,
            },
        )
        .unwrap();
        assert!(
            handle(&s, &peer("phone"), get_chunk(kind, meeting, ticket, 0))
                .await
                .is_err()
        );
        assert!(rows(&s, kind).await.is_empty());
    }
}
