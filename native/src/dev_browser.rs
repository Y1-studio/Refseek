//! Password-free DEV Browser. The Desktop owns the socket and its read-only viewer.
use crate::{
    library_api::LocalViewer,
    server_web::{asset, body, browser_status, fail, json_response, response},
    util::*,
};
use axum::{
    Router,
    body::{Body, HttpBody},
    extract::State,
    http::{HeaderMap, Request, Response},
};
use serde_json::{Value, json};
use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use tokio::sync::{Semaphore, oneshot};

const ADDRESS: &str = "127.0.0.1:8109";
const ORIGIN: &str = "http://127.0.0.1:8109";
const PAGE: &str = include_str!("../resources/server/web/index.html");
const ENTRY: &str = r#"<!doctype html><script>
for (const key of ['refseek-browser-appearance', 'refseek-guest-appearance']) {
    localStorage.setItem(key + '-crt', 'false');
    localStorage.setItem(key + '-gelatin-crt', 'false');
    localStorage.setItem(key + '-pixel-sidebar-crt', 'false');
}
location.replace(location.hash === '#tutorials' ? '/#tutorials' : '/');
</script>"#;

struct Viewer {
    library: LocalViewer,
    home: PathBuf,
    source: PathBuf,
    tutorials: Option<crate::tutorials::Guides>,
    stop: Arc<AtomicBool>,
    pages: crate::search_pages::Pages,
    jobs: crate::server_chat::Jobs,
    requests: Arc<Semaphore>,
    thumbnails: Arc<Semaphore>,
    searches: Arc<Semaphore>,
    streams: Arc<Semaphore>,
}
pub struct Host {
    stop: Arc<AtomicBool>,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}
