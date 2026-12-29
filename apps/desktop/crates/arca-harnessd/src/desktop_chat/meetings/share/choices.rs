//! One authority for a daemon profile. Never hold its lock across an await.
use super::*;
use std::sync::{Mutex as SyncMutex, OnceLock};

pub(super) const MAC: &str = "MACCALENDAR";
pub(super) const CHANGED: &str = "disconnected while working";
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub(super) struct Choice {
    pub id: Option<String>,
    pub generation: u64,
}
#[derive(Default)]
struct Inner {
    saved: HashMap<String, Choice>,
    attempts: HashMap<String, Attempt>,
}
struct Attempt {
    client: String,
    account: Option<String>,
    started: std::time::Instant,
}
#[derive(Default)]
pub(in crate::desktop_chat::meetings) struct Choices {
    file: OnceLock<PathBuf>,
    inner: SyncMutex<Inner>,
}
#[derive(Clone, Debug)]
pub(in crate::desktop_chat::meetings) struct Lease {
    pub app: String,
    pub(super) choice: Choice,
    pub attempt: Option<String>,
}

fn changed() -> ToolError {
    ToolError::not_sent(CHANGED)
}
type Checked<T> = std::result::Result<T, ToolError>;

impl Choices {
    pub fn at(&self, state: &FsPath) {
        self.file
            .get_or_init(|| state.join("connection-choices.json"));
    }
    fn locked(&self) -> Checked<std::sync::MutexGuard<'_, Inner>> {
        let mut guard = self.inner.lock().map_err(|_| changed())?;
        if let Some(path) = self.file.get() {
            match fs::read(path) {
                Ok(bytes) => guard.saved = serde_json::from_slice(&bytes).map_err(|_| changed())?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && guard.saved.is_empty() => (),
                Err(_) => return Err(changed()),
            }
        }
        Ok(guard)
    }
    fn save(&self, inner: &mut Inner, app: &str, choice: Choice) -> Checked<()> {
        let mut next = inner.saved.clone();
        next.insert(app.to_owned(), choice);
        if let Some(path) = self.file.get() {
            write(path, &next).map_err(|_| changed())?;
        }
        inner.saved = next;
        Ok(())
    }
    pub(super) fn snapshot<const N: usize>(&self, apps: [&str; N]) -> Checked<[Choice; N]> {
        let inner = self.locked()?;
        Ok(apps.map(|app| inner.saved.get(app).cloned().unwrap_or_default()))
    }
    pub(super) fn choice(&self, app: &str) -> Checked<Option<Choice>> {
        Ok(self.locked()?.saved.get(app).cloned())
    }
    pub fn selected(&self, app: &str, candidate: Option<String>) -> Option<String> {
        self.choice(app).ok()?.map_or(candidate, |c| c.id)
    }
    pub fn begin(&self, app: &str, client: &str, previous: Option<String>) -> Checked<()> {
        let mut inner = self.locked()?;
        // A new provider link must never become the implicit first active account.
        if app != MAC && !inner.saved.contains_key(app) {
            self.save(
                &mut inner,
                app,
                Choice {
                    id: previous,
                    generation: 0,
                },
            )?;
        }
        inner.attempts.insert(
            app.into(),
            Attempt {
                client: client.into(),
                account: None,
                started: std::time::Instant::now(),
            },
        );
        Ok(())
    }
    pub fn starting(&self, app: &str, client: &str) -> Checked<()> {
        self.with_attempt(app, client, |_| Some(()))
    }
    pub fn pending(&self, app: &str, client: &str) -> Checked<String> {
        self.with_attempt(app, client, |a| a.account.clone())
    }
    fn with_attempt<T>(
        &self,
        app: &str,
        client: &str,
        f: impl FnOnce(&Attempt) -> Option<T>,
    ) -> Checked<T> {
        self.locked()?
            .attempts
            .get(app)
            .filter(|a| a.client == client && a.started.elapsed() < Duration::from_secs(120))
            .and_then(f)
            .ok_or_else(changed)
    }
    pub fn linked(&self, app: &str, client: &str, id: &str) -> Checked<()> {
        let mut inner = self.locked()?;
        let current = inner
            .attempts
            .get_mut(app)
            .filter(|a| a.client == client)
            .ok_or_else(changed)?;
        current.account = Some(id.to_owned());
        Ok(())
    }
    pub fn cancel(&self, app: &str, client: &str) {
        if let Ok(mut inner) = self.inner.lock()
            && inner.attempts.get(app).is_some_and(|a| a.client == client)
        {
            inner.attempts.remove(app);
        }
    }
    pub fn disconnect(&self, app: &str) -> Checked<()> {
        let mut inner = self.locked()?;
        let generation = inner.saved.get(app).map_or(1, |c| c.generation + 1);
        self.save(
            &mut inner,
            app,
            Choice {
                id: None,
                generation,
            },
        )?;
        inner.attempts.remove(app);
        Ok(())
    }
    pub fn lease(&self, app: &str, id: &str, attempt: Option<&str>) -> Checked<Lease> {
        let inner = self.locked()?;
        let mut choice = inner.saved.get(app).cloned().unwrap_or_default();
        if attempt.is_none() && inner.saved.contains_key(app) && choice.id.as_deref() != Some(id) {
            return Err(changed());
        }
        choice.id = Some(id.to_owned());
        let lease = Lease {
            app: app.into(),
            choice,
            attempt: attempt.map(str::to_owned),
        };
        lease.validate(&inner)?;
        Ok(lease)
    }
    pub fn commit(&self, lease: &Lease) -> Checked<()> {
        let mut inner = self.locked()?;
        lease.validate(&inner)?;
        if lease.attempt.is_some() || !inner.saved.contains_key(&lease.app) {
            let mut choice = lease.choice.clone();
            if lease.attempt.is_some() {
                choice.generation += 1;
                inner.attempts.remove(&lease.app);
            }
            self.save(&mut inner, &lease.app, choice)?;
        }
        Ok(())
    }
    pub fn check(&self, lease: &Lease) -> Checked<()> {
        lease.validate(&*self.locked()?)
    }
}
impl Lease {
    fn validate(&self, inner: &Inner) -> Checked<()> {
        let saved = inner.saved.get(&self.app);
        if saved.map_or(0, |c| c.generation) != self.choice.generation {
            return Err(changed());
        }
        if let Some(client) = &self.attempt {
            if !inner.attempts.get(&self.app).is_some_and(|a| {
                &a.client == client
                    && a.account == self.choice.id
                    && a.started.elapsed() < Duration::from_secs(120)
            }) {
                return Err(changed());
            }
        } else if saved.is_some_and(|c| c != &self.choice) {
            return Err(changed());
        }
        Ok(())
    }
}
