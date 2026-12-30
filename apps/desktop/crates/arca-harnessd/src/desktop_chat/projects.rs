//! Projects: real folders the chat can work in, through the engine's own project records.
use super::*;
use arca_t3::{ProjectId, WorkspaceStrategy};
use std::os::unix::fs::MetadataExt;

#[derive(Deserialize, Default)]
pub(super) struct ListQuery {
    /// `1`: the projects taken off the list instead of the ones on it.
    #[serde(default)]
    archived: u8,
}

#[derive(Debug)]
pub(super) enum VisibleWorkspaceError {
    NotFound,
    RootUnavailable,
    Unavailable(Failure),
}

impl From<Failure> for VisibleWorkspaceError {
    fn from(failure: Failure) -> Self {
        Self::Unavailable(failure)
    }
}

impl IntoResponse for VisibleWorkspaceError {
    fn into_response(self) -> Response {
        match self {
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                Json(json!({"code":"notFound","message":"project not found"})),
            )
                .into_response(),
            Self::RootUnavailable => (
                StatusCode::CONFLICT,
                Json(json!({"code":"unavailable","message":"project folder unavailable"})),
            )
                .into_response(),
            Self::Unavailable(failure) => failure.into_response(),
        }
    }
}

/// Current workspace for a project that the desktop project picker can show.
pub(super) async fn visible_workspace(
    s: &App,
    id: &str,
) -> std::result::Result<String, VisibleWorkspaceError> {
    let scratch = json!(scratch_id(&s.rpc().await?).await?);
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    selected_workspace(&shell, &scratch, id).map(str::to_owned)
}

fn selected_workspace<'a>(
    shell: &'a Value,
    scratch: &Value,
    id: &str,
) -> std::result::Result<&'a str, VisibleWorkspaceError> {
    shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id && selectable_project(p, scratch))
        .and_then(|p| p["workspaceRoot"].as_str())
        .ok_or(VisibleWorkspaceError::NotFound)
}

async fn scratch_id(rpc: &T3Client) -> Result<String> {
    let scratch = rpc.unary("projects.ensureScratch", &json!({})).await?;
    scratch["projectId"]
        .as_str()
        .map(str::to_owned)
        .ok_or(Failure("invalid scratch project"))
}

/// Projects the person added, newest first. The scratch project behind plain chats is not one.
pub(super) async fn list(
    State(s): State<App>,
    axum::extract::Query(query): axum::extract::Query<ListQuery>,
) -> Result<Json<Value>> {
    let scratch = json!(scratch_id(&s.rpc().await?).await?);
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    Ok(Json(json!(if query.archived == 1 {
        archived_rows(&shell, &scratch)
    } else {
        rows(&shell, &scratch)
    })))
}

fn project_row(p: &Value) -> Value {
    let can_worktree = p["workspaceRoot"]
        .as_str()
        .and_then(worktree_branch)
        .is_some();
    json!({"id":p["id"],"title":p["title"],"workspaceRoot":p["workspaceRoot"],"createdAt":p["createdAt"],"canWorktree":can_worktree,
        "pinned":p["pinnedAt"].is_string(),"projectIcon":p["projectIcon"],
        "defaultModelSelection":p["defaultModelSelection"],"defaultThreadEnvMode":p["defaultThreadEnvMode"]})
}

/// Projects taken off the list (the engine keeps their threads and files), newest first.
fn archived_rows(shell: &Value, scratch: &Value) -> Vec<Value> {
    let mut rows = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["id"].as_str().is_some_and(|id| Some(id) != scratch.as_str()) && p["archivedAt"].is_string())
        .map(|p| json!({"id":p["id"],"title":p["title"],"workspaceRoot":p["workspaceRoot"],"createdAt":p["createdAt"],"archived":true}))
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| b["createdAt"].as_str().cmp(&a["createdAt"].as_str()));
    rows
}

pub(super) fn worktree_branch(root: &str) -> Option<String> {
    std::process::Command::new("git")
        .args(["-C", root, "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty() && b != "HEAD")
}

fn selectable_project(project: &Value, scratch: &Value) -> bool {
    project["id"]
        .as_str()
        .is_some_and(|id| Some(id) != scratch.as_str())
        && project["archivedAt"].is_null()
}

pub(super) fn rows(shell: &Value, scratch: &Value) -> Vec<Value> {
    let mut rows = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| selectable_project(p, scratch))
        .map(project_row)
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| b["createdAt"].as_str().cmp(&a["createdAt"].as_str()));
    rows
}

#[derive(Deserialize)]
pub(super) struct Add {
    path: String,
}

/// Adds a folder as a project, or returns the project that already has that folder.
pub(super) async fn add(State(s): State<App>, Json(input): Json<Add>) -> Result<Json<Value>> {
    let path = std::path::Path::new(&input.path);
    if !path.is_absolute() || !path.is_dir() {
        return Err(Failure("choose an existing folder"));
    }
    let root = path.canonicalize()?.to_string_lossy().into_owned();
    let rpc = s.rpc().await?;
    let scratch = json!(scratch_id(&rpc).await?);
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    if let Some(found) = rows(&shell, &scratch)
        .into_iter()
        .find(|p| p["workspaceRoot"] == root)
    {
        return Ok(Json(found));
    }
    if let Some(found) = archived_rows(&shell, &scratch)
        .into_iter()
        .find(|p| p["workspaceRoot"] == root)
    {
        rpc.unary(
            "projects.mutate",
            &json!({"type":"project.update","commandId":random_id(),"projectId":found["id"],"archived":false}),
        )
        .await?;
        let shell = s.engine().await?.read("/api/orchestration/shell").await?;
        return rows(&shell, &scratch)
            .into_iter()
            .find(|p| p["id"] == found["id"])
            .map(|p| Ok(Json(p)))
            .unwrap_or(Err(Failure("project restore did not complete")));
    }
    let title = path
        .file_name()
        .map_or_else(|| root.clone(), |n| n.to_string_lossy().into_owned());
    let p = rpc
        .unary(
            "projects.mutate",
            &json!({"type":"project.create","commandId":random_id(),"projectId":random_id(),
                "title":title,"workspaceRoot":root,"defaultModelSelection":null}),
        )
        .await?;
    Ok(Json(project_row(&p)))
}

#[derive(Deserialize)]
pub(super) struct Edit {
    title: Option<String>,
    path: Option<String>,
    /// Takes the project off the list; the engine keeps its threads and files.
    #[serde(default)]
    remove: bool,
    /// Puts a project taken off the list back.
    #[serde(default)]
    restore: bool,
    pinned: Option<bool>,
    /// An emoji or monogram shown beside the project; `clearIcon` goes back to the default.
    #[serde(rename = "projectIcon")]
    icon: Option<Value>,
    #[serde(default, rename = "clearIcon")]
    clear_icon: bool,
}

const ICON_COLORS: [&str; 18] = [
    "gray", "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky",
    "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];

/// A project icon the engine accepts, rebuilt field by field so nothing else reaches the command.
fn icon_value(icon: &Value) -> Result<Value> {
    let bad = || Failure("invalid project icon");
    match icon["kind"].as_str() {
        Some("emoji") => {
            let emoji = icon["emoji"].as_str().ok_or_else(bad)?.trim();
            if emoji.is_empty() || emoji.chars().count() > 32 || emoji.chars().any(char::is_control)
            {
                return Err(bad());
            }
            Ok(json!({"kind":"emoji","emoji":emoji}))
        }
        Some("monogram") => {
            let text = icon["text"].as_str().ok_or_else(bad)?;
            let color = icon["color"].as_str().ok_or_else(bad)?;
            if text.is_empty()
                || text.chars().count() > 4
                || !text.chars().all(char::is_alphanumeric)
                || !ICON_COLORS.contains(&color)
            {
                return Err(bad());
            }
            Ok(json!({"kind":"monogram","text":text,"color":color}))
        }
        _ => Err(bad()),
    }
}

/// Renames a project, points it at another folder, or takes it off the list (T3's project menu).
pub(super) async fn edit(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Edit>,
) -> Result<Json<Value>> {
    let rpc = s.rpc().await?;
    let scratch = json!(scratch_id(&rpc).await?);
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let known = rows(&shell, &scratch)
        .into_iter()
        .chain(archived_rows(&shell, &scratch))
        .any(|p| p["id"] == id);
    if !known {
        return Err(Failure("unknown project"));
    }
    let mut command = json!({"type":"project.update","commandId":random_id(),"projectId":id});
    if input.remove {
        command["archived"] = json!(true);
    } else if input.restore {
        command["archived"] = json!(false);
    }
    if let Some(pinned) = input.pinned {
        command["pinned"] = json!(pinned);
    }
    if input.clear_icon {
        command["projectIcon"] = Value::Null;
    } else if let Some(icon) = &input.icon {
        command["projectIcon"] = icon_value(icon)?;
    }
    if let Some(title) = input
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        command["title"] = json!(title.chars().take(80).collect::<String>());
    }
    if let Some(path) = input.path.as_deref() {
        let path = std::path::Path::new(path);
        if !path.is_absolute() || !path.is_dir() {
            return Err(Failure("choose an existing folder"));
        }
        command["workspaceRoot"] = json!(path.canonicalize()?.to_string_lossy());
    }
    if command.as_object().is_some_and(|o| o.len() == 3) {
        return Err(Failure("nothing to change"));
    }
    rpc.unary("projects.mutate", &command).await?;
    Ok(Json(json!({"id":id})))
}

