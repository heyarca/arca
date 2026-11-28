use arca_core::transport::StatusCode;
use serde::Deserialize;

use crate::{
    AttachmentRecord, Meeting, MeetingList, MeetingRead, MeetingSummary, RelayError, RelayStore,
    Scoped,
    github::{GitHub, JSON, RAW, Revision, repo_parts, require_success, response_json, valid_sha},
    store::{MeetingCache, Scope},
    wire::{decode_session, decode_summary, parse_date, valid_uid},
};

const SESSION_DIRECTORY_LIMIT: usize = 1000;

struct Attached {
    record: AttachmentRecord,
    token: String,
}

#[derive(Deserialize)]
struct Tree {
    sha: String,
    truncated: bool,
    tree: Vec<TreeEntry>,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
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
            Err(error) => Err(error),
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
            Err(error) => Err(error),
        }
    }

    async fn fetch_list(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
    ) -> Result<(Option<Revision>, Vec<MeetingSummary>), RelayError> {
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
            let body = self
                .github
                .session_bytes(scope, attached, sha, &uid)
                .await?;
            meetings.push(decode_summary(&body, &uid)?);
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
        let body = self
            .github
            .session_bytes(scope, attached, &sha, uid)
            .await?;
        decode_session(&body, uid).map(Some)
    }
}

impl GitHub {
    async fn verified_revision(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
    ) -> Result<Option<Revision>, RelayError> {
        self.verify_attachment(scope, &attached.record, &attached.token)
            .await
            .map(|(_, revision)| revision)
    }

    async fn session_ids(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
        revision: &Revision,
    ) -> Result<Vec<String>, RelayError> {
        // Locate sessions in the commit's root metadata before reading file bytes.
        let root = self.tree(scope, attached, &revision.tree).await?;
        let mut sessions = root.into_iter().filter(|entry| entry.path == "sessions");
        let Some(directory) = sessions.next() else {
            return Ok(Vec::new());
        };
        if directory.kind != "tree" || directory.mode != "040000" || sessions.next().is_some() {
            return Err(RelayError::InvalidSessionsDirectory);
        }
        let entries = self.tree(scope, attached, &directory.sha).await?;
        if entries.len() >= SESSION_DIRECTORY_LIMIT {
            return Err(RelayError::DirectoryLimit);
        }
        let mut ids = Vec::new();
        for entry in entries {
            if entry.kind == "blob"
                && matches!(entry.mode.as_str(), "100644" | "100755")
                && let Some(uid) = entry
                    .path
                    .strip_suffix(".json")
                    .filter(|uid| valid_uid(uid))
            {
                ids.push(uid.to_owned());
            }
        }
        ids.sort_unstable();
        if ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(RelayError::InvalidResponse);
        }
        Ok(ids)
    }

    async fn tree(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
        sha: &str,
    ) -> Result<Vec<TreeEntry>, RelayError> {
        if !valid_sha(sha) {
            return Err(RelayError::InvalidResponse);
        }
        let (owner, repo) = repo_parts(&attached.record.repo_full_name)?;
        let url = self.api_path(&["repos", owner, repo, "git", "trees", sha]);
        let response = self.get(scope, url, &attached.token, JSON).await?;
        if response.status == StatusCode::NOT_FOUND {
            return scope.refuse(RelayError::RepositoryUnavailable);
        }
        let tree: Tree = response_json(response)?;
        if tree.sha != sha {
            return Err(RelayError::InvalidResponse);
        }
        if tree.truncated {
            return Err(RelayError::IncompleteTree);
        }
        Ok(tree.tree)
    }

    async fn session_bytes(
        &self,
        scope: Scope<'_>,
        attached: &Attached,
        revision: &Revision,
        uid: &str,
    ) -> Result<Vec<u8>, RelayError> {
        let current = self.verified_revision(scope, attached).await?;
        if current.as_ref() != Some(revision) {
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
        url.query_pairs_mut().append_pair("ref", &revision.commit);
        let response = self.get(scope, url, &attached.token, RAW).await?;
        if response.status == StatusCode::NOT_FOUND {
            return scope.refuse(RelayError::RepositoryUnavailable);
        }
        require_success(response.status)?;
        Ok(response.body)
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
