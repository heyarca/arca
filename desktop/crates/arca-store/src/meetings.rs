use arca_core::transport::StatusCode;
use serde::Deserialize;

use crate::{
    AttachmentRecord, Meeting, MeetingList, MeetingRead, MeetingSummary, RelayError, RelayStore,
    Scoped,
    github::{GitHub, JSON, RAW, repo_parts, require_success, response_json},
    store::{MeetingCache, Scope},
    wire::{decode_session, parse_date, valid_uid},
};

struct Attached {
    record: AttachmentRecord,
    token: String,
}

#[derive(Deserialize)]
struct ContentEntry {
    name: String,
    path: String,
    #[serde(rename = "type")]
    kind: String,
}

impl RelayStore {
    pub async fn list_meetings(&self) -> Result<Scoped<MeetingList>, RelayError> {
        let scope = self.scope()?;
        let attached = attachment(scope)?;
        match self.fetch_list(scope, &attached).await {
            Ok((revision, meetings)) => scope.publish(|state| {
                let result = as_list(&meetings);
                state.cache = Some(MeetingCache { revision, meetings });
                Ok(result)
            }),
            Err(RelayError::Offline) => scope.publish(|state| {
                Ok(MeetingList::Offline {
                    meetings: state.cache.as_ref().map(|cache| cache.meetings.clone()),
                })
            }),
            Err(error) => invalidate_cache(scope, error),
        }
    }

    pub async fn read_meeting(&self, uid: &str) -> Result<Scoped<MeetingRead>, RelayError> {
        let scope = self.scope()?;
        let attached = attachment(scope)?;
        if !valid_uid(uid) {
            return scope.scoped(MeetingRead::Missing);
        }
        match self.fetch_meeting(scope, &attached, uid).await {
            Ok(Some(meeting)) => scope.scoped(MeetingRead::Ready {
                meeting: Box::new(meeting),
            }),
            Ok(None) => scope.scoped(MeetingRead::Missing),
            Err(RelayError::Offline) => scope.scoped(MeetingRead::Offline),
            Err(error) => invalidate_cache(scope, error),
        }
    }

    async fn fetch_list(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
    ) -> Result<(Option<String>, Vec<MeetingSummary>), RelayError> {
        let revision = self.github.verified_revision(scope, attached).await?;
        let cached = scope.access(|state| {
            Ok(state
                .cache
                .as_ref()
                .filter(|cache| cache.revision == revision)
                .map(|cache| cache.meetings.clone()))
        })?;
        if let Some(meetings) = cached {
            return Ok((revision, meetings));
        }
        let Some(sha) = &revision else {
            return Ok((None, Vec::new()));
        };
        let ids = self.github.session_ids(scope, attached, sha).await?;
        let mut meetings = Vec::with_capacity(ids.len());
        for uid in ids {
            let meeting = self.github.session(scope, attached, sha, &uid).await?;
            meetings.push(meeting.summary);
        }
        meetings
            .sort_by_cached_key(|meeting| std::cmp::Reverse(parse_date(&meeting.created_at).ok()));
        Ok((revision, meetings))
    }

    async fn fetch_meeting(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
        uid: &str,
    ) -> Result<Option<Meeting>, RelayError> {
        let Some(sha) = self.github.verified_revision(scope, attached).await? else {
            return Ok(None);
        };
        let ids = self.github.session_ids(scope, attached, &sha).await?;
        if ids
            .binary_search_by(|listed| listed.as_str().cmp(uid))
            .is_err()
        {
            return Ok(None);
        }
        self.github
            .session(scope, attached, &sha, uid)
            .await
            .map(Some)
    }
}

impl GitHub {
    async fn verified_revision(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
    ) -> Result<Option<String>, RelayError> {
        self.verify_attachment(scope, &attached.record, &attached.token)
            .await
            .map(|(_, sha)| sha)
    }

    async fn session_ids(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
        sha: &str,
    ) -> Result<Vec<String>, RelayError> {
        let (owner, repo) = repo_parts(&attached.record.repo_full_name)?;
        let mut url = self.api_path(&["repos", owner, repo, "contents", "sessions"]);
        url.query_pairs_mut().append_pair("ref", sha);
        let response = self.get(scope, url, &attached.token, JSON).await?;
        if response.status == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        let entries: Vec<ContentEntry> = response_json(response)?;
        // GitHub's Contents API does not paginate past 1,000 directory entries.
        // Do not present a partial list as complete.
        if entries.len() >= 1000 {
            return Err(RelayError::DirectoryLimit);
        }
        let mut ids = Vec::new();
        for entry in entries {
            if entry.kind == "file"
                && entry.path == format!("sessions/{}", entry.name)
                && let Some(uid) = entry
                    .name
                    .strip_suffix(".json")
                    .filter(|uid| valid_uid(uid))
            {
                ids.push(uid.to_owned());
            }
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    async fn session(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
        sha: &str,
        uid: &str,
    ) -> Result<Meeting, RelayError> {
        let current = self.verified_revision(scope, attached).await?;
        if current.as_deref() != Some(sha) {
            return Err(RelayError::RevisionChanged);
        }
        let (owner, repo) = repo_parts(&attached.record.repo_full_name)?;
        let mut url = self.api_path(&[
            "repos",
            owner,
            repo,
            "contents",
            "sessions",
            &format!("{uid}.json"),
        ]);
        url.query_pairs_mut().append_pair("ref", sha);
        let response = self.get(scope, url, &attached.token, RAW).await?;
        require_success(response.status)?;
        decode_session(&response.body, uid)
    }
}

fn attachment(scope: Scope<'_>) -> Result<Attached, RelayError> {
    scope.access(|state| {
        let record = state.attachment.clone().ok_or(RelayError::NotAttached)?;
        let token = state
            .authorized
            .as_ref()
            .ok_or(RelayError::InvalidToken)?
            .token
            .clone();
        Ok(Attached { record, token })
    })
}

fn as_list(meetings: &[MeetingSummary]) -> MeetingList {
    if meetings.is_empty() {
        MeetingList::Empty
    } else {
        MeetingList::Ready {
            meetings: meetings.to_vec(),
        }
    }
}

fn invalidate_cache<T>(scope: Scope<'_>, error: RelayError) -> Result<Scoped<T>, RelayError> {
    scope.access(|state| {
        state.cache = None;
        Err(error)
    })
}