#[derive(Deserialize)]
pub(super) struct NewProject {
    name: String,
}

/// A new empty Git project under the engine's own projects folder (T3 "New repo").
pub(super) async fn create_new(
    State(s): State<App>,
    Json(input): Json<NewProject>,
) -> Result<Json<Value>> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 200 || name.chars().any(char::is_control) {
        return Err(Failure("invalid project name"));
    }
    let made = s
        .rpc()
        .await?
        .unary("projects.createNew", &json!({"name":name}))
        .await?;
    Ok(Json(
        json!({"id":made["projectId"],"workspaceRoot":made["workspaceRoot"],"commitError":made["commitError"]}),
    ))
}

#[derive(Deserialize)]
pub(super) struct CloneInput {
    url: String,
    /// The folder the repository goes into; it gets a folder named like the repository.
    parent: String,
}

/// The repository name a clone URL ends in, as a safe folder name.
fn clone_name(url: &str) -> Option<String> {
    let tail = url.trim_end_matches('/').rsplit(['/', ':']).next()?;
    let name = tail.strip_suffix(".git").unwrap_or(tail);
    let ok = !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    ok.then(|| name.to_owned())
}

/// Only https and ssh remotes, so a URL can never name a local path, an option or a helper transport.
fn clone_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("ssh://git@"))
        .or_else(|| url.strip_prefix("git@"));
    url.len() <= 512
        && rest.is_some_and(|r| !r.is_empty() && !r.starts_with(['-', '/']))
        && url
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"\\'\"`$;|&<>(){}".contains(&b))
}

/// Clones a repository into a new folder and adds it as a project (T3 "Clone repository").
pub(super) async fn clone_repo(
    State(s): State<App>,
    Json(input): Json<CloneInput>,
) -> Result<Json<Value>> {
    let url = input.url.trim();
    let (true, Some(name)) = (clone_url(url), clone_name(url)) else {
        return Err(Failure("enter an https or ssh repository address"));
    };
    let parent = std::path::Path::new(&input.parent);
    if !parent.is_absolute() || !parent.is_dir() {
        return Err(Failure("choose an existing folder"));
    }
    let destination = parent.canonicalize()?.join(&name);
    if destination.exists() {
        return Err(Failure("that folder already exists"));
    }
    let id = random_id();
    let started = s
        .rpc()
        .await?
        .unary(
            "projectClone.start",
            &json!({"projectId":id,"title":name,"createdAt":threads::iso_now(),
                "remoteUrl":url,"destinationPath":destination.to_string_lossy()}),
        )
        .await?;
    Ok(Json(
        json!({"id":started["projectId"],"title":name,"workspaceRoot":started["cwd"]}),
    ))
}

/// Turns a plain (scratch) chat's folder into a project and moves the chat into it.
pub(super) async fn from_thread(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    if briefing::is_reserved(&id) || !valid_thread_id(&id) {
        return Err(Failure("unknown chat thread"));
    }
    s.require_visible(&id)?;
    let made = s
        .rpc()
        .await?
        .unary("projects.createFromThread", &json!({"threadId":id}))
        .await?;
    Ok(Json(json!({"id":made["projectId"]})))
}

/// The project a new chat runs in and how: the project folder itself, or a new worktree of it
/// off a local branch (the checked-out one unless `base_ref` names another). Without a project
/// the chat runs in the scratch folder.
pub(super) async fn workspace(
    s: &App,
    rpc: &T3Client,
    project: Option<&str>,
    worktree: bool,
    base_ref: Option<&str>,
    existing: Option<&str>,
) -> Result<(ProjectId, LaunchWorkspace)> {
    let Some(id) = project else {
        return Ok((
            ProjectId::new(scratch_id(rpc).await?),
            LaunchWorkspace::new(WorkspaceStrategy::Root { branch: None }),
        ));
    };
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let p = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id)
        .ok_or(Failure("unknown project"))?;
    let project = ProjectId::new(id);
    if !worktree {
        return Ok((
            project,
            LaunchWorkspace::new(WorkspaceStrategy::Root { branch: None }),
        ));
    }
    let root = p["workspaceRoot"]
        .as_str()
        .ok_or(Failure("unknown project"))?;
    // Reuse a worktree the engine lists for this project (T3 "existing worktree").
    if let Some(path) = existing {
        let refs = super::git::local_refs(rpc, root).await?;
        return Ok((project, select_existing_worktree(&refs, root, path)?));
    }
    let branch = match base_ref {
        None => {
            worktree_branch(root).ok_or(Failure("a worktree needs a Git folder on a branch"))?
        }
        Some(want) => {
            let refs = super::git::local_refs(rpc, root).await?;
            listed_branch(&refs, want)
                .ok_or(Failure("choose a local branch of this project"))?
                .to_owned()
        }
    };
    Ok((
        project,
        LaunchWorkspace::new(WorkspaceStrategy::Worktree {
            base_ref: branch,
            branch: None,
            start_from_origin: None,
        }),
    ))
}

fn select_existing_worktree(refs: &Value, root: &str, path: &str) -> Result<LaunchWorkspace> {
    const CHOOSE_CHECKOUT: &str = "choose a worktree of this project";
    let project_root = CheckoutIdentity::read(root).ok_or(Failure(CHOOSE_CHECKOUT))?;
    let selected = CheckoutIdentity::read(path).ok_or(Failure(CHOOSE_CHECKOUT))?;
    if selected == project_root {
        return Err(Failure(CHOOSE_CHECKOUT));
    }
    let listed = worktrees(refs, root);
    let found = listed
        .iter()
        .filter_map(|w| w["path"].as_str())
        .find(|path| CheckoutIdentity::read(path).as_ref() == Some(&selected))
        .ok_or(Failure(CHOOSE_CHECKOUT))?;
    Ok(LaunchWorkspace {
        strategy: WorkspaceStrategy::ExistingWorktree {
            worktree_path: found.to_owned(),
            branch: None,
        },
        selected: Some(selected),
    })
}