pub fn start(home: &Path, readonly_source: Option<&Path>, library: LocalViewer) -> Res<Host> {
    let exe = std::env::current_exe().map_err(err)?;
    let dev = exe.parent().ok_or("Missing executable directory")?;
    let expected_library = readonly_source.map(Path::to_owned).unwrap_or_else(|| home.join("data/library"));
    let environments = dev.parent().ok_or("Missing environment directory")?;
    if dev.file_name() != Some("dev".as_ref())
        || environments.file_name() != Some("environments".as_ref())
        || canonical(home)? != canonical(&dev.join("home"))?
        || canonical(&library.library()?)? != canonical(&expected_library)?
    {
        return Err(
            "The local DEV Browser requires the isolated packaged DEV home and library".into(),
        );
    }
    let web = home.join("data/browser-local");
    for path in [home.to_path_buf(), home.join("data/library"), web.clone()] {
        crate::server_paths::no_links(&path)?;
    }
    std::fs::create_dir_all(&web).map_err(err)?;
    let socket = TcpListener::bind(ADDRESS)
        .map_err(|e| format!("DEV Browser cannot bind {ADDRESS}: {e}"))?;
    socket.set_nonblocking(true).map_err(err)?;
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Viewer {
        library,
        home: home.into(),
        tutorials: crate::tutorials::Guides::installed(),
        source: environments
            .parent()
            .ok_or("Missing source root")?
            .join("browser-debug"),
        stop: stop.clone(),
        pages: Default::default(),
        jobs: Default::default(),
        requests: Arc::new(Semaphore::new(32)),
        thumbnails: Arc::new(Semaphore::new(3)),
        searches: Arc::new(Semaphore::new(2)),
        streams: Arc::new(Semaphore::new(2)),
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(err)?;
    let (shutdown, done) = oneshot::channel();
    let service = state.clone();
    let worker=thread::Builder::new().name("dev-browser".into()).spawn(move||{
        runtime.block_on(async move{
            let socket=tokio::net::TcpListener::from_std(socket)?;
            let server=axum::serve(socket,Router::new().fallback(handler).with_state(service.clone()));
            tokio::select!{result=std::future::IntoFuture::into_future(server)=>result, _=done=>{service.jobs.stop_owner(None);Ok::<(),std::io::Error>(())}}
        }).ok();
        runtime.shutdown_timeout(Duration::from_secs(3));
    }).map_err(err)?;
    let host = Host {
        stop,
        shutdown: Some(shutdown),
        thread: Some(worker),
    };
    let pid = std::process::id();
    save_json(
        &web.join("http-session.json"),
        &json!({"pid":pid,"native_pid":pid,"implementation":"rust","url":format!("{ORIGIN}/"),"start_url":format!("{ORIGIN}/dev-start"),"library":display_path(&expected_library),"index_read_only":readonly_source.is_some(),"accounts":false,"tls":false,"tunnel":false}),
    )?;
    Ok(host)
}
fn accounts_required(home: &Path) -> Res<bool> {
    let dir = home.join("data/browser-local");

    match std::fs::read_to_string(dir.join(".env")) {
        Ok(content) => Ok(content
            .trim_start_matches('\u{feff}')
            .lines()
            .filter_map(|line| line.trim().split_once('='))
            .filter(|(key, _)| *key == "REFSEEK_ACCESS_MODE")
            .last()
            .is_some_and(|(_, mode)| mode.trim().eq_ignore_ascii_case("accounts"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(err(e)),
    }
}
fn page(html: impl Into<Body>) -> Response<Body> {
    let mut result = response(200, html, "text/html; charset=utf-8");
    result.headers_mut().insert("content-security-policy","default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' blob:; object-src 'none'; frame-ancestors 'none'; base-uri 'none'".parse().unwrap());
    result
}
fn query(input: &str) -> Value {
    let mut value = json!({});
    for (k, v) in url::form_urlencoded::parse(input.as_bytes()) {
        if matches!(k.as_ref(), "q" | "not" | "roots" | "excluded_roots" | "included_pdfs" | "excluded_pdfs") {
            value
                .as_object_mut()
                .unwrap()
                .entry(k.as_ref())
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .unwrap()
                .push(json!(v));
        } else {
            value[k.as_ref()] = json!(v);
        }
    }
    for key in ["page", "limit", "offset", "k", "o"] {
        if let Some(n) = value[key].as_str().and_then(|v| v.parse::<u64>().ok()) {
            value[key] = json!(n);
        }
    }
    for key in ["large", "strip", "lossless"] {
        if let Some(s) = value[key].as_str() {
            value[key] = json!(s == "1");
        }
    }
    if let Some(n) = value["not_weight"]
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
    {
        value["not_weight"] = json!(n);
    }
    if let Some(s) = value["kind"].as_str() {
        value["kind"] = json!(s.split(',').filter(|v| !v.is_empty()).collect::<Vec<_>>());
    }
    value
}
fn local_status(home: &Path, s: &Value) -> Value {
    let mut out = browser_status(s, false);
    let mut runtime = read_json::<Value>(&home.join("data/last-backend.json")).unwrap_or_default();
    let settings = read_json::<Value>(&home.join("data/settings.json")).unwrap_or_default();
    runtime = json!({"backend":runtime["backend"],"device_name":runtime["device"],"fallback":runtime["backend"]=="cpu"&&settings["backend"].as_str().unwrap_or("auto")=="auto"});
    out["roots"] = json!(
        s["roots"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| &r["path"])
            .collect::<Vec<_>>()
    );
    let stats=s["roots"].as_array().into_iter().flatten().map(|r|json!({"root":r["path"],"files":r["files"],"vectors":r["vectors"],"index_bytes":r["index_bytes"],"source_bytes":r["source_bytes"],"label":s["folder_labels"].get(key(Path::new(r["path"].as_str().unwrap_or("")))).cloned().unwrap_or_else(||json!({}))})).collect::<Vec<_>>();
    let extra = json!({"browser_implementation":"rust","queued_pages":true,"server_public":false,"can_mark_useless_pages":true,"folder_analysis":s["folder_analysis"],"native_version":s["version"],
        "model":"embeddinggemma-2-Q8","api_type":"native shared library","api_url":"same native engine","data_dir":s["library"],"index_read_only":s["index_read_only"],
        "runtime":runtime,"root_stats":stats,"kind_filter":s["index_kinds"],"index_settings":{"dimension":s["dimension"],"locked":s["locked"],
        "choices":[128,256,512,768],"kinds":s["index_kinds"],"prepare_workers":s["prepare_workers"],"max_prepare_workers":s["max_prepare_workers"],"estimates":[]},
        "storage":{"format":"per-folder","folders":stats.len()}});
    out.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    out
}
async fn handler(State(s): State<Arc<Viewer>>, request: Request<Body>) -> Response<Body> {
    let head = request.method() == "HEAD";
    let mut result = dispatch(s, request).await;
    if head {
        if !result.headers().contains_key("content-length")
            && let Some(n) = result.body().size_hint().exact()
        {
            result
                .headers_mut()
                .insert("content-length", n.to_string().parse().unwrap());
        }
        *result.body_mut() = Body::empty();
    }
    // Each request to the same origin is independently authorized.
    result.headers_mut().remove("connection");
    result
}
async fn dispatch(s: Arc<Viewer>, request: Request<Body>) -> Response<Body> {
    let headers = request.headers();
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !matches!(host, "localhost:8109" | "127.0.0.1:8109")
        || [
            "cf-ray",
            "cf-connecting-ip",
            "forwarded",
            "x-forwarded-for",
            "x-forwarded-host",
            "x-forwarded-proto",
        ]
        .iter()
        .any(|h| headers.contains_key(*h))
        || headers
            .get("origin")
            .is_some_and(|o| o.to_str().ok() != Some(&format!("http://{host}")))
    {
        return fail(403, "Use the direct development Browser address");
    }
    if accounts_required(&s.home).unwrap_or(true) {
        return fail(503, "Account mode requires the account-protected listener");
    }
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let get = method == "GET" || method == "HEAD";
    if !get && method != "POST" {
        return fail(405, "Method not allowed");
    }
    let _request = match s.requests.clone().try_acquire_owned() {
        Ok(p) => p,
        Err(_) => return fail(503, "Browser is busy"),
    };
    if get {
        if let Some(name) = path.strip_prefix("/dev-tutorials/") {
            let Some(guides) = &s.tutorials else { return fail(404, "Tutorials unavailable") };
            return guides.serve(name, headers, method == "HEAD", s.stop.clone(), || Ok(())).await;
        }
        if let Some(asset) = asset(&path) {
            return asset;
        }
        match path.as_str() {
            "/dev-start" => return page(ENTRY),
            "/" | "/index.html" => {
                let mut html = PAGE.replacen(
                    "<html lang=\"en\">",
                    "<html lang=\"en\" data-viewer=\"true\">",
                    1,
                );
                if s.tutorials.is_some() {
                    html = crate::tutorials::Guides::add_player(html);
                }
                return page(html);
            }
            "/match" => return page(include_str!("../resources/server/web/match.html")),
            "/focus" | "/research" | "/style-report" => {
                let file = match path.as_str() {
                    "/focus" => "egl/focus.html",
                    "/research" => "research/report.html",
                    _ => "style-models/report.html",
                };
                return match std::fs::read(s.source.join(file)) {
                    Ok(bytes) => page(bytes),
                    Err(_) => fail(404, "Report unavailable"),
                };
            }
            "/api/style_models" => {
                return json_response(
                    json!({"available":true,"default_method":"style_contrastive","native_shared":true}),
                );
            }
            "/api/job" => return json_response(json!({"running":false})),
            _ => {}
        }
    }
    let level = crate::folder_labels::ContentLevel::from_cookie(
        headers.get("cookie").and_then(|v| v.to_str().ok()).unwrap_or_default(),
    );
    if path.starts_with("/api/search_page/") && (method == "GET" || method == "POST") {
        let scope = match s.library.library().and_then(|lib| crate::search_pages::scope(&lib, &s.home, &[], level as u8)) {
            Ok(scope) => scope, Err(_) => return fail(503, "Library visibility is unavailable"),
        };
        let viewer = s.library.clone();
        let stop = s.stop.clone();
        let searches = s.searches.clone();
        return s.pages.handle(request, "local".into(), "local".into(), scope, move |mut value| async move {
            for key in ["allowed_roots", "__public_scope", "show_spicy", "photo_view"] { value.as_object_mut().unwrap().remove(key); }
            value["content_level"] = json!(level as u8);
            let Ok(permit) = searches.acquire_owned().await else { return fail(503, "Viewer is stopping"); };
            match tokio::task::spawn_blocking(move || {
                let _permit = permit;
                viewer.read("/v1/browser_search", &value, &stop)
            }).await {
                Ok(Ok((bytes, mime))) => response(200, bytes, &mime),
                Ok(Err(e)) => fail(400, &e),
                Err(_) => fail(503, "Library worker unavailable"),
            }
        }).await;
    }
    if get && path == "/pdf-download" {
        let query = query(request.uri().query().unwrap_or(""));
        let Some(book) = query["path"].as_str().map(PathBuf::from) else { return fail(400, "Choose a PDF"); };
        let lease = match s.streams.clone().try_acquire_owned() {
            Ok(lease) => Arc::new(lease),
            Err(_) => return fail(503, "Downloads are busy; try again shortly"),
        };
        let viewer = s.library.clone();
        return crate::server_web::media_http::pdf_download(method == "HEAD", s.stop.clone(), lease,
            move |cancel| viewer.pdf_download(&book, level, cancel),
            move |path| s.library.check_pdf_download(path, level),
        ).await;
    }
    if method == "POST" && path == "/api/useless_pages" {
        if headers.get("origin").and_then(|h| h.to_str().ok()) != Some(format!("http://{host}").as_str()) {
            return fail(403, "Same-origin request required");
        }
        let report = match body(request, 65536).await.and_then(|value| serde_json::from_value(value).map_err(err)) {
            Ok(report) => report,
            Err(_) => return fail(400, "Choose an indexed image or a numbered PDF page"),
        };
        return match tokio::task::spawn_blocking(move || s.library.report_useless_page(report, level)).await {
            Ok(Ok(())) => json_response(json!({"marked":true})),
            Ok(Err(_)) => fail(400, "The indexed image or PDF page is unavailable for reporting"),
            Err(_) => fail(503, "Could not save the useless-page report"),
        };
    }
    if get && let Some(id) = path.strip_prefix("/media/") {
        return serve_media(
            s,
            id,
            headers,
            request.uri().query().unwrap_or(""),
            method == "HEAD",
            level,
        )
        .await;
    }
    let route = match (get, path.as_str()) {
        (true, "/api/status" | "/api/roots") | (false, "/refseek/v1/state") => "/v1/state",
        (true, "/api/media") | (false, "/refseek/v1/media") => "/v1/media",
        (true, "/api/visibility") => "/v1/visibility",
        (true, "/api/search" | "/api/focus_examples") | (false, "/api/search_image") => {
            "/v1/browser_search"
        }
        (true, "/thumb") | (false, "/refseek/v1/image") => "/v1/image",
        (true, "/file") | (false, "/refseek/v1/file") => "/v1/file",
        (false, "/refseek/v1/search") => "/v1/search",
        (false, "/refseek/v1/folders") => "/v1/folders",
        (false, "/refseek/v1/media_chunk") => "/v1/media_chunk",
        (false, "/refseek/v1/session") => {
            return json_response(json!({"protocol":1,"owner":false,"csrf":""}));
        }
        (_, p) if p.starts_with("/api/chat") => "chat",
        (
            _,
            "/users"
            | "/api/users"
            | "/api/users/remove"
            | "/api/invites/generate"
            | "/api/folder_labels"
            | "/api/useless_pages"
            | "/refseek/v1/useless_pages"
            | "/refseek/v1/useless_pages_import"
            | "/api/index"
            | "/api/forget"
            | "/api/cleanup_snapshots"
            | "/api/index_settings"
            | "/api/index_report"
            | "/api/cancel"
            | "/refseek/v1/cancel"
            | "/refseek/v1/action"
            | "/api/match",
        ) => return fail(403, "Host administration is available in Desktop"),
        _ => return fail(404, "Viewer route unavailable"),
    };
    let mut value = if get {
        query(request.uri().query().unwrap_or(""))
    } else {
        match body(request, 72 * 1024 * 1024).await {
            Ok(v) => v,
            Err(e) => return fail(400, &e),
        }
    };
    if path == "/api/focus_examples" {
        let text = value["q"]
            .get(0)
            .and_then(Value::as_str)
            .unwrap_or("landscape painting")
            .chars()
            .take(300)
            .collect::<String>();
        value = json!({"q":text,"kind":["image"],"k":8});
    }
    if route == "chat" {
        return chat(s, &path, get, value, level);
    }
    for key in [
        "allowed_roots",
        "__public_scope",
        "show_spicy",
        "content_level",
        "photo_view",
    ] {
        value.as_object_mut().unwrap().remove(key);
    }
    value["content_level"] = json!(level as u8);
    if get && route == "/v1/file" {
        value["photo_view"] = json!(value["view"] == "1");
    }
    let slots = match route {
        "/v1/media_chunk" => Some(&s.streams),
        "/v1/search" | "/v1/folders" | "/v1/browser_search" => Some(&s.searches),
        "/v1/image" if value["large"] != true => Some(&s.thumbnails),
        _ => None,
    };
    let permit = if let Some(slots) = slots {
        match tokio::time::timeout(Duration::from_secs(10), slots.clone().acquire_owned()).await {
            Ok(Ok(p)) => Some(p),
            _ => return fail(503, "Viewer is busy; retry shortly"),
        }
    } else {
        None
    };
    let filename = value["path"]
        .as_str()
        .and_then(|v| Path::new(v).file_name())
        .map(|s| encode_filename(&s.to_string_lossy()))
        .unwrap_or_default();
    let viewer = s.library.clone();
    let stop = s.stop.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        viewer.read(route, &value, &stop)
    })
    .await;
    let (bytes, mime) = match result {
        Ok(Ok(data)) => data,
        Ok(Err(e)) => return fail(400, &e),
        Err(_) => return fail(503, "Library worker unavailable"),
    };
    if route == "/v1/state" {
        let mut state: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => return fail(503, "Invalid library state"),
        };
        return match path.as_str() {
            "/api/status" => json_response(local_status(&s.home, &state)),
            "/api/roots" => json_response(
                json!({"roots":state["roots"].as_array().into_iter().flatten().map(|r|&r["path"]).collect::<Vec<_>>()}),
            ),
            _ => {
                state["owner"] = json!(false);
                state["host"] = json!("");
                json_response(state)
            }
        };
    }
    if path == "/api/focus_examples" {
        let mut data: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => return fail(503, "Invalid search result"),
        };
        if let Some(rows) = data["results"].as_array_mut() {
            for row in rows {
                row["name"] = row["rel"].clone();
            }
        }
        return json_response(data);
    }
    let mut out = response(200, bytes, &mime);
    if route == "/v1/file" {
        let disposition = if mime.starts_with("image/") {
            "inline"
        } else {
            "attachment"
        };
        out.headers_mut().insert(
            "content-disposition",
            format!("{disposition}; filename*=UTF-8''{filename}")
                .parse()
                .unwrap(),
        );
    }
    out
}

