//! Writing a message in a throwaway thread, for a model the tool-free call cannot run: one that
//! bills by use, one behind the person's own endpoint, or another provider's. The thread runs on
//! the main chat's provider and model, in the scratch folder, in the strictest access mode,
//! with every approval declined (`turns::only_write`). Nobody sees it: its id is in the book's
//! `drafts` from before it is made until after it is deleted, also across a crash.
use super::super::*;

/// How such a thread is named, should anyone open the engine's own data.
const TITLE: &str = "Arca is writing a message";

pub(super) async fn write(s: &App, on: &Value, prompt: &str, billed: bool) -> Result<String> {
    let id = random_id();
    captain::edit(&s.state, |b| b.drafts.push(id.clone()));
    let written = in_thread(s, &id, on, prompt, billed).await;
    sweep(s).await;
    written
}

async fn in_thread(s: &App, id: &str, model: &Value, prompt: &str, billed: bool) -> Result<String> {
    let field = |key: &str| model[key].as_str().map(str::to_owned);
    let sel = Selection {
        provider: Some(field("instanceId").ok_or(Failure("missing provider"))?),
        model: Some(field("model").ok_or(Failure("missing model"))?),
        subscription_only: !billed,
        allow_metered: billed,
        access: Some("approval-required".into()),
        ..Default::default()
    };
    let rpc = s.rpc().await?;
    // Refuses a provider without this mode instead of falling back to a looser one.
    let (_, mode) = choose(&rpc, &sel).await?;
    let (project, workspace) = projects::workspace(s, &rpc, None, false, None, None).await?;
    let mut launches = projects::ProtectedLaunches::new(s, &rpc);
    let made = launches
        .prepare(projects::LaunchThread {
            thread_id: id,
            project,
            title: TITLE,
            model,
            runtime_mode: &mode,
            interaction_mode: "default",
            workspace,
        })
        .await;
    launches.finish(made).await?;
    turns::only_write(s, id, prompt.to_owned(), sel).await
}

/// Ends and deletes every such thread, also one a crash left behind. One that cannot be deleted
/// now stays hidden and is tried again after the next message and at the next start.
pub(super) async fn sweep(s: &App) {
    for id in captain::load(&s.state).drafts {
        match remove(s, &id).await {
            Ok(()) => captain::edit(&s.state, |b| b.drafts.retain(|d| *d != id)),
            Err(e) => eprintln!("Arca loop: a writing thread was not deleted ({})", e.0),
        }
    }
}

async fn remove(s: &App, id: &str) -> Result<()> {
    let rpc = s.rpc().await?;
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let mut threads = shell["threads"].as_array().into_iter().flatten();
    let Some(thread) = threads.find(|t| t["id"] == id) else {
        return Ok(());
    };
    // A turn that is still going (it took too long, or it acted) is killed first. Should that fail,
    // deleting the thread still cancels the turn and closes its session.
    if turns::in_progress(thread) {
        let run = json!({"threadId":id,"runId":thread["latestRunId"]});
        let _ = rpc.unary("orchestration.forceStopThread", &run).await;
    }
    rpc.unary(
        "orchestration.dispatchCommand",
        &json!({"type":"thread.delete","commandId":random_id(),"threadId":id}),
    )
    .await?;
    // The engine keeps the folder it made for the thread. Nothing was written there, and one that
    // is not empty after all stays.
    if let Some(folder) = thread["worktreePath"].as_str() {
        let _ = std::fs::remove_dir(folder);
    }
    Ok(())
}