/// The project's other worktrees as the engine lists them: each local branch checked out
/// somewhere other than the project folder.
fn worktrees(refs: &Value, root: &str) -> Vec<Value> {
    let root = canonical(root);
    refs["refs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["isRemote"] != true)
        .filter_map(|r| {
            let path = r["worktreePath"].as_str()?;
            (canonical(path) != root).then(|| json!({"branch":r["name"],"path":path}))
        })
        .collect()
}

// An empty record quarantines a launch even if either process restarts mid-setup.
// A completed record binds workspace access to the path the engine confirmed.
fn worktree_record(state: &std::path::Path, id: &str) -> PathBuf {
    state.join("isolated-threads").join(id)
}

fn record_worktree(state: &std::path::Path, id: &str, path: &str) -> Result<()> {
    use std::io::Write;

    let directory = state.join("isolated-threads");
    std::fs::create_dir_all(&directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(&directory)?;
    temp.write_all(path.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(worktree_record(state, id))
        .map_err(|e| e.error)?;
    std::fs::File::open(&directory)?.sync_all()?;
    std::fs::File::open(state)?.sync_all()?;
    Ok(())
}

const PENDING: &str = "worktree setup did not complete";
const UNAVAILABLE: &str = "the isolated worktree is unavailable";
// NUL cannot occur in a directory path, so existing path-only records remain unambiguous.
const BINDING_PREFIX: char = '\0';

#[derive(serde::Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct CheckoutIdentity {
    canonical_path: PathBuf,
    device: u64,
    inode: u64,
}

impl CheckoutIdentity {
    fn read(path: &str) -> Option<Self> {
        let canonical_path = std::path::Path::new(path).canonicalize().ok()?;
        let metadata = canonical_path.metadata().ok()?;
        metadata.is_dir().then(|| Self {
            canonical_path,
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }
}

#[derive(serde::Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Binding {
    Reused {
        path: String,
        checkout: CheckoutIdentity,
    },
    Split {
        path: String,
        checkout: CheckoutIdentity,
        group: String,
    },
}

impl Binding {
    fn read(record: &str) -> Result<Option<Self>> {
        record
            .strip_prefix(BINDING_PREFIX)
            .map(|value| serde_json::from_str(value).map_err(|_| Failure(PENDING)))
            .transpose()
    }

    fn require_path(&self, thread: &Value) -> Result<()> {
        let (path, checkout) = match self {
            Self::Reused { path, checkout } | Self::Split { path, checkout, .. } => {
                (path, checkout)
            }
        };
        if thread["worktreePath"] != *path
            || CheckoutIdentity::read(path).as_ref() != Some(checkout)
        {
            return Err(Failure(UNAVAILABLE));
        }
        Ok(())
    }
}

fn group_marker(state: &std::path::Path, group: &str) -> PathBuf {
    state.join("isolated-threads").join("groups").join(group)
}

pub(super) fn require_group_committed(state: &std::path::Path, group: &str) -> Result<()> {
    if !valid_thread_id(group) || !group_marker(state, group).is_file() {
        return Err(Failure(PENDING));
    }
    Ok(())
}

fn read_worktree_record(state: &std::path::Path, id: &str) -> Result<Option<String>> {
    if !valid_thread_id(id) {
        return Err(Failure("unknown chat thread"));
    }
    match std::fs::read_to_string(worktree_record(state, id)) {
        Ok(record) if record.is_empty() => Err(Failure(PENDING)),
        Ok(record) => Ok(Some(record)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn require_split_admitted(state: &std::path::Path, id: &str) -> Result<()> {
    if let Some(record) = read_worktree_record(state, id)?
        && let Some(Binding::Split { group, .. }) = Binding::read(&record)?
    {
        require_group_committed(state, &group)?;
    }
    Ok(())
}

pub(super) fn require_worktree(state: &std::path::Path, id: &str, thread: &Value) -> Result<()> {
    let Some(record) = read_worktree_record(state, id)? else {
        return Ok(());
    };
    if let Some(binding) = Binding::read(&record)? {
        if let Binding::Split { group, .. } = &binding {
            require_group_committed(state, group)?;
        }
        return binding.require_path(thread);
    }
    if thread["worktreePath"] != record || !std::path::Path::new(&record).is_dir() {
        return Err(Failure(UNAVAILABLE));
    }
    Ok(())
}

pub(super) struct LaunchWorkspace {
    strategy: WorkspaceStrategy,
    selected: Option<CheckoutIdentity>,
}

impl LaunchWorkspace {
    fn new(strategy: WorkspaceStrategy) -> Self {
        Self {
            strategy,
            selected: None,
        }
    }
}

pub(super) struct LaunchThread<'a> {
    pub thread_id: &'a str,
    pub project: ProjectId,
    pub title: &'a str,
    pub model: &'a Value,
    pub runtime_mode: &'a str,
    pub interaction_mode: &'a str,
    pub workspace: LaunchWorkspace,
}

pub(super) struct ProtectedLaunches<'a> {
    app: &'a App,
    rpc: &'a T3Client,
    setup_timeout: Duration,
    pending: Vec<String>,
    group: Option<String>,
}

impl<'a> ProtectedLaunches<'a> {
    pub(super) fn new(app: &'a App, rpc: &'a T3Client) -> Self {
        Self {
            app,
            rpc,
            setup_timeout: Duration::from_secs(120),
            pending: Vec::new(),
            group: None,
        }
    }

    pub(super) fn for_split(app: &'a App, rpc: &'a T3Client) -> Self {
        // A retry of the same card must not inherit an earlier attempt's marker.
        Self {
            group: Some(random_id()),
            ..Self::new(app, rpc)
        }
    }

    pub(super) fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    pub(super) async fn prepare(&mut self, launch: LaunchThread<'_>) -> Result<Value> {
        self.prepare_classified(launch)
            .await
            .map_err(super::turns::NoteAttempt::failure)
    }

    pub(super) async fn prepare_classified(
        &mut self,
        launch: LaunchThread<'_>,
    ) -> std::result::Result<Value, super::turns::NoteAttempt> {
        use super::turns::NoteAttempt;
        let id = launch.thread_id;
        if !valid_thread_id(id) {
            return Err(Failure("unknown chat thread").into());
        }
        let LaunchWorkspace { strategy, selected } = launch.workspace;
        let expected = match &strategy {
            WorkspaceStrategy::Root { .. } if self.group.is_some() => {
                return Err(Failure(PENDING).into());
            }
            WorkspaceStrategy::Root { .. } | WorkspaceStrategy::Worktree { .. } => None,
            WorkspaceStrategy::ExistingWorktree { .. } => {
                Some(selected.ok_or(Failure(UNAVAILABLE))?)
            }
        };
        if !matches!(strategy, WorkspaceStrategy::Root { .. }) {
            record_worktree(&self.app.state, id, "")?;
            self.pending.push(id.to_owned());
        }
        let launched = self
            .rpc
            .unary(
                "orchestration.launchThread",
                &json!({
                    "commandId": random_id(),
                    "threadId": id,
                    "projectId": launch.project,
                    "title": launch.title,
                    "modelSelection": launch.model,
                    "runtimeMode": launch.runtime_mode,
                    "interactionMode": launch.interaction_mode,
                    "workspaceStrategy": strategy,
                    "creationSource": "web",
                }),
            )
            .await
            .map_err(NoteAttempt::engine)?;
        let projection = match &strategy {
            WorkspaceStrategy::Root { .. } => return Ok(launched["projection"].clone()),
            WorkspaceStrategy::Worktree { .. } => {
                await_worktree(self.app, self.rpc, id, self.setup_timeout).await?
            }
            WorkspaceStrategy::ExistingWorktree { .. } => {
                let projection = &launched["projection"];
                if projection["thread"]["id"] != id {
                    return Err(Failure("worktree is not attached to the thread").into());
                }
                projection.clone()
            }
        };
        let path = projection["thread"]["worktreePath"]
            .as_str()
            .filter(|path| !path.is_empty())
            .ok_or(Failure("worktree is not attached to the thread"))?;
        if expected.is_some() || self.group.is_some() {
            let checkout = CheckoutIdentity::read(path).ok_or(Failure(UNAVAILABLE))?;
            if expected
                .as_ref()
                .is_some_and(|expected| *expected != checkout)
            {
                return Err(Failure("worktree is not attached to the thread").into());
            }
            let path = path.to_owned();
            let binding = match &self.group {
                Some(group) => Binding::Split {
                    path,
                    checkout,
                    group: group.clone(),
                },
                None => Binding::Reused { path, checkout },
            };
            let value = serde_json::to_string(&binding)
                .map_err(|_| Failure("cannot encode worktree binding"))?;
            record_worktree(&self.app.state, id, &format!("{BINDING_PREFIX}{value}"))?;
        } else {
            record_worktree(&self.app.state, id, path)?;
        }
        Ok(projection)
    }

    pub(super) async fn revalidate_split(&self) -> Result<()> {
        for id in &self.pending {
            let projection = self.app.projection(id).await?;
            let record = read_worktree_record(&self.app.state, id)?.ok_or(Failure(PENDING))?;
            let binding = Binding::read(&record)?.ok_or(Failure(PENDING))?;
            if !matches!(&binding, Binding::Split { group, .. } if Some(group) == self.group.as_ref())
            {
                return Err(Failure(PENDING));
            }
            binding.require_path(&projection["thread"])?;
        }
        Ok(())
    }

    /// A single rename admits every prepared member, after the caller saves the run.
    pub(super) fn commit_split(&self) -> Result<()> {
        let group = self.group.as_deref().ok_or(Failure(PENDING))?;
        let path = group_marker(&self.app.state, group);
        let directory = path.parent().expect("group marker directory");
        std::fs::create_dir_all(directory)?;
        std::fs::File::open(directory.parent().expect("isolation directory"))?.sync_all()?;
        let directory_handle = std::fs::File::open(directory)?;
        let temp = tempfile::NamedTempFile::new_in(directory)?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|e| e.error)?;
        // The marker is already visible; a directory sync error cannot undo admission.
        // Losing the marker on power loss leaves members refused, not prematurely admitted.
        if let Err(error) = directory_handle.sync_all() {
            eprintln!("Arca chat: could not sync split commitment: {error}");
        }
        Ok(())
    }

    pub(super) async fn finish<T, E>(
        self,
        outcome: std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        if outcome.is_err() {
            for id in &self.pending {
                if !std::fs::read_to_string(worktree_record(&self.app.state, id))
                    .is_ok_and(|path| path.is_empty())
                    && let Err(error) = record_worktree(&self.app.state, id, "")
                {
                    eprintln!(
                        "Arca chat: could not quarantine worktree launch {id}: {}",
                        error.0
                    );
                }
            }
            futures_util::future::join_all(
                self.pending
                    .iter()
                    .map(|id| retire_unprepared(self.rpc, id)),
            )
            .await;
        }
        outcome
    }
}

/// The engine accepts a launch before checkout and workspace setup finish. Hold the
/// first send until the engine reports success and the isolated path is bound.
async fn await_worktree(
    s: &App,
    rpc: &T3Client,
    id: &str,
    setup_timeout: Duration,
) -> Result<Value> {
    tokio::time::timeout(setup_timeout, async {
        let mut stream = rpc
            .stream("subscribeWorktreeSetup", &json!({"threadId":id}))
            .await?;
        while let Some(setup) = stream.next().await {
            let setup = setup?;
            match setup["phase"].as_str() {
                Some("done") => {
                    let projection = s.projection(id).await?;
                    let path = setup["worktreePath"]
                        .as_str()
                        .filter(|path| !path.is_empty())
                        .ok_or(Failure("worktree setup finished without a checkout"))?;
                    if projection["thread"]["worktreePath"] != path
                        || !std::path::Path::new(path).is_dir()
                    {
                        return Err(Failure("worktree is not attached to the thread"));
                    }
                    return Ok(projection);
                }
                Some("failed" | "cancelled") => return Err(Failure("worktree setup failed")),
                _ => {}
            }
        }
        Err(Failure("worktree setup stream closed"))
    })
    .await
    .map_err(|_| Failure("worktree setup timed out"))?
}

async fn retire_unprepared(rpc: &T3Client, id: &str) {
    for (tag, payload) in [
        ("worktreeSetup.cancel", json!({"threadId":id})),
        (
            "orchestration.dispatchCommand",
            json!({"type":"thread.delete","commandId":random_id(),"threadId":id,"onlyIfUnused":true}),
        ),
    ] {
        if !matches!(
            tokio::time::timeout(Duration::from_secs(5), rpc.unary(tag, &payload)).await,
            Ok(Ok(_))
        ) {
            eprintln!("Arca chat: retirement of worktree launch {id} did not complete {tag}");
        }
    }
}

/// `want` only if the engine listed it as a local branch, so caller text never reaches git.
fn listed_branch<'a>(refs: &'a Value, want: &str) -> Option<&'a str> {
    super::git::local_names(refs)
        .into_iter()
        .find(|name| *name == want)
}

/// Worktree folders any thread holds, archived ones included (the live shell drops archived
/// threads), compared by canonical path. None when the archived list can't be read: callers then
/// treat every worktree as in use rather than risk deleting an archived thread's folder.
async fn worktrees_in_use(rpc: &T3Client, shell: &Value) -> Option<Vec<String>> {
    let archived = rpc
        .unary("orchestration.getArchivedShellSnapshot", &json!({}))
        .await
        .ok()?;
    Some(used_worktrees(&[shell, &archived]))
}

fn used_worktrees(snapshots: &[&Value]) -> Vec<String> {
    snapshots
        .iter()
        .flat_map(|v| v["threads"].as_array().into_iter().flatten())
        .filter_map(|t| t["worktreePath"].as_str())
        .map(canonical)
        .collect()
}

fn canonical(path: &str) -> String {
    std::fs::canonicalize(path)
        .map_or_else(|_| path.to_owned(), |p| p.to_string_lossy().into_owned())
}

/// The local branches a new worktree can start from, and the checked-out one.
pub(super) async fn branches(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let root = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id)
        .and_then(|p| p["workspaceRoot"].as_str())
        .ok_or(Failure("unknown project"))?;
    let rpc = s.rpc().await?;
    let refs = super::git::local_refs(&rpc, root).await?;
    let mut list = super::git::branch_list(&refs);
    // Worktrees no thread uses (archived threads count) can be reused or cleaned up.
    let used = worktrees_in_use(&rpc, &shell).await;
    list["worktrees"] = json!(
        worktrees(&refs, root)
            .into_iter()
            .map(|mut w| {
                let path = canonical(w["path"].as_str().unwrap_or_default());
                w["inUse"] = json!(used.as_ref().is_none_or(|u| u.contains(&path)));
                w
            })
            .collect::<Vec<_>>()
    );
    Ok(Json(list))
}

