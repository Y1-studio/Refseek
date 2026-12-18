use crate::server_web::{body, fail, response};
use crate::util::*;
use axum::{
    body::{Body, Bytes},
    http::{Request, Response},
};
use std::{
    collections::HashMap,
    future::Future,
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, mpsc};

type Work = Pin<Box<dyn Future<Output = ()> + Send>>;
const MIB: usize = 1024 * 1024;
const MAX_UPLOAD: usize = 72 * MIB;
const RETENTION: Duration = Duration::from_secs(120);

#[derive(Clone)]
enum State {
    Waiting,
    Running,
    Done(u16, Bytes, Instant),
}
struct Entry {
    account: String,
    scope: String,
    state: State,
}
type Entries = Arc<Mutex<HashMap<(String, String), Entry>>>;

pub struct Pages {
    entries: Entries,
    worker: OnceLock<mpsc::UnboundedSender<Work>>,
    upload_budget: Arc<Semaphore>,
}
impl Default for Pages {
    fn default() -> Self {
        Self {
            entries: Default::default(),
            worker: Default::default(),
            upload_budget: Arc::new(Semaphore::new(192)),
        }
    }
}

// A page retained across HTTP connections must still match today's grants and index.
pub fn scope(library: &Path, home: &Path, roots: &[std::path::PathBuf], level: u8) -> Res<String> {
    let labels = crate::folder_labels::load(library)?.revision;
    let marks = crate::useless_pages::snapshot(home, library)?;
    let catalog = library.join("catalog.json");
    let stamp = match std::fs::metadata(catalog) {
        Ok(m) => Some((m.modified().map_err(err)?, m.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    Ok(hash(
        &serde_json::to_vec(&(roots, level, labels, marks.revision(), stamp)).map_err(err)?,
    ))
}

fn snapshot(entry: &Entry, scope: &str) -> Response<Body> {
    if entry.scope != scope {
        return fail(409, "Library access or contents changed. Search again.");
    }
    let mut out = match &entry.state {
        State::Waiting => response(202, r#"{"state":"waiting"}"#, "application/json"),
        State::Running => response(202, r#"{"state":"running"}"#, "application/json"),
        State::Done(code, bytes, _) => response(*code, bytes.clone(), "application/json"),
    };
    out.headers_mut().insert(
        "x-refseek-page",
        if matches!(entry.state, State::Done(..)) {
            "complete"
        } else {
            "pending"
        }
        .parse()
        .unwrap(),
    );
    out
}

impl Pages {
    pub async fn handle<F, Fut>(
        &self,
        request: Request<Body>,
        account: String,
        owner: String,
        scope: String,
        execute: F,
    ) -> Response<Body>
    where
        F: FnOnce(serde_json::Value) -> Fut + Send + 'static,
        Fut: Future<Output = Response<Body>> + Send + 'static,
    {
        let id = request.uri().path().rsplit('/').next().unwrap_or("");
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return fail(400, "Invalid page request ID");
        }
        // Only this Browser tab knows when it actually received the previous page.
        // A second tab can queue work without discarding a reply lost by the first.
        let previous = request
            .uri()
            .query()
            .and_then(|q| q.strip_prefix("received="))
            .filter(|value| {
                value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit()) && *value != id
            });
        let key = (owner, id.to_owned());
        {
            let mut entries = self.entries.lock().unwrap();
            entries.retain(
                |_, e| !matches!(e.state, State::Done(_, _, at) if at.elapsed() > RETENTION),
            );
            if request.method() == "POST"
                && let Some(previous) = previous
            {
                let acknowledged = (key.0.clone(), previous.to_owned());
                if entries
                    .get(&acknowledged)
                    .is_some_and(|entry| matches!(entry.state, State::Done(..)))
                {
                    entries.remove(&acknowledged);
                }
            }
            if let Some(entry) = entries.get(&key) {
                return snapshot(entry, &scope);
            }
        }
        if request.method() != "POST" {
            return fail(404, "Page request not found");
        }
        let length = request
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(MAX_UPLOAD);
        if length > MAX_UPLOAD {
            return fail(413, "Search request is too large");
        }
        let Ok(bytes_permit) = self
            .upload_budget
            .clone()
            .try_acquire_many_owned(length.div_ceil(MIB).max(1) as u32)
        else {
            return fail(429, "Page queue is busy");
        };
        let value = match body(request, length).await {
            Ok(v) => v,
            Err(e) => return fail(400, &e),
        };
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.get(&key) {
            return snapshot(entry, &scope);
        }
        if entries
            .values()
            .any(|e| e.account == account && !matches!(e.state, State::Done(..)))
        {
            return fail(429, "An earlier page for this account is still loading");
        }
        if entries.len() >= 64 {
            return fail(429, "Page queue is full");
        }
        let entry = Entry {
            account,
            scope: scope.clone(),
            state: State::Waiting,
        };
        let accepted = snapshot(&entry, &scope);
        entries.insert(key.clone(), entry);
        let registry = self.entries.clone();
        let job_key = key.clone();
        let work = async move {
            let key = job_key;
            registry.lock().unwrap().get_mut(&key).unwrap().state = State::Running;
            // Catch worker panics without losing the queue.
            let result = tokio::spawn(async move {
                let _budget = bytes_permit;
                let response = execute(value).await;
                let code = response.status().as_u16();
                axum::body::to_bytes(response.into_body(), 16 * MIB)
                    .await
                    .map(|bytes| (code, bytes))
            })
            .await;
            let (code, bytes) = match result {
                Ok(Ok(result)) => result,
                _ => (
                    503,
                    Bytes::from_static(br#"{"error":"Could not prepare the requested page."}"#),
                ),
            };
            registry.lock().unwrap().get_mut(&key).unwrap().state =
                State::Done(code, bytes, Instant::now());
        };
        let sender = self.worker.get_or_init(|| {
            let (sender, mut receiver) = mpsc::unbounded_channel::<Work>();
            tokio::spawn(async move {
                while let Some(work) = receiver.recv().await {
                    work.await;
                }
            });
            sender
        });
        if sender.send(Box::pin(work)).is_err() {
            entries.remove(&key);
            return fail(503, "Page worker unavailable");
        }
        accepted
    }
}
