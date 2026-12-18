//! Versioned Browser demonstrations installed with the DEV package.
//! The callers enforce their own origin, session and folder-access rules.
use crate::{
    server_web::{fail, media_http, response},
    util::*,
};
use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, Response},
};
use std::{
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub struct Guides {
    client: PathBuf,
    streams: Arc<Semaphore>,
}

impl Guides {
    pub fn installed() -> Option<Self> {
        if !cfg!(feature = "dev-tutorials") {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        let dev = exe.parent()?;
        let name = format!("Refseek-Dev-{}.exe", env!("CARGO_PKG_VERSION"));
        if exe.file_name() != Some(name.as_ref()) || !dev.ends_with("environments/dev") {
            return None;
        }
        let client = dev.join("tutorials").join(env!("CARGO_PKG_VERSION"));
        crate::server_paths::no_links(&client).ok()?;
        client.join("index.js").is_file().then(|| Self {
            client,
            streams: Arc::new(Semaphore::new(2)),
        })
    }

    pub fn add_player(html: String) -> String {
        html.replacen(
            "</head>",
            r#"<script src="/dev-tutorials/index.js"></script></head>"#,
            1,
        )
    }

    pub async fn serve(
        &self,
        name: &str,
        headers: &HeaderMap,
        head: bool,
        stop: Arc<AtomicBool>,
        check: impl Fn() -> Res<()> + Send + 'static,
    ) -> Response<Body> {
        let dir = &self.client;
        let mime = match name {
            "index.js" => "text/javascript",
            "panel.html" => "text/html; charset=utf-8",
            "style.css" => "text/css",
            "lessons.json" => "application/json",
            _ => {
                let Some(id) = name.strip_suffix(".mp4") else {
                    return fail(404, "Unknown tutorial");
                };
                if id.len() != 2
                    || !id.bytes().all(|c| c.is_ascii_digit())
                    || !matches!(id.parse::<u8>(), Ok(1..=14))
                {
                    return fail(404, "Unknown tutorial");
                }
                "video/mp4"
            }
        };
        let path = if mime == "video/mp4" {
            dir.with_file_name("guide14").join(name)
        } else {
            dir.join(name)
        };
        let opened = tokio::task::spawn_blocking(move || -> Res<_> {
            crate::server_paths::no_links(&path)?;
            let mut file = std::fs::File::open(&path).map_err(err)?;
            let size = file.metadata().map_err(err)?.len();
            let mut bytes = Vec::new();
            if mime != "video/mp4" {
                if size > 512 * 1024 {
                    return Err("Tutorial asset too large".into());
                }
                file.read_to_end(&mut bytes).map_err(err)?;
            }
            Ok((file, size, bytes))
        })
        .await;
        let Ok(Ok((file, size, bytes))) = opened else {
            return fail(404, "Tutorial unavailable");
        };
        if mime != "video/mp4" {
            return response(200, bytes, mime);
        }
        let lease = match tokio::time::timeout(
            Duration::from_secs(10),
            self.streams.clone().acquire_owned(),
        )
        .await
        {
            Ok(Ok(permit)) => Arc::new(permit),
            _ => return fail(503, "Tutorial playback is busy"),
        };
        stream_file(file, size, mime, headers, head, stop, lease, check)
    }
}

// The same bounded range reader serves lesson clips and the local media preview.
// A long transfer rechecks the original caller's authorization once a second.
pub fn stream_file(
    mut file: std::fs::File,
    size: u64,
    mime: &str,
    headers: &HeaderMap,
    head: bool,
    stop: Arc<AtomicBool>,
    lease: Arc<OwnedSemaphorePermit>,
    check: impl Fn() -> Res<()> + Send + 'static,
) -> Response<Body> {
    let (start, count, status) =
        match crate::media::range(headers.get("range").and_then(|v| v.to_str().ok()), size) {
            Ok(v) => v,
            Err(_) => {
                let mut out = response(416, Body::empty(), "text/plain");
                out.headers_mut()
                    .insert("content-range", format!("bytes */{size}").parse().unwrap());
                return out;
            }
        };
    let body = if head {
        Body::empty()
    } else {
        let (tx, rx) = tokio::sync::mpsc::channel(2);
        let cancel = Arc::new(AtomicBool::new(false));
        let halt = cancel.clone();
        let held = lease.clone();
        tokio::task::spawn_blocking(move || {
            let _held = held;
            let send = (|| -> Res<()> {
                file.seek(SeekFrom::Start(start)).map_err(err)?;
                let mut remaining = count;
                let mut checked = Instant::now();
                while remaining > 0
                    && !halt.load(Ordering::Relaxed)
                    && !stop.load(Ordering::Relaxed)
                {
                    if checked.elapsed() >= Duration::from_secs(1) {
                        check()?;
                        checked = Instant::now();
                    }
                    let mut buf = vec![0; remaining.min(64 * 1024) as usize];
                    file.read_exact(&mut buf).map_err(err)?;
                    remaining -= buf.len() as u64;
                    if tx.blocking_send(Ok(Bytes::from(buf))).is_err() {
                        break;
                    }
                }
                Ok(())
            })();
            if let Err(e) = send {
                let _ = tx.blocking_send(Err(std::io::Error::other(e)));
            }
        });
        media_http::stream_body(rx, cancel, lease)
    };
    let mut out = response(status, body, mime);
    out.headers_mut()
        .insert("content-length", count.to_string().parse().unwrap());
    out.headers_mut()
        .insert("accept-ranges", "bytes".parse().unwrap());
    if status == 206 {
        out.headers_mut().insert(
            "content-range",
            format!("bytes {start}-{}/{size}", start + count - 1)
                .parse()
                .unwrap(),
        );
    }
    out
}