/// `POST /v3/chat/projects/{id}/worktrees/cleanup`: removes this project's worktrees that no
/// thread uses and that hold nothing uncommitted (T3 "clean up now"). Dirty ones stay and are named.
pub(super) async fn cleanup_worktrees(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let root = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id && p["archivedAt"].is_null())
        .and_then(|p| p["workspaceRoot"].as_str())
        .ok_or(Failure("unknown project"))?
        .to_owned();
    let rpc = s.rpc().await?;
    let refs = super::git::local_refs(&rpc, &root).await?;
    let used = worktrees_in_use(&rpc, &shell).await.ok_or(Failure(
        "could not read archived chats; nothing was removed",
    ))?;
    let (mut removed, mut kept) = (vec![], vec![]);
    for w in worktrees(&refs, &root) {
        let path = w["path"].as_str().unwrap_or_default().to_owned();
        if used.contains(&canonical(&path)) {
            continue;
        }
        if !worktree_clean(&path) {
            kept.push(path);
            continue;
        }
        match rpc
            .unary("vcs.removeWorktree", &json!({"cwd":root,"path":path}))
            .await
        {
            Ok(_) => removed.push(path),
            Err(_) => kept.push(path),
        }
    }
    Ok(Json(json!({"removed":removed,"kept":kept})))
}

/// Whether `git status` shows nothing to lose in the worktree. Unreadable counts as not clean.
fn worktree_clean(path: &str) -> bool {
    std::process::Command::new("git")
        .args(["-C", path, "status", "--porcelain", "--untracked-files=all"])
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.is_empty())
}

/// After a thread is deleted: takes down the worktree it owned unless it holds uncommitted work
/// or another thread still uses it. Returns the path when the worktree stays.
pub(super) async fn drop_worktree(
    s: &App,
    rpc: &T3Client,
    project: &Value,
    path: &str,
) -> Option<String> {
    let keep = || Some(path.to_owned());
    if !std::path::Path::new(path).exists() {
        return None;
    }
    let shell = match s.engine().await {
        Ok(engine) => engine.read("/api/orchestration/shell").await.ok(),
        Err(_) => None,
    };
    let Some(shell) = shell else {
        return keep();
    };
    let in_use = shell["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| t["worktreePath"] == path);
    let root = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == *project)
        .and_then(|p| p["workspaceRoot"].as_str());
    let (Some(root), false) = (root, in_use) else {
        return keep();
    };
    if root == path || !worktree_clean(path) {
        return keep();
    }
    match rpc
        .unary("vcs.removeWorktree", &json!({"cwd":root,"path":path}))
        .await
    {
        Ok(_) => None,
        Err(_) => keep(),
    }
}

