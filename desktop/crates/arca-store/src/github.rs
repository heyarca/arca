use std::collections::{BTreeMap, HashSet};

use arca_core::transport::{
    HeaderValue, HttpClient, HttpError, HttpRequest, HttpResponse, HttpTransport, Method,
    MethodPolicy, StatusCode, Url,
};
use serde::{Deserialize, de::DeserializeOwned};

use crate::{AttachmentRecord, RelayError, RelayRepository, store::Scope};

pub(crate) const JSON: &str = "application/vnd.github+json";
pub(crate) const RAW: &str = "application/vnd.github.raw+json";

#[derive(Clone)]
pub struct GitHubEndpoints {
    pub api: Url,
    pub web: Url,
}

impl Default for GitHubEndpoints {
    fn default() -> Self {
        Self {
            api: Url::parse("https://api.github.com").expect("GitHub API origin"),
            web: Url::parse("https://github.com").expect("GitHub web origin"),
        }
    }
}

pub(crate) struct GitHub {
    http: HttpClient,
    api: Url,
    pub(crate) device_code: Url,
    pub(crate) device_token: Url,
    pub(crate) device_verification: Url,
    pub(crate) client_id: Option<String>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct User {
    pub(crate) id: u64,
    pub(crate) login: String,
}

#[derive(Deserialize)]
pub(crate) struct Repository {
    pub(crate) id: u64,
    pub(crate) full_name: String,
    private: Option<bool>,
    visibility: Option<String>,
    default_branch: String,
}

impl Repository {
    fn is_private(&self) -> bool {
        self.private == Some(true) && self.visibility.as_deref() == Some("private")
    }
}

impl GitHub {
    pub(crate) fn new(
        client_id: Option<&str>,
        transport: impl HttpTransport + 'static,
        endpoints: GitHubEndpoints,
    ) -> Result<Self, RelayError> {
        if !is_http_origin(&endpoints.api) || !is_http_origin(&endpoints.web) {
            return Err(RelayError::Initialization);
        }
        let device_code = endpoint(&endpoints.web, &["login", "device", "code"]);
        let device_token = endpoint(&endpoints.web, &["login", "oauth", "access_token"]);
        let http = HttpClient::new(
            transport,
            MethodPolicy::read_only()
                .allow(Method::POST, device_code.clone())
                .allow(Method::POST, device_token.clone()),
        );
        Ok(Self {
            http,
            api: endpoints.api,
            device_code,
            device_token,
            device_verification: endpoint(&endpoints.web, &["login", "device"]),
            client_id: client_id
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned),
        })
    }

    pub(crate) fn api_path(&self, segments: &[&str]) -> Url {
        endpoint(&self.api, segments)
    }

    pub(crate) async fn send(
        &self,
        scope: Scope<'_>,
        request: HttpRequest,
    ) -> Result<HttpResponse, RelayError> {
        scope.check()?;
        let response = self.http.send(request).await;
        scope.check()?;
        let response = response.map_err(|error| match error {
            HttpError::RequestFailed => RelayError::Offline,
            HttpError::ResponseTooLarge => RelayError::ResponseTooLarge,
            _ => RelayError::Initialization,
        })?;
        if let Some(error) = rate_limit(&response) {
            return Err(error);
        }
        match response.status {
            StatusCode::UNAUTHORIZED => scope.refuse(RelayError::InvalidToken),
            StatusCode::FORBIDDEN => scope.refuse(RelayError::Forbidden),
            _ => Ok(response),
        }
    }