fn encode_filename(name: &str) -> String {
    url::form_urlencoded::byte_serialize(name.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

async fn serve_media(
    s: Arc<Viewer>,
    id: &str,
    headers: &HeaderMap,
    query_string: &str,
    head: bool,
    level: crate::folder_labels::ContentLevel,
) -> Response<Body> {
    let lease = match s.streams.clone().try_acquire_owned() {
        Ok(v) => Arc::new(v),
        Err(_) => return fail(503, "Playback is busy"),
    };
    let lookup = json!({"id":id,"content_level":level as u8});
    let viewer = s.library.clone();
    let policy = lookup.clone();
    let opened = tokio::task::spawn_blocking(move || -> Res<_> {
        let item = viewer.media(&policy)?;
        let file = crate::media::open(&item)?;
        Ok((item, file))
    })
    .await;
    let (item, file) = match opened {
        Ok(Ok(v)) => v,
        _ => return fail(404, "Media is unavailable"),
    };
    let mut out = crate::tutorials::stream_file(
        file, item.size, crate::media::mime(&item.path), headers, head, s.stop.clone(), lease,
        move || s.library.media(&lookup).map(|_| ()),
    );
    if query(query_string)["download"] == "1" {
        let name = item.path.file_name().unwrap_or_default().to_string_lossy();
        let encoded = encode_filename(&name);
        out.headers_mut().insert(
            "content-disposition",
            format!("attachment; filename*=UTF-8''{encoded}")
                .parse()
                .unwrap(),
        );
    }
    out
}

fn chat(s: Arc<Viewer>, path: &str, get: bool, value: Value, level: crate::folder_labels::ContentLevel) -> Response<Body> {
    let owner = hash(b"127.0.0.1"); // Preserve the existing loopback Browser history key.
    let scope = match level {
        crate::folder_labels::ContentLevel::Standard => "filtered",
        crate::folder_labels::ContentLevel::Spicy => "spicy",
        crate::folder_labels::ContentLevel::Degenerate => "degenerate",
    };
    match (get, path) {
        (true, "/api/chat/status") => {
            let configured = crate::chat_config::Configuration::load(&s.home)
                .is_ok_and(|c| c.controls["server"].as_str().is_some_and(|v| !v.is_empty()));
            json_response(
                json!({"configured":configured,"configuration_owner":"desktop","history_key":owner}),
            )
        }
        (true, "/api/chat/job") | (false, "/api/chat/stop") => {
            if !get && (value.as_object().is_none_or(|m| m.len() != 1) || !value["id"].is_string())
            {
                return fail(400, "Only the chat request id is accepted");
            }
            let Some(job) = s
                .jobs
                .get(value["id"].as_str().unwrap_or(""), &owner, scope)
            else {
                return fail(404, "Chat request not found");
            };
            if !get {
                job.stop();
                return json_response(json!({"ok":true}));
            }
            match job.snapshot() {
                Ok(v) => json_response(v),
                Err(e) => fail(503, &e),
            }
        }
        (false, "/api/chat/send") => {
            let input = match crate::server_chat::Input::parse(value) {
                Ok(v) => v,
                Err(e) => return fail(400, &e),
            };
            let mut config = match crate::chat_config::Configuration::load(&s.home) {
                Ok(c) if c.controls["server"].as_str().is_some_and(|v| !v.is_empty()) => c,
                _ => return fail(400, "Configure the local chat server in Desktop first"),
            };
            // This host-owned configuration already enables local operator chat.
            // The separate public web_enabled setting remains enforced on its listener.
            config.web_enabled = true;
            let (id, job) = match s.jobs.create(owner, "local".into(), scope.into()) {
                Ok(v) => v,
                Err(e) => return fail(429, &e),
            };
            let watch = job.clone();
            let task = tokio::task::spawn_blocking(move || {
                let result =
                    crate::server_chat::run_with_images(&job, input, &config, &|v, cancel| {
                        let mut payload = v.clone();
                        payload["content_level"] = json!(level as u8);
                        s.library.read("/v1/image", &payload, cancel)
                    });
                job.finish(result);
            });
            tokio::spawn(async move {
                if tokio::time::timeout(Duration::from_secs(300), task)
                    .await
                    .is_err()
                {
                    watch.stop();
                }
            });
            json_response(json!({"id":id}))
        }
        _ => fail(403, "Configure chat only in Desktop"),
    }
}