/// Files the agent changed in this thread, summed over its checkpoints.
// ponytail: per-checkpoint summaries summed; a file edited back and forth over-counts. Use the
// full-thread diff numstat if exact totals matter.
pub(super) fn changes(p: &Value) -> Value {
    let mut files: Vec<(String, u64, u64)> = vec![];
    for c in p["checkpoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["status"] == "ready")
    {
        for f in c["files"].as_array().into_iter().flatten() {
            let Some(path) = f["path"].as_str() else {
                continue;
            };
            let (a, d) = (
                f["additions"].as_u64().unwrap_or(0),
                f["deletions"].as_u64().unwrap_or(0),
            );
            match files.iter_mut().find(|(p, ..)| p == path) {
                Some(row) => {
                    row.1 += a;
                    row.2 += d;
                }
                None => files.push((path.to_owned(), a, d)),
            }
        }
    }
    json!(
        files
            .into_iter()
            .map(|(path, a, d)| json!({"path":path,"additions":a,"deletions":d}))
            .collect::<Vec<_>>()
    )
}

pub(super) fn last_turn(p: &Value) -> Option<u64> {
    let completed: std::collections::HashSet<_> = p["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["status"] == "completed")
        .filter_map(|r| r["id"].as_str())
        .collect();
    p["checkpoints"]
        .as_array()?
        .iter()
        .filter(|c| {
            c["status"] == "ready" && c["runId"].as_str().is_some_and(|id| completed.contains(id))
        })
        .filter_map(|c| c["appRunOrdinal"].as_u64())
        .max()
}

/// Whether the thread lives in the scratch project behind plain chats (`scratch` is the engine's
/// `projects.ensureScratch` answer, or None when it could not be read).
pub(super) fn in_scratch(p: &Value, scratch: Option<&Value>) -> bool {
    scratch.is_some_and(|s| !s["projectId"].is_null() && s["projectId"] == p["thread"]["projectId"])
}

/// A turn after the last readable snapshot whose own snapshot failed (`error`): files may have
/// changed unrecorded. `missing` is not a failure: the engine says that for a folder Git doesn't
/// track, where there are no changes to read at all.
pub(super) fn missing_changes(p: &Value) -> bool {
    let ready = last_turn(p);
    p["checkpoints"].as_array().into_iter().flatten().any(|c| {
        c["status"] == "error"
            && c["appRunOrdinal"]
                .as_u64()
                .is_some_and(|n| ready.is_none_or(|last| n > last))
    })
}

/// The folder the thread works in: its worktree, or its project's folder.
pub(super) async fn folder(s: &App, p: &Value) -> Result<String> {
    if let Some(w) = p["thread"]["worktreePath"].as_str() {
        return Ok(w.to_owned());
    }
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == p["thread"]["projectId"])
        .and_then(|x| x["workspaceRoot"].as_str())
        .map(str::to_owned)
        .ok_or(Failure("unknown project"))
}

/// Opens the thread's folder in the first editor the engine finds on this Mac.
pub(super) async fn open_editor(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    let cwd = folder(&s, &p).await?;
    let rpc = s.rpc().await?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let editor = cfg["availableEditors"][0]
        .as_str()
        .ok_or(Failure("no editor found on this Mac"))?;
    rpc.unary(
        "shell.openInEditor",
        &json!({"cwd":cwd,"editor":editor,"position":{}}),
    )
    .await?;
    Ok(Json(json!({"editor":editor})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn skill_links_refuse_scratch_archived_and_unknown_project_ids() {
        let shell = json!({"projects":[
            {"id":"normal","workspaceRoot":"/normal","archivedAt":null},
            {"id":"scratch","workspaceRoot":"/scratch","archivedAt":null},
            {"id":"archived","workspaceRoot":"/archived","archivedAt":"2000-01-01"},
        ]});
        assert_eq!(
            selected_workspace(&shell, &json!("scratch"), "normal").unwrap(),
            "/normal"
        );
        for id in ["scratch", "archived", "unknown", "/normal"] {
            let response = selected_workspace(&shell, &json!("scratch"), id)
                .unwrap_err()
                .into_response();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{id}");
            let body = axum::body::to_bytes(response.into_body(), 256)
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({"code":"notFound","message":"project not found"})
            );
        }
    }

    #[test]
    fn project_icons_and_clone_addresses_are_rebuilt_from_checked_parts() {
        assert_eq!(
            icon_value(&json!({"kind":"emoji","emoji":" 🚀 ","extra":1})).unwrap(),
            json!({"kind":"emoji","emoji":"🚀"})
        );
        assert_eq!(
            icon_value(&json!({"kind":"monogram","text":"Ar","color":"orange"})).unwrap(),
            json!({"kind":"monogram","text":"Ar","color":"orange"})
        );
        for bad in [
            json!({"kind":"emoji","emoji":""}),
            json!({"kind":"emoji","emoji":"a\nb"}),
            json!({"kind":"monogram","text":"Ar","color":"chartreuse"}),
            json!({"kind":"monogram","text":"A b","color":"red"}),
            json!({"kind":"lucide","name":"x","color":"red"}),
            json!({}),
        ] {
            assert!(icon_value(&bad).is_err(), "{bad}");
        }
        for good in [
            "https://github.com/a/b.git",
            "git@github.com:a/b.git",
            "ssh://git@host/a/b",
        ] {
            assert!(clone_url(good), "{good}");
        }
        for bad in [
            "/tmp/repo",
            "--upload-pack=x",
            "ext::sh -c x",
            "file:///a/b",
            "https://",
            "https://a/b c",
            "https://a/b;ls",
            "-oProxyCommand=x",
        ] {
            assert!(!clone_url(bad), "{bad}");
        }
        assert_eq!(
            clone_name("https://github.com/a/b.git").as_deref(),
            Some("b")
        );
        assert_eq!(
            clone_name("git@github.com:a/my-repo").as_deref(),
            Some("my-repo")
        );
        assert_eq!(clone_name("https://github.com/a/..").as_deref(), None);
    }

    #[test]
    fn malformed_project_ids_are_not_selectable_or_restorable() {
        let shell = json!({"projects":[
            {"title":"missing","archivedAt":null},
            {"id":17,"archivedAt":null},
            {"archivedAt":"2026-01-01"},
            {"id":17,"archivedAt":"2026-01-01"},
            {"id":"live","archivedAt":null},
            {"id":"old","archivedAt":"2026-01-01"}
        ]});
        assert_eq!(rows(&shell, &json!("scratch")).len(), 1);
        assert_eq!(archived_rows(&shell, &json!("scratch")).len(), 1);
    }

    #[test]
    fn archived_projects_list_apart_and_rows_carry_pin_and_icon() {
        let shell = json!({"projects":[
            {"id":"a","title":"A","workspaceRoot":"/a","createdAt":"1","archivedAt":null,"pinnedAt":"2026-12-03T00:00:00Z","projectIcon":{"kind":"emoji","emoji":"🚀"}},
            {"id":"b","title":"B","workspaceRoot":"/b","createdAt":"2","archivedAt":"2026-12-03T00:00:00Z"},
            {"id":"scratch","title":"S","workspaceRoot":"/s","createdAt":"3","archivedAt":"2026-12-03T00:00:00Z"}]});
        let scratch = json!("scratch");
        let live = rows(&shell, &scratch);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0]["pinned"], true);
        assert_eq!(live[0]["projectIcon"]["emoji"], "🚀");
        let archived = archived_rows(&shell, &scratch);
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0]["id"], "b");
    }

    #[test]
    fn only_listed_worktrees_outside_the_project_folder_can_be_reused() {
        let refs = json!({"refs":[
            {"name":"main","current":true,"worktreePath":"/repo"},
            {"name":"fix","current":false,"worktreePath":"/wt/fix"},
            {"name":"idle","current":false,"worktreePath":null},
            {"name":"origin/x","isRemote":true,"current":false,"worktreePath":"/wt/x"}]});
        assert_eq!(
            worktrees(&refs, "/repo"),
            vec![json!({"branch":"fix","path":"/wt/fix"})]
        );
    }

    #[test]
    fn a_base_branch_must_be_one_the_engine_listed_as_local() {
        let refs = json!({"refs":[
            {"name":"work","current":true},{"name":"main","current":false},
            {"name":"origin/main","isRemote":true,"current":false}]});
        assert_eq!(listed_branch(&refs, "main"), Some("main"));
        assert_eq!(listed_branch(&refs, "work"), Some("work"));
        for bad in ["origin/main", "--detach", "gone", "main;ls", "", "HEAD"] {
            assert_eq!(listed_branch(&refs, bad), None, "{bad}");
        }
    }

    #[test]
    fn a_worktree_with_changes_is_not_clean() {
        let git = |dir: &std::path::Path, args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
                .arg(dir)
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "{args:?}");
        };
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
        let wt = tmp.path().join("wt");
        git(
            &repo,
            &["worktree", "add", "-q", "-b", "side", wt.to_str().unwrap()],
        );
        let path = wt.to_str().unwrap();
        assert!(worktree_clean(path));
        std::fs::write(wt.join("new.txt"), "unsaved").unwrap();
        assert!(!worktree_clean(path), "untracked file");
        git(&wt, &["add", "new.txt"]);
        assert!(!worktree_clean(path), "staged file");
        git(&wt, &["commit", "-q", "-m", "save"]);
        assert!(worktree_clean(path), "committed work is safe");
        assert!(!worktree_clean(
            tmp.path().join("missing").to_str().unwrap()
        ));
    }

    #[test]
    fn plain_chats_are_recognised_by_the_scratch_project() {
        let p = json!({"thread":{"projectId":"s"}});
        assert!(in_scratch(&p, Some(&json!({"projectId":"s"}))));
        assert!(!in_scratch(&p, Some(&json!({"projectId":"r"}))));
        assert!(!in_scratch(&p, None));
        assert!(!in_scratch(&json!({"thread":{}}), Some(&json!({}))));
    }

    #[test]
    fn changes_sum_ready_checkpoints_and_rows_skip_scratch() {
        let p = json!({"runs":[{"id":"first","status":"completed"},{"id":"second","status":"completed"},{"id":"stopped","status":"interrupted"}],"checkpoints":[
            {"status":"ready","runId":"first","appRunOrdinal":1,"files":[{"path":"a.rs","additions":3,"deletions":1}]},
            {"status":"ready","runId":"second","appRunOrdinal":2,"files":[{"path":"a.rs","additions":2,"deletions":0},{"path":"b.rs","additions":1,"deletions":4}]},
            {"status":"ready","runId":"stopped","appRunOrdinal":4,"files":[]},
            {"status":"error","appRunOrdinal":3,"files":[{"path":"c.rs","additions":9,"deletions":9}]}]});
        assert_eq!(
            changes(&p),
            json!([{"path":"a.rs","additions":5,"deletions":1},{"path":"b.rs","additions":1,"deletions":4}])
        );
        assert_eq!(last_turn(&p), Some(2));
        assert!(missing_changes(&p));
        // A folder Git doesn't track: every snapshot is `missing`, and that is not "couldn't read".
        let plain = json!({"runs":[{"id":"a","status":"completed"}],"checkpoints":[
            {"status":"missing","runId":"a","appRunOrdinal":1,"files":[]}]});
        assert!(!missing_changes(&plain));
        let shell = json!({"projects":[
            {"id":"s","title":"Scratch","workspaceRoot":"/s","archivedAt":null,"createdAt":"2026-12-01T00:00:00Z"},
            {"id":"r","title":"repo","workspaceRoot":"/r","archivedAt":null,"createdAt":"2026-12-01T01:00:00Z"},
            {"id":"x","title":"old","workspaceRoot":"/x","archivedAt":"2026-12-01T02:00:00Z","createdAt":"2026-11-01T00:00:00Z"}]});
        let r = rows(&shell, &json!("s"));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["id"], "r");
    }
}

#[derive(Deserialize)]
pub(super) struct FileQuery {
    path: String,
    #[serde(rename = "threadId")]
    thread: String,
}

async fn resolve(s: &App, q: &FileQuery, kinds: &[&str]) -> Result<PathBuf> {
    let (_, path) = scoped_file(s, &q.thread, &q.path, kinds).await?;
    Ok(path)
}

/// One file of the chat's folder, with that folder. In the main chat Arca also links to files its
/// tasks made, each in a folder of its own; those open only by their full path.
async fn scoped_file(
    s: &App,
    scope: &str,
    name: &str,
    kinds: &[&str],
) -> Result<(PathBuf, PathBuf)> {
    let root = scope_root(s, scope).await?;
    let own = workspace_file(&root, name, kinds);
    if own.is_err() && std::path::Path::new(name).is_absolute() {
        for folder in super::captain::work_folders(&s.state, scope) {
            if let Ok(path) = workspace_file(&folder, name, kinds) {
                return Ok((folder.canonicalize()?, path));
            }
        }
    }
    Ok((root, own?))
}