    pub(crate) async fn get(
        &self,
        scope: Scope<'_>,
        url: Url,
        token: &str,
        accept: &'static str,
    ) -> Result<HttpResponse, RelayError> {
        let mut request = HttpRequest::new(Method::GET, url);
        let mut authorization = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| RelayError::InvalidToken)?;
        authorization.set_sensitive(true);
        request.headers.insert("authorization", authorization);
        request
            .headers
            .insert("accept", HeaderValue::from_static(accept));
        request.headers.insert(
            "x-github-api-version",
            HeaderValue::from_static("2022-11-28"),
        );
        request
            .headers
            .insert("user-agent", HeaderValue::from_static("Arca Desktop"));
        request
            .headers
            .insert("cache-control", HeaderValue::from_static("no-cache"));
        self.send(scope, request).await
    }

    pub(crate) async fn user(&self, scope: Scope<'_>, token: &str) -> Result<User, RelayError> {
        let response = self
            .get(scope, self.api_path(&["user"]), token, JSON)
            .await?;
        let user: User = response_json(response)?;
        if user.id == 0 || user.login.is_empty() {
            return Err(RelayError::InvalidResponse);
        }
        Ok(user)
    }

    pub(crate) async fn verify_user(
        &self,
        scope: Scope<'_>,
        token: &str,
        id: u64,
        login: &str,
    ) -> Result<User, RelayError> {
        let user = self.user(scope, token).await?;
        if user.id != id || !user.login.eq_ignore_ascii_case(login) {
            return scope.refuse(RelayError::WrongAccount);
        }
        Ok(user)
    }

    pub(crate) async fn verify_attachment(
        &self,
        scope: Scope<'_>,
        record: &AttachmentRecord,
        token: &str,
    ) -> Result<(User, Option<Revision>), RelayError> {
        let user = self
            .verify_user(scope, token, record.account_id, &record.account_login)
            .await?;
        let repo = self
            .private_repository(scope, token, &record.repo_full_name)
            .await?;
        if repo.id != record.repo_id {
            return scope.refuse(RelayError::RepositoryUnavailable);
        }
        let revision = self.revision(scope, token, &repo).await?;
        scope.check()?;
        Ok((user, revision))
    }

    pub(crate) async fn private_repository(
        &self,
        scope: Scope<'_>,
        token: &str,
        full_name: &str,
    ) -> Result<Repository, RelayError> {
        let (owner, name) = repo_parts(full_name)?;
        let response = self
            .get(scope, self.api_path(&["repos", owner, name]), token, JSON)
            .await?;
        if response.status == StatusCode::NOT_FOUND {
            return scope.refuse(RelayError::RepositoryUnavailable);
        }
        let repository: Repository = response_json(response)?;
        if repository.id == 0 || !repository.full_name.eq_ignore_ascii_case(full_name) {
            return scope.refuse(RelayError::RepositoryUnavailable);
        }
        if !repository.is_private() {
            return scope.refuse(RelayError::PublicRepository);
        }
        Ok(repository)
    }

    pub(crate) async fn revision(
        &self,
        scope: Scope<'_>,
        token: &str,
        repo: &Repository,
    ) -> Result<Option<Revision>, RelayError> {
        let first = self.branch(scope, token, repo).await?;
        if !matches!(
            first.status,
            StatusCode::MOVED_PERMANENTLY | StatusCode::NOT_FOUND
        ) {
            return branch_revision(first).map(Some);
        }
        // Re-read trusted metadata rather than following a redirect Location.
        let current = self
            .private_repository(scope, token, &repo.full_name)
            .await?;
        if current.id != repo.id {
            return scope.refuse(RelayError::RepositoryUnavailable);
        }
        let branch = if current.default_branch != repo.default_branch {
            self.branch(scope, token, &current).await?
        } else {
            first
        };
        match branch.status {
            StatusCode::MOVED_PERMANENTLY => Err(RelayError::RevisionChanged),
            StatusCode::NOT_FOUND => self.empty_repository(scope, token, &current).await,
            _ => branch_revision(branch).map(Some),
        }
    }

    async fn empty_repository(
        &self,
        scope: Scope<'_>,
        token: &str,
        repo: &Repository,
    ) -> Result<Option<Revision>, RelayError> {
        let (owner, name) = repo_parts(&repo.full_name)?;
        let mut url = self.api_path(&["repos", owner, name, "commits"]);
        url.query_pairs_mut().append_pair("per_page", "1");
        let response = self.get(scope, url, token, JSON).await?;
        if response.status == StatusCode::CONFLICT
            && error_message(&response).is_some_and(|message| {
                message
                    .trim_end_matches('.')
                    .eq_ignore_ascii_case("Git Repository is empty")
            })
        {
            return Ok(None);
        }
        if response.status == StatusCode::NOT_FOUND {
            return scope.refuse(RelayError::RepositoryUnavailable);
        }
        require_success(response.status)?;
        Err(RelayError::RevisionChanged)
    }

    async fn branch(
        &self,
        scope: Scope<'_>,
        token: &str,
        repo: &Repository,
    ) -> Result<HttpResponse, RelayError> {
        let (owner, name) = repo_parts(&repo.full_name)?;
        let branch = &repo.default_branch;
        if branch.is_empty() || branch == "." || branch == ".." {
            return Err(RelayError::InvalidResponse);
        }
        let url = self.api_path(&["repos", owner, name, "branches", branch]);
        self.get(scope, url, token, JSON).await
    }

    pub(crate) async fn repositories(
        &self,
        scope: Scope<'_>,
        token: &str,
    ) -> Result<Vec<RelayRepository>, RelayError> {
        #[derive(Deserialize)]
        struct Installation {
            id: u64,
        }
        #[derive(Deserialize)]
        struct Installations {
            installations: Vec<Installation>,
        }
        #[derive(Deserialize)]
        struct Repositories {
            repositories: Vec<serde_json::Value>,
        }
        #[derive(Deserialize)]
        struct RepositoryListRow {
            full_name: Option<String>,
            private: Option<bool>,
            visibility: Option<String>,
        }

        let mut ids = self
            .pages(
                scope,
                token,
                &["user", "installations"],
                |page: Installations| page.installations,
            )
            .await?
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        let mut result = BTreeMap::new();
        for id in ids {
            let repos = self
                .pages(
                    scope,
                    token,
                    &["user", "installations", &id.to_string(), "repositories"],
                    |page: Repositories| page.repositories,
                )
                .await?;
            for repo in repos
                .into_iter()
                .filter_map(|row| serde_json::from_value::<RepositoryListRow>(row).ok())
            {
                if repo.private == Some(true)
                    && repo.visibility.as_deref() == Some("private")
                    && let Some(full_name) = repo.full_name.filter(|name| valid_repo(name))
                {
                    result.insert(
                        full_name.to_ascii_lowercase(),
                        RelayRepository { full_name },
                    );
                }
            }
        }
        scope.check()?;
        Ok(result.into_values().collect())
    }

    async fn pages<T: DeserializeOwned, Item>(
        &self,
        scope: Scope<'_>,
        token: &str,
        segments: &[&str],
        items: impl Fn(T) -> Vec<Item>,
    ) -> Result<Vec<Item>, RelayError> {
        let mut current = self.api_path(segments);
        current.query_pairs_mut().append_pair("per_page", "100");
        let mut visited = HashSet::new();
        let mut result = Vec::new();
        loop {
            if !visited.insert(current.clone()) {
                return Err(RelayError::InvalidResponse);
            }
            let response = self.get(scope, current.clone(), token, JSON).await?;
            require_success(response.status)?;
            let next = next_page(&response, &current)?;
            result.extend(items(response_json(response)?));
            let Some(next) = next else { return Ok(result) };
            current = next;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Revision {
    pub(crate) commit: String,
    pub(crate) tree: String,
}

fn branch_revision(response: HttpResponse) -> Result<Revision, RelayError> {
    #[derive(Deserialize)]
    struct Branch {
        commit: BranchCommit,
    }
    #[derive(Deserialize)]
    struct BranchCommit {
        sha: String,
        commit: Commit,
    }
    #[derive(Deserialize)]
    struct Commit {
        tree: Tree,
    }
    #[derive(Deserialize)]
    struct Tree {
        sha: String,
    }

    let Branch {
        commit: BranchCommit { sha, commit },
    } = response_json(response)?;
    if !valid_sha(&sha) || !valid_sha(&commit.tree.sha) {
        return Err(RelayError::InvalidResponse);
    }
    Ok(Revision {
        commit: sha,
        tree: commit.tree.sha,
    })
}

fn error_message(response: &HttpResponse) -> Option<String> {
    #[derive(Deserialize)]
    struct ErrorResponse {
        message: String,
    }
    serde_json::from_slice::<ErrorResponse>(&response.body)
        .ok()
        .map(|error| error.message)
}

fn rate_limit(response: &HttpResponse) -> Option<RelayError> {
    if !matches!(
        response.status,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) {
        return None;
    }
    let retry_after = response
        .headers
        .get("retry-after")
        .and_then(|value| value.to_str().ok());
    let exhausted = response
        .headers
        .get("x-ratelimit-remaining")
        .is_some_and(|value| value == "0");
    let message = || {
        error_message(response).is_some_and(|message| {
            let text = message.to_ascii_lowercase();
            text.contains("secondary rate limit") || text.contains("api rate limit exceeded")
        })
    };
    if response.status == StatusCode::TOO_MANY_REQUESTS
        || retry_after.is_some()
        || exhausted
        || message()
    {
        return Some(RelayError::RateLimited {
            retry_after_seconds: retry_after.and_then(|value| value.trim().parse().ok()),
        });
    }
    None
}

pub(crate) fn valid_sha(sha: &str) -> bool {
    sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn next_page(response: &HttpResponse, current: &Url) -> Result<Option<Url>, RelayError> {
    for header in response.headers.get_all("link") {
        let value = header.to_str().map_err(|_| RelayError::InvalidResponse)?;
        for link in value.split(',') {
            let Some((address, rel)) = link.split_once(';') else {
                continue;
            };
            if rel.trim() != "rel=\"next\"" {
                continue;
            }
            let address = address
                .trim()
                .strip_prefix('<')
                .and_then(|s| s.strip_suffix('>'))
                .ok_or(RelayError::InvalidResponse)?;
            let target = current
                .join(address)
                .map_err(|_| RelayError::InvalidResponse)?;
            if target.origin() != current.origin()
                || target.path() != current.path()
                || !target.username().is_empty()
                || target.password().is_some()
                || target.fragment().is_some()
            {
                return Err(RelayError::InvalidResponse);
            }
            return Ok(Some(target));
        }
    }
    Ok(None)
}

fn endpoint(origin: &Url, segments: &[&str]) -> Url {
    let mut url = origin.clone();
    url.path_segments_mut()
        .expect("HTTP origin")
        .pop_if_empty()
        .extend(segments);
    url
}

fn is_http_origin(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
}

pub(crate) fn valid_repo(full_name: &str) -> bool {
    repo_parts(full_name).is_ok()
}

pub(crate) fn repo_parts(full_name: &str) -> Result<(&str, &str), RelayError> {
    fn valid(part: &str) -> bool {
        !part.is_empty()
            && part.len() <= 100
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    }
    let (owner, name) = full_name
        .split_once('/')
        .ok_or(RelayError::RepositoryUnavailable)?;
    if !valid(owner) || !valid(name) {
        return Err(RelayError::RepositoryUnavailable);
    }
    Ok((owner, name))
}

pub(crate) fn require_success(status: StatusCode) -> Result<(), RelayError> {
    match status {
        StatusCode::UNAUTHORIZED => Err(RelayError::InvalidToken),
        StatusCode::FORBIDDEN => Err(RelayError::Forbidden),
        _ if status.is_success() => Ok(()),
        _ => Err(RelayError::Http {
            status: status.as_u16(),
        }),
    }
}

pub(crate) fn response_json<T: DeserializeOwned>(response: HttpResponse) -> Result<T, RelayError> {
    require_success(response.status)?;
    serde_json::from_slice(&response.body).map_err(|_| RelayError::InvalidResponse)
}
