use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use walkdir::WalkDir;

use crate::{Item, ReadError, Source};

pub struct Recordings {
    pub root: PathBuf,
    pub owner: String,
}

impl Source for Recordings {
    fn read(&self) -> Result<Vec<Item>, ReadError> {
        let owner = &self.owner;
        if owner.is_empty()
            || matches!(owner.as_str(), "local" | "default")
            || Path::new(owner).file_name().and_then(|s| s.to_str()) != Some(owner)
        {
            return Err(ReadError::NotAuthorized);
        }
        let accounts = self.root.join("accounts");
        let root = accounts.join(owner);
        for dir in [&accounts, &root] {
            if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
                return Err(ReadError::NotAuthorized);
            }
        }
        // On a case-insensitive volume, joining the id can resolve a differently named account.
        if !fs::read_dir(&accounts)
            .map_err(|_| ReadError::Unavailable)?
            .filter_map(Result::ok)
            .any(|entry| entry.file_name() == std::ffi::OsStr::new(owner))
        {
            return Err(ReadError::NotAuthorized);
        }
        let mut items = Vec::new();
        let mut store_found = false;
        for entry in WalkDir::new(&root).max_depth(1).sort_by_file_name() {
            let entry = entry.map_err(|_| ReadError::Unavailable)?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let relative = path
                .strip_prefix(&self.root)
                .map_err(|_| ReadError::Unavailable)?;
            let key = relative.to_string_lossy();
            let name = entry.file_name().to_string_lossy();
            if name == "arca.store" {
                items.extend(store_rows(path, &key).map_err(|_| ReadError::Unavailable)?);
                store_found = true;
            } else if name.ends_with(".recording.json") {
                let bytes = fs::read(path).map_err(|_| ReadError::Unavailable)?;
                let row: Value =
                    serde_json::from_slice(&bytes).map_err(|_| ReadError::Unavailable)?;
                if let Some(item) = export(&row, &key, owner)? {
                    items.push(item);
                }
            }
        }
        if !store_found && items.is_empty() {
            return Err(ReadError::NotAuthorized);
        }
        Ok(items)
    }
}

fn array(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

fn body(title: &str, transcript: &str, summary: &str) -> String {
    [title, transcript, summary]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn export(row: &Value, key: &str, owner: &str) -> Result<Option<Item>, ReadError> {
    let state = row["state"].as_str().or_else(|| row["stateRaw"].as_str());
    if !matches!(state, Some("ready" | "finalized" | "completed")) {
        return Ok(None);
    }
    let at = row["createdAt"]
        .as_i64()
        .or_else(|| {
            let text = row["createdAt"].as_str()?;
            i64::try_from(
                OffsetDateTime::parse(text, &Rfc3339)
                    .ok()?
                    .unix_timestamp_nanos()
                    .div_euclid(1_000_000),
            )
            .ok()
        })
        .ok_or(ReadError::Unavailable)?;
    let transcript = row["transcript"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            array(&row["segments"])
                .iter()
                .filter(|segment| segment["isFinal"].as_bool().unwrap_or(true))
                .filter_map(|segment| segment["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        });
    let note = &row["note"];
    Ok(Some(Item {
        account: owner.into(),
        id: [&row["id"], &row["directoryName"]]
            .into_iter()
            .filter_map(Value::as_str)
            .find(|s| !s.is_empty())
            .unwrap_or(key)
            .into(),
        at,
        body: body(
            row["title"].as_str().unwrap_or_default(),
            &transcript,
            note["summaryMarkdown"].as_str().unwrap_or_default(),
        ),
        participants: array(&row["participants"]),
        candidates: array(row.get("actionItems").unwrap_or(&note["actionItems"])),
        reference: json!({"file": key}),
    }))
}

fn store_rows(path: &Path, account: &str) -> Result<Vec<Item>, Box<dyn std::error::Error>> {
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let snapshot = db.transaction()?;
    let exists = snapshot
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE name='ZRECORDINGSESSION'",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !exists {
        return Ok(vec![]);
    }
    let mut columns = snapshot.prepare("PRAGMA table_info(ZSTOREDSEGMENT)")?;
    let fk = columns
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .find(|name| {
            name.ends_with("SEGMENTS") && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .ok_or("unsupported SwiftData segment relationship")?;
    let mut segments = snapshot.prepare(&format!(
        "SELECT ZTEXT FROM ZSTOREDSEGMENT WHERE {fk}=?1 AND ZISFINAL=1 ORDER BY ZSTART,Z_PK"
    ))?;
    let mut sessions = snapshot.prepare(
        "SELECT s.Z_PK,s.ZDIRECTORYNAME,s.ZCREATEDAT,s.ZTITLE,s.ZPARTICIPANTSJSON,
                n.ZACTIONITEMSJSON,n.ZSUMMARYMARKDOWN,n.ZENHANCEDMARKDOWN
         FROM ZRECORDINGSESSION s LEFT JOIN ZSESSIONNOTE n ON n.Z_PK=s.ZNOTE
         WHERE s.ZSTATERAW='ready' ORDER BY s.ZUPDATEDAT,s.Z_PK",
    )?;
    let mut rows = sessions.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let pk: i64 = row.get(0)?;
        let id: String = row.get(1)?;
        let at: f64 = row.get(2)?;
        let title: Option<String> = row.get(3)?;
        let participants: Option<String> = row.get(4)?;
        let action_items: Option<String> = row.get(5)?;
        let summary: Option<String> = row.get(6)?;
        let enhanced: Option<String> = row.get(7)?;
        let transcript = segments
            .query_map([pk], |row| row.get::<_, Option<String>>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
        items.push(Item {
            account: account.into(),
            reference: json!({"store": account, "sessionId": id}),
            id,
            at: ((at + 978_307_200.0) * 1000.0) as i64,
            body: body(
                title.as_deref().unwrap_or_default(),
                &transcript,
                summary
                    .filter(|s| !s.is_empty())
                    .or(enhanced)
                    .as_deref()
                    .unwrap_or_default(),
            ),
            participants: serde_json::from_str(
                participants
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("[]"),
            )?,
            candidates: serde_json::from_str(
                action_items
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("[]"),
            )?,
        });
    }
    Ok(items)
}