/// The canonical folder a file request may read: a chat thread's folder, or `project:<id>` for
/// a project before its first chat. Scratch has no files to browse.
pub(super) async fn scope_root(s: &App, scope: &str) -> Result<PathBuf> {
    let root = if let Some(id) = scope.strip_prefix("project:") {
        let shell = s.engine().await?.read("/api/orchestration/shell").await?;
        shell["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == id && p["archivedAt"].is_null())
            .and_then(|p| p["workspaceRoot"].as_str())
            .ok_or(Failure("unknown project"))?
            .to_owned()
    } else {
        s.require_visible(scope)?;
        let p = s.detail(scope).await?;
        folder(s, &p).await?
    };
    PathBuf::from(root)
        .canonicalize()
        .map_err(|_| Failure("unknown workspace"))
}

/// A file of a folder, by its name in it or its full path. `kinds` empty means any file.
pub(super) fn workspace_file(
    root: &std::path::Path,
    name: &str,
    kinds: &[&str],
) -> Result<PathBuf> {
    let root = root.canonicalize()?;
    let path = root
        .join(name)
        .canonicalize()
        .map_err(|_| Failure("unknown file"))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !path.starts_with(&root)
        || !path.is_file()
        || !(kinds.is_empty() || ext.is_some_and(|e| kinds.contains(&e.as_str())))
    {
        return Err(Failure("unknown workspace file"));
    }
    Ok(path)
}

/// Finder only reveals the server-resolved thread directory.
pub(super) async fn workspace_folder(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let projection = s.detail(&id).await?;
    let root = PathBuf::from(folder(&s, &projection).await?).canonicalize()?;
    if !root.is_dir() {
        return Err(Failure("unknown workspace"));
    }
    Ok(Json(json!({"folder":root})))
}

/// A Markdown file, for the side-panel viewer. `mtimeMs` lets the viewer reload on change.
pub(super) async fn read_markdown(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<FileQuery>,
) -> Result<Json<Value>> {
    let path = resolve(&s, &q, &["md", "markdown"]).await?;
    let meta = std::fs::metadata(&path)?;
    if meta.len() > 2 * 1024 * 1024 {
        return Err(Failure("file is too large to show"));
    }
    let mtime = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let markdown =
        String::from_utf8(std::fs::read(&path)?).map_err(|_| Failure("file is not text"))?;
    Ok(Json(
        json!({"path":path,"markdown":markdown,"mtimeMs":mtime}),
    ))
}

/// An image a Markdown file shows.
pub(super) async fn read_image(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<FileQuery>,
) -> Result<Response> {
    let path = resolve(&s, &q, &["png", "jpg", "jpeg", "gif", "webp", "svg"]).await?;
    if std::fs::metadata(&path)?.len() > 10 * 1024 * 1024 {
        return Err(Failure("image is too large"));
    }
    let kind = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        // SVG is sandboxed by the CSP header below; it renders as an image, never as a document.
        Some("svg") => "image/svg+xml",
        _ => "image/jpeg",
    };
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, kind),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            ),
        ],
        std::fs::read(&path)?,
    )
        .into_response())
}

#[derive(Deserialize)]
pub(super) struct OpenFile {
    path: String,
    #[serde(rename = "threadId")]
    thread: String,
    /// One of the engine's `availableEditors`; unset picks the first.
    editor: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
}

/// The `shell.openInEditor` payload: an editor the engine found, at an optional line and column.
fn editor_launch(
    available: &Value,
    want: Option<&str>,
    path: &std::path::Path,
    root: &std::path::Path,
    line: Option<u32>,
    column: Option<u32>,
) -> Result<Value> {
    let names: Vec<&str> = available
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let editor = match want {
        Some(id) => names.iter().find(|n| **n == id).copied(),
        None => names.first().copied(),
    }
    .ok_or(Failure("no editor found on this Mac"))?;
    let mut position = json!({});
    if let Some(line) = line.filter(|n| *n > 0) {
        position["line"] = json!(line);
        if let Some(column) = column.filter(|n| *n > 0) {
            position["column"] = json!(column);
        }
    }
    Ok(json!({"cwd":path,"editor":editor,"position":position,"projectRoot":root}))
}

/// Opens one file of the chat's folder in an editor, at a line when one is given.
pub(super) async fn open_file(
    State(s): State<App>,
    Json(q): Json<OpenFile>,
) -> Result<Json<Value>> {
    let (root, path) = scoped_file(&s, &q.thread, &q.path, &[]).await?;
    let rpc = s.rpc().await?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let launch = editor_launch(
        &cfg["availableEditors"],
        q.editor.as_deref(),
        &path,
        &root,
        q.line,
        q.column,
    )?;
    rpc.unary("shell.openInEditor", &launch).await?;
    Ok(Json(json!({"editor":launch["editor"]})))
}

/// `GET /v3/chat/editors`: the editors the engine found on this Mac, in its order.
pub(super) async fn editors(State(s): State<App>) -> Result<Json<Value>> {
    let cfg = s.rpc().await?.unary("server.getConfig", &json!({})).await?;
    Ok(Json(json!(
        cfg["availableEditors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
    )))
}

/// Largest file the viewer reads; bigger ones show their start.
const VIEW_MAX: u64 = 2 * 1024 * 1024;

/// What the file viewer shows: text with its first 2 MiB, or which kind of file it is.
fn file_view(path: &std::path::Path, root: &std::path::Path) -> Result<Value> {
    use std::io::Read;
    let meta = std::fs::metadata(path)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mtime = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let relative = path.strip_prefix(root).unwrap_or(path);
    let mut view = json!({"path":path,"relativePath":relative,"size":meta.len(),"mtimeMs":mtime,"truncated":false});
    let kind = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => "image",
        "pdf" => "pdf",
        _ => {
            let mut bytes = Vec::new();
            std::fs::File::open(path)?
                .take(VIEW_MAX)
                .read_to_end(&mut bytes)?;
            if bytes[..bytes.len().min(8192)].contains(&0) {
                "binary"
            } else {
                // A cut can split a UTF-8 sequence; keep only whole characters.
                let text = match String::from_utf8(bytes) {
                    Ok(t) => t,
                    Err(e) => {
                        let valid = e.utf8_error().valid_up_to();
                        let mut b = e.into_bytes();
                        if meta.len() <= VIEW_MAX {
                            view["kind"] = json!("binary");
                            return Ok(view);
                        }
                        b.truncate(valid);
                        String::from_utf8(b).unwrap_or_default()
                    }
                };
                view["text"] = json!(text);
                view["truncated"] = json!(meta.len() > VIEW_MAX);
                "text"
            }
        }
    };
    view["kind"] = json!(kind);
    Ok(view)
}

/// `GET /v3/chat/files/read`: one file of the chat's folder for the viewer.
pub(super) async fn read_file(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<FileQuery>,
) -> Result<Json<Value>> {
    let (root, path) = scoped_file(&s, &q.thread, &q.path, &[]).await?;
    Ok(Json(file_view(&path, &root)?))
}

#[derive(Deserialize)]
pub(super) struct BrowseQuery {
    #[serde(rename = "threadId")]
    thread: String,
    #[serde(default)]
    dir: String,
    #[serde(default)]
    q: String,
    #[serde(default, rename = "caseSensitive")]
    case_sensitive: bool,
    #[serde(default, rename = "wholeWord")]
    whole_word: bool,
    #[serde(default)]
    regex: bool,
}

/// A workspace-relative path the engine returned that really stays in `root` (no `..`, no
/// absolute path, no symlink out of the folder).
fn inside(root: &std::path::Path, rel: &str) -> bool {
    use std::path::Component;
    let path = std::path::Path::new(rel);
    !rel.is_empty()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
        && root
            .join(path)
            .canonicalize()
            .is_ok_and(|real| real.starts_with(root))
}

/// Engine entries kept only when they stay inside the folder.
fn entry_rows(root: &std::path::Path, entries: &Value) -> Vec<Value> {
    entries
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| matches!(e["kind"].as_str(), Some("file" | "directory")))
        .filter(|e| e["path"].as_str().is_some_and(|p| inside(root, p)))
        .map(|e| json!({"path":e["path"],"kind":e["kind"],"ignored":e["ignored"] == true}))
        .collect()
}

/// `GET /v3/chat/files/entries?dir=`: one folder level of the file tree.
pub(super) async fn entries(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<BrowseQuery>,
) -> Result<Json<Value>> {
    let root = scope_root(&s, &q.thread).await?;
    let dir = q.dir.trim_matches('/');
    if !dir.is_empty() && !inside(&root, dir) {
        return Err(Failure("folder outside the workspace"));
    }
    let v = s
        .rpc()
        .await?
        .unary(
            "projects.listEntries",
            &json!({"cwd":root,"directoryPath":dir}),
        )
        .await?;
    Ok(Json(
        json!({"entries":entry_rows(&root, &v["entries"]),"truncated":v["truncated"] == true}),
    ))
}

/// `GET /v3/chat/files/find?q=`: files and folders by name (⌘P).
pub(super) async fn find(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<BrowseQuery>,
) -> Result<Json<Value>> {
    let root = scope_root(&s, &q.thread).await?;
    let query: String = q.q.trim().chars().take(256).collect();
    if query.is_empty() {
        return Ok(Json(json!({"entries":[],"truncated":false})));
    }
    let v = s
        .rpc()
        .await?
        .unary(
            "projects.searchEntries",
            &json!({"cwd":root,"query":query,"limit":100}),
        )
        .await?;
    Ok(Json(
        json!({"entries":entry_rows(&root, &v["entries"]),"truncated":v["truncated"] == true}),
    ))
}

/// The `projects.searchContents` payload; the query keeps its spaces (they matter in code).
fn grep_input(root: &std::path::Path, q: &BrowseQuery) -> Option<Value> {
    (!q.q.is_empty() && q.q.chars().count() <= 256).then(|| {
        json!({"cwd":root,"query":q.q,"limit":300,"caseSensitive":q.case_sensitive,
            "wholeWord":q.whole_word,"useRegex":q.regex})
    })
}

/// `GET /v3/chat/files/grep?q=`: matching lines across the folder (⇧⌘F).
pub(super) async fn grep(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<BrowseQuery>,
) -> Result<Json<Value>> {
    let root = scope_root(&s, &q.thread).await?;
    let Some(input) = grep_input(&root, &q) else {
        return Ok(Json(json!({"matches":[],"truncated":false})));
    };
    let v = s
        .rpc()
        .await?
        .unary("projects.searchContents", &input)
        .await?;
    let matches: Vec<_> = v["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["path"].as_str().is_some_and(|p| inside(&root, p)))
        .map(|m| {
            let line: String = m["lineContent"].as_str().unwrap_or_default().chars().take(400).collect();
            json!({"path":m["path"],"lineNumber":m["lineNumber"],"lineContent":line,"matchRanges":m["matchRanges"]})
        })
        .collect();
    Ok(Json(
        json!({"matches":matches,"truncated":v["truncated"] == true,
        "regexError":v["regexFallbackError"]}),
    ))
}

#[cfg(test)]
mod file_scope_tests {
    use super::*;

    #[test]
    fn files_are_scoped_to_the_canonical_thread_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("worktree");
        let sibling = temp.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        std::fs::write(root.join("notes.md"), "local").unwrap();
        std::fs::write(sibling.join("notes.md"), "other").unwrap();
        std::os::unix::fs::symlink(&sibling, root.join("linked")).unwrap();
        assert_eq!(
            workspace_file(&root, "notes.md", &["md"]).unwrap(),
            root.canonicalize().unwrap().join("notes.md")
        );
        for outside in [
            sibling.join("notes.md"),
            root.join("../project/notes.md"),
            root.join("linked/notes.md"),
        ] {
            assert!(workspace_file(&root, outside.to_str().unwrap(), &["md"]).is_err());
        }
    }

    #[test]
    fn worktree_needs_a_commit_on_an_attached_branch() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_str().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        assert!(worktree_branch(root).is_none());
        git(&["init", "-b", "main"]);
        assert!(worktree_branch(root).is_none());
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "initial",
        ]);
        assert_eq!(worktree_branch(root).as_deref(), Some("main"));
        git(&["checkout", "--detach"]);
        assert!(worktree_branch(root).is_none());
    }

    #[test]
    fn the_viewer_reads_text_whole_characters_and_names_other_kinds() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::write(root.join("a.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("b.bin"), [0u8, 1, 2]).unwrap();
        std::fs::write(root.join("c.pdf"), "%PDF").unwrap();
        let big = "한".repeat(VIEW_MAX as usize / 3 + 5);
        std::fs::write(root.join("big.txt"), &big).unwrap();
        let text = file_view(&root.join("a.rs"), &root).unwrap();
        assert_eq!(text["kind"], "text");
        assert_eq!(text["text"], "fn main() {}\n");
        assert_eq!(text["relativePath"], "a.rs");
        assert_eq!(
            file_view(&root.join("b.bin"), &root).unwrap()["kind"],
            "binary"
        );
        assert_eq!(
            file_view(&root.join("c.pdf"), &root).unwrap()["kind"],
            "pdf"
        );
        let cut = file_view(&root.join("big.txt"), &root).unwrap();
        assert_eq!(cut["truncated"], true);
        assert!(cut["text"].as_str().unwrap().chars().all(|c| c == '한'));
        assert!(workspace_file(&root, "a.rs", &[]).is_ok());
        assert!(workspace_file(&root, "../x", &[]).is_err());
    }

    #[test]
    fn browsing_keeps_only_paths_inside_the_folder_and_editors_must_be_listed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("w");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.ts"), "").unwrap();
        std::fs::write(temp.path().join("secret"), "").unwrap();
        std::os::unix::fs::symlink(temp.path().join("secret"), root.join("leak")).unwrap();
        let root = root.canonicalize().unwrap();
        let rows = entry_rows(
            &root,
            &json!([
            {"path":"src","kind":"directory"},{"path":"src/a.ts","kind":"file","ignored":true},
            {"path":"leak","kind":"file"},{"path":"../secret","kind":"file"},
            {"path":"/etc/hosts","kind":"file"},{"path":"src","kind":"socket"}]),
        );
        assert_eq!(
            rows,
            vec![
                json!({"path":"src","kind":"directory","ignored":false}),
                json!({"path":"src/a.ts","kind":"file","ignored":true})
            ]
        );
        let q = |text: &str| BrowseQuery {
            thread: "t".into(),
            dir: String::new(),
            q: text.into(),
            case_sensitive: true,
            whole_word: false,
            regex: true,
        };
        assert_eq!(
            grep_input(&root, &q("  fn main")).unwrap()["query"],
            "  fn main"
        );
        assert!(grep_input(&root, &q("")).is_none());
        assert!(grep_input(&root, &q(&"x".repeat(257))).is_none());
        let file = root.join("src/a.ts");
        let editors = json!(["cursor", "vscode", "file-manager"]);
        let launch =
            editor_launch(&editors, Some("vscode"), &file, &root, Some(12), Some(3)).unwrap();
        assert_eq!(launch["editor"], "vscode");
        assert_eq!(launch["position"], json!({"line":12,"column":3}));
        assert_eq!(
            editor_launch(&editors, None, &file, &root, None, Some(3)).unwrap()["position"],
            json!({})
        );
        assert!(editor_launch(&editors, Some("emacs; rm"), &file, &root, None, None).is_err());
        assert!(editor_launch(&json!([]), None, &file, &root, None, None).is_err());
    }

    #[test]
    fn file_requests_require_the_owning_thread() {
        assert!(serde_json::from_value::<FileQuery>(json!({"path":"notes.md"})).is_err());
    }
}

/// A visual reply (T3 `html_render`): the engine's compacted tool output names a stored page.
/// Only a well-formed id ending in `-html` passes, so the route can never name another file.
pub(super) fn html_render(item: &Value) -> Value {
    let r = &item["output"]["htmlRender"];
    let Some(id) = r["attachmentId"].as_str().filter(|id| render_id(id)) else {
        return Value::Null;
    };
    let height = r["height"]
        .as_f64()
        .filter(|h| h.is_finite())
        .unwrap_or(320.0);
    let title: String = r["title"]
        .as_str()
        .unwrap_or("HTML")
        .trim()
        .chars()
        .take(200)
        .collect();
    json!({"id":id,"title":if title.is_empty() { "HTML".into() } else { title },"height":height.clamp(80.0, 2000.0)})
}

fn render_id(id: &str) -> bool {
    id.len() <= 256
        && id.ends_with("-html")
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// `GET /v3/chat/threads/{id}/renders/{file}`: a visual reply's page, only when this thread's own
/// work log names it, served as a sandboxed document that cannot reach Arca or the daemon.
pub(super) async fn render_page(
    State(s): State<App>,
    Path((id, file)): Path<(String, String)>,
) -> Result<Response> {
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let named = p["turnItems"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| html_render(i)["id"] == file.as_str());
    if !named || !render_id(&file) {
        return Err(Failure("unknown visual"));
    }
    let path = s
        .state
        .join("engine/userdata/attachments")
        .join(format!("{file}.html"));
    let meta = std::fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.len() > 25 * 1024 * 1024 {
        return Err(Failure("unknown visual"));
    }
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
            // T3's policy for visual replies: scripts run in an opaque origin, never same-origin.
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "sandbox allow-scripts allow-popups",
            ),
            (axum::http::header::CACHE_CONTROL, "private, max-age=3600"),
        ],
        std::fs::read(&path)?,
    )
        .into_response())
}

#[cfg(test)]
mod render_tests {
    use super::*;

    #[test]
    fn only_stored_html_pages_named_by_the_engine_are_visual_replies() {
        let item = |id: &str| json!({"type":"dynamic_tool","output":{"htmlRender":{"attachmentId":id,"title":" Sales ","height":5000}}});
        assert_eq!(
            html_render(&item("thread-1b2c-html")),
            json!({"id":"thread-1b2c-html","title":"Sales","height":2000.0})
        );
        for bad in ["../x-html", "x-png", "X-HTML", "a/b-html", "x.html"] {
            assert!(html_render(&item(bad)).is_null(), "{bad}");
        }
        assert!(html_render(&json!({"type":"dynamic_tool","output":{}})).is_null());
    }
}

#[cfg(test)]
mod worktree_use_tests {
    use super::*;

    #[test]
    fn archived_threads_keep_their_worktrees_and_paths_compare_canonically() {
        let tmp = tempfile::tempdir().unwrap();
        let wt = tmp.path().join("wt");
        std::fs::create_dir(&wt).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&wt, &link).unwrap();
        let live = json!({"threads":[{"worktreePath":null}]});
        let archived = json!({"threads":[{"worktreePath":link.to_str().unwrap()}]});
        let used = used_worktrees(&[&live, &archived]);
        assert!(used.contains(&canonical(wt.to_str().unwrap())), "{used:?}");
        assert_eq!(used_worktrees(&[&live]), Vec::<String>::new());
    }
}

#[cfg(test)]
mod isolation_tests {
    use super::*;

    fn isolation_app(state: &std::path::Path) -> App {
        let memory = Arc::new(
            brain::Memory::open(&state.join("brain.sqlite3"), state.join("memory-thread")).unwrap(),
        );
        Arc::new(Service {
            state: state.to_owned(),
            owner: "fixture".into(),
            binary: state.join("unused-engine"),
            git_card_engine: false,
            voice_sessions: Default::default(),
            checkpoint_writes: Default::default(),
            turns: Default::default(),
            engine: Default::default(),
            engine_child: Default::default(),
            idle: Default::default(),
            briefing: briefing::Briefing::for_tests(state, memory.clone(), "fixture"),
            memory,
            calendar: calendar::Calendar::with_provider(
                Arc::new(calendar::tests_support::Refusing),
                state.join("calendar-writes.json"),
            ),
        })
    }

    #[tokio::test]
    async fn isolation_refuses_a_checkout_swapped_between_selection_and_launch() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let state = tempfile::tempdir().unwrap();
        let s = isolation_app(state.path());
        let root = state.path().join("repo");
        let selected = state.path().join("selected");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&selected).unwrap();
        let refs = json!({"refs":[{"name":"selected","worktreePath":selected}]});
        let workspace =
            select_existing_worktree(&refs, root.to_str().unwrap(), selected.to_str().unwrap())
                .unwrap();
        std::fs::rename(&selected, state.path().join("old-checkout")).unwrap();
        std::os::unix::fs::symlink(&root, &selected).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("ws://{}", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            while let Some(frame) = ws.next().await {
                let frame: Value = serde_json::from_slice(&frame.unwrap().into_data()).unwrap();
                let Some(tag) = frame["tag"].as_str() else {
                    continue;
                };
                let id = &frame["payload"]["threadId"];
                let reply = match tag {
                    "orchestration.launchThread" => {
                        json!({"threadId":id,"projection":{"thread":{"id":id,"worktreePath":selected}},"resumed":false})
                    }
                    "worktreeSetup.cancel" => json!({"cancelled":false}),
                    "orchestration.dispatchCommand" => json!({"sequence":2}),
                    _ => panic!("unexpected swap fixture RPC: {tag}"),
                };
                let frame = json!({"_tag":"Exit","requestId":frame["id"],"exit":{"_tag":"Success","value":reply}});
                ws.send(Message::Text(frame.to_string().into()))
                    .await
                    .unwrap();
                if tag == "orchestration.dispatchCommand" {
                    break;
                }
            }
        });
        let rpc = T3Client::connect(origin, arca_t3::T3Auth::Bearer("fixture".into()))
            .await
            .unwrap();
        let id = "a".repeat(64);
        let mut launches = ProtectedLaunches::new(&s, &rpc);
        let result = launches
            .prepare(LaunchThread {
                thread_id: &id,
                project: ProjectId::new("fixture"),
                title: "Fixture",
                model: &json!({"instanceId":"fixture","model":"fixture-model"}),
                runtime_mode: "full-access",
                interaction_mode: "default",
                workspace,
            })
            .await;
        let blocked = launches.finish(result).await;
        assert!(
            blocked.is_err(),
            "approved checkout was replaced by the project root"
        );
        assert_eq!(
            std::fs::read_to_string(worktree_record(state.path(), &id)).unwrap(),
            ""
        );
        server.await.unwrap();
    }

    #[test]
    fn isolation_rejects_malformed_structured_bindings() {
        let state = tempfile::tempdir().unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let path = checkout.path().to_str().unwrap();
        let id = "a".repeat(64);
        let group = "b".repeat(64);
        let identity = CheckoutIdentity::read(path).unwrap();
        let binding = json!({"kind":"split", "path":path, "checkout":identity, "group":group});
        let projection = json!({"worktreePath":path});
        let marker = group_marker(state.path(), &group);
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        std::fs::write(marker, "").unwrap();

        let mut missing = binding.clone();
        missing.as_object_mut().unwrap().remove("group");
        let mut misspelled = missing.clone();
        misspelled["group_id"] = json!(group);
        let mut extra = binding.clone();
        extra["extra"] = json!(true);
        let mut extra_identity = binding.clone();
        extra_identity["checkout"]["extra"] = json!(true);
        let mut null_group = binding.clone();
        null_group["group"] = Value::Null;
        let corrupt = [missing, misspelled, extra, extra_identity, null_group];
        let tests = corrupt
            .iter()
            .map(Value::to_string)
            .chain(std::iter::once("{\"kind\": ".to_owned()));
        let mut admitted = Vec::new();
        for malformed in tests {
            record_worktree(state.path(), &id, &format!("{BINDING_PREFIX}{malformed}")).unwrap();
            if require_worktree(state.path(), &id, &projection).is_ok() {
                admitted.push(malformed);
            }
        }
        assert!(
            admitted.is_empty(),
            "accepted malformed binding records: {admitted:?}"
        );
        record_worktree(state.path(), &id, &format!("{BINDING_PREFIX}{binding}")).unwrap();
        require_worktree(state.path(), &id, &projection).unwrap();
        record_worktree(
            state.path(),
            &id,
            &format!(
                "{BINDING_PREFIX}{}",
                json!({"kind":"reused","path":path,"checkout":identity})
            ),
        )
        .unwrap();
        require_worktree(state.path(), &id, &projection).unwrap();
        record_worktree(state.path(), &id, path).unwrap();
        require_worktree(state.path(), &id, &projection).unwrap();
    }

    #[tokio::test]
    async fn isolation_times_out_an_open_setup_stream_and_retires_the_launch() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let state = tempfile::tempdir().unwrap();
        let s = isolation_app(state.path());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("ws://{}", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let id = "a".repeat(64);
        let pending_record = worktree_record(state.path(), &id);
        let checkout = tempfile::tempdir().unwrap();
        let checkout_path = checkout.path().to_owned();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            let mut actions = Vec::new();
            while let Some(frame) = ws.next().await {
                let frame: Value = serde_json::from_slice(&frame.unwrap().into_data()).unwrap();
                if frame["_tag"] == "Interrupt" {
                    actions.push("interrupt".to_owned());
                }
                let Some(tag) = frame["tag"].as_str() else {
                    continue;
                };
                assert_eq!(std::fs::read_to_string(&pending_record).unwrap(), "");
                actions.push(tag.to_owned());
                let reply = match tag {
                    "subscribeWorktreeSetup" => {
                        json!({"_tag":"Chunk","requestId":frame["id"],"values":[{
                            "threadId":frame["payload"]["threadId"],"phase":"running","worktreePath":checkout_path,
                            "startedAt":"2026-01-01T00:00:00Z","endedAt":null,"branch":"fixture","baseRef":"main",
                            "setupScript":null,"stages":[],"error":null,"sequence":1
                        }]})
                    }
                    _ => {
                        let value = match tag {
                            "orchestration.launchThread" => {
                                json!({"threadId":frame["payload"]["threadId"],"projection":{},"resumed":false})
                            }
                            "worktreeSetup.cancel" => json!({"cancelled":true}),
                            "orchestration.dispatchCommand" => {
                                assert_eq!(frame["payload"]["type"], "thread.delete");
                                json!({"sequence":2})
                            }
                            _ => panic!("unexpected timeout fixture RPC: {tag}"),
                        };
                        json!({"_tag":"Exit","requestId":frame["id"],"exit":{"_tag":"Success","value":value}})
                    }
                };
                ws.send(Message::Text(reply.to_string().into()))
                    .await
                    .unwrap();
                if tag == "orchestration.dispatchCommand" {
                    return actions;
                }
            }
            panic!("socket closed before thread retirement");
        });
        let rpc = T3Client::connect(origin, arca_t3::T3Auth::Bearer("fixture".into()))
            .await
            .unwrap();
        let mut launches = ProtectedLaunches {
            setup_timeout: Duration::from_secs(1),
            ..ProtectedLaunches::new(&s, &rpc)
        };
        let result = launches
            .prepare(LaunchThread {
                thread_id: &id,
                project: ProjectId::new("fixture"),
                title: "Fixture",
                model: &json!({"instanceId":"fixture","model":"fixture-model"}),
                runtime_mode: "full-access",
                interaction_mode: "default",
                workspace: LaunchWorkspace::new(WorkspaceStrategy::Worktree {
                    base_ref: "main".into(),
                    branch: None,
                    start_from_origin: None,
                }),
            })
            .await;
        assert_eq!(
            launches.finish(result).await.unwrap_err().0,
            "worktree setup timed out"
        );
        assert_eq!(
            server.await.unwrap(),
            [
                "orchestration.launchThread",
                "subscribeWorktreeSetup",
                "interrupt",
                "worktreeSetup.cancel",
                "orchestration.dispatchCommand"
            ]
        );
        assert!(
            require_worktree(state.path(), &id, &json!({"worktreePath":checkout.path()})).is_err()
        );
    }

    #[test]
    fn interrupted_worktree_launch_stays_blocked_on_disk() {
        let state = tempfile::tempdir().unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let id = "a".repeat(64);
        let path = checkout.path().to_str().unwrap();
        let root = json!({"worktreePath":null});
        let attached = json!({"worktreePath":path});

        assert!(require_worktree(state.path(), &id, &root).is_ok());
        record_worktree(state.path(), &id, "").unwrap();
        assert!(require_worktree(state.path(), &id, &root).is_err());
        assert!(require_worktree(state.path(), &id, &attached).is_err());

        record_worktree(state.path(), &id, path).unwrap();
        assert!(require_worktree(state.path(), &id, &root).is_err());
        assert!(require_worktree(state.path(), &id, &attached).is_ok());
        checkout.close().unwrap();
        assert!(require_worktree(state.path(), &id, &attached).is_err());
    }
}
