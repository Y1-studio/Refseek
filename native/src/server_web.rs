//! Public Rust HTTP origin. Authentication precedes bodies; management never has a route.
#[path="server_media.rs"] pub(crate) mod media_http;
#[path="server_feature_checks.rs"] mod feature_checks;
pub fn feature_check(root:&Path,assets:&Path)->Res<Value>{feature_checks::run(root,assets)}
use crate::{
    library_api::ReadService,
    server_accounts::{Accounts, Session},
    server_config::Config,
    util::*,
};
use axum::{
    Router,
    body::Body,
    extract::{Extension, State},
    http::{HeaderMap, Request, Response},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::{Path,PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;
trait Transport: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Transport for T {}
type Stream = Box<dyn Transport>;
const COOKIE: &str = "__Host-refseek_session";
// Quotas survive disconnected HTTP futures until their blocking work finishes.
struct PreviewLease {
    _global: tokio::sync::OwnedSemaphorePermit,
    _account: tokio::sync::OwnedSemaphorePermit,
    _normal: Option<tokio::sync::OwnedSemaphorePermit>,
}
async fn preview_lease(shared: &Shared, name: &str, large:bool, original:bool) -> Res<Arc<PreviewLease>> {
    let account = account_slots(shared, &format!("preview:{}:{name}",if original{"download"}else{"image"}))?;
    tokio::time::timeout(Duration::from_secs(15), async {
        let normal=if original{None}else{Some(if large{shared.preview_large.clone()}else{shared.preview_normal.clone()}.acquire_owned().await.map_err(err)?)};
        let account = account.acquire_owned().await.map_err(err)?;
        let global = if original{shared.downloads.clone()}else{shared.previews.clone()}
            .acquire_owned()
            .await
            .map_err(err)?;
        Ok(Arc::new(PreviewLease {
            _global: global,
            _account: account,
            _normal: normal,
        }))
    })
    .await
    .map_err(|_| "Preview wait timed out".to_string())?
}
fn account_slots(shared: &Shared, name: &str) -> Res<Arc<Semaphore>> {
    let mut map = shared.account_previews.lock().map_err(err)?;
    map.retain(|_, s| s.strong_count() > 0);
    Ok(match map.get(name).and_then(|s| s.upgrade()) {
        Some(s) => s,
        None => {
            let s = Arc::new(Semaphore::new(if name.starts_with("preview:"){4}else{1}));
            map.insert(name.into(), Arc::downgrade(&s));
            s
        }
    })
}
struct GuardedBody {
    bytes: Vec<u8>,
    at: usize,
    _lease: Arc<PreviewLease>,
}
impl axum::body::HttpBody for GuardedBody {
    type Data = axum::body::Bytes;
    type Error = std::convert::Infallible;
    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        if self.at == self.bytes.len() {
            return std::task::Poll::Ready(None);
        }
        let end = (self.at + 65536).min(self.bytes.len());
        let chunk = axum::body::Bytes::copy_from_slice(&self.bytes[self.at..end]);
        self.at = end;
        std::task::Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))))
    }
}
/// A stalled receiver cannot retain a download and its processing lease forever.
struct WriteTimeout {
    stream: Stream,
    prefix: std::io::Cursor<Vec<u8>>,
    deadline: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
}
impl tokio::io::AsyncRead for WriteTimeout {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        ctx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let at = self.prefix.position() as usize;
        if at < self.prefix.get_ref().len() {
            let end = (at + buffer.remaining()).min(self.prefix.get_ref().len());
            buffer.put_slice(&self.prefix.get_ref()[at..end]);
            self.prefix.set_position(end as u64);
            return std::task::Poll::Ready(Ok(()));
        }
        std::pin::Pin::new(&mut self.stream).poll_read(ctx, buffer)
    }
}
/// Inspect original framing before Hyper normalizes headers (it removes CL
/// when TE is present). Single-request connections prevent pipeline ambiguity.
async fn original_headers(stream: &mut Stream) -> Res<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut bytes = Vec::with_capacity(16384);
        let mut block = [0u8; 4096];
        let end = loop {
            let n = stream.read(&mut block).await.map_err(err)?;
            if n == 0 {
                return Err("Incomplete headers".into());
            }
            bytes.extend_from_slice(&block[..n]);
            if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                if at + 4 > 16384 {
                    return Err("Headers exceed the limit".into());
                }
                break at + 4;
            }
            if bytes.len() >= 16384 {
                return Err("Headers exceed the limit".into());
            }
        };
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        if !request.parse(&bytes[..end]).map_err(err)?.is_complete()
            || request.version != Some(1)
            || !request
                .path
                .is_some_and(|p| p.starts_with('/') && !p.starts_with("//"))
        {
            return Err("Invalid request headers".into());
        }
        let lengths = request
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("content-length"))
            .count();
        let encodings = request
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("transfer-encoding"))
            .collect::<Vec<_>>();
        if lengths > 1
            || encodings.len() > 1
            || lengths > 0 && !encodings.is_empty()
            || encodings
                .first()
                .is_some_and(|h| !h.value.eq_ignore_ascii_case(b"chunked"))
        {
            return Err("Ambiguous request framing".into());
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| "Headers timed out".to_string())?
}
impl tokio::io::AsyncWrite for WriteTimeout {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        ctx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        use std::future::Future;
        let result = std::pin::Pin::new(&mut self.stream).poll_write(ctx, bytes);
        if result.is_ready() {
            self.deadline = None;
            return result;
        }
        let timer = self
            .deadline
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(Duration::from_secs(30))));
        if timer.as_mut().poll(ctx).is_ready() {
            return std::task::Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Response write timed out",
            )));
        }
        std::task::Poll::Pending
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        ctx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        use std::future::Future;
        let result = std::pin::Pin::new(&mut self.stream).poll_flush(ctx);
        if result.is_ready() {
            self.deadline = None;
            return result;
        }
        let timer = self
            .deadline
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(Duration::from_secs(30))));
        if timer.as_mut().poll(ctx).is_ready() {
            return std::task::Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Response flush timed out",
            )));
        }
        std::task::Poll::Pending
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        ctx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(ctx)
    }
}
struct Shared {
    host: String,
    origin: String,
    lan: bool,
    tutorials: Option<crate::tutorials::Guides>,
    published: Vec<PathBuf>,
    accounts: Accounts,
    service: Arc<ReadService>,
    stop: Arc<AtomicBool>,
    expensive: Arc<Semaphore>,
    previews: Arc<Semaphore>,
    preview_normal: Arc<Semaphore>,
    preview_large: Arc<Semaphore>,
    downloads: Arc<Semaphore>,
    account_previews: Mutex<HashMap<String, std::sync::Weak<Semaphore>>>,
    logins: Arc<Semaphore>,
    attempts: Mutex<HashMap<String, (Instant, u32)>>,
    jobs: Mutex<Vec<std::sync::Weak<AtomicBool>>>,
    sessions: LaunchSessions,
    pages: crate::search_pages::Pages,
    chat: crate::server_chat::Jobs,
}
// A valid database token must also have been issued by this running server.
// Store only digests, keep the existing cookie/database/password formats, and bound memory.
#[derive(Default)]
struct LaunchSessions(Mutex<HashMap<String, Instant>>);
impl LaunchSessions {
    fn add(&self, token: &str) -> Res<()> {
        let mut sessions = self.0.lock().map_err(err)?;
        sessions.retain(|_, at| at.elapsed() < Duration::from_secs(12 * 3600));
        if sessions.len() >= 4096 {
            return Err("Session capacity reached".into());
        }
        sessions.insert(hash(token.as_bytes()), Instant::now());
        Ok(())
    }
    fn accepts(&self, token: &str) -> bool {
        token.len() == 43
            && self.0.lock().ok().is_some_and(|sessions| {
                sessions
                    .get(&hash(token.as_bytes()))
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(12 * 3600))
            })
    }
    fn remove(&self, token: &str) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.remove(&hash(token.as_bytes()));
        }
    }
}
pub struct Host {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub url: String,
    pub port: u16,
    pub fingerprint: Option<String>,
    pub certificate: Option<PathBuf>,
}
impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn listener(address: std::net::Ipv4Addr, port: u16) -> Res<std::net::TcpListener> {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn setsockopt(socket: usize, level: i32, name: i32, value: *const u8, len: i32) -> i32;
    }
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )
    .map_err(err)?;
    let yes = 1i32;
    if unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            0xffff,
            -5,
            (&yes as *const i32).cast(),
            4,
        )
    } != 0
    {
        return Err("Cannot reserve the origin port exclusively".into());
    }
    socket
        .bind(&SocketAddr::from((address, port)).into())
        .map_err(|_| "Origin port is already in use or unavailable".to_string())?;
    socket.listen(32).map_err(err)?;
    socket.set_nonblocking(true).map_err(err)?;
    Ok(socket.into())
}
pub fn start(
    config: &Config,
    published: Vec<PathBuf>,
    accounts: Accounts,
    service: Arc<ReadService>,
) -> Res<Host> {
    let origin = config.origin()?;
    let address = if config.lan {
        config.lan_ip()?
    } else {
        std::net::Ipv4Addr::LOCALHOST
    };
    let host = if config.lan {
        format!("{address}:{}", config.port)
    } else {
        config.host()?
    };
    if !accounts.list()?.iter().any(|u| u.owner) {
        return Err("Create an owner account before starting".into());
    }
    let listener = listener(address, config.port)?;
    let tls = if config.lan {
        Some(crate::server_tls::prepare(&accounts.root, address)?)
    } else {
        None
    };
    let fingerprint = tls.as_ref().map(|t| t.fingerprint.clone());
    let certificate = tls.as_ref().map(|t| t.certificate.clone());
    let tls = tls.map(|t| t.acceptor);
    let port = listener.local_addr().map_err(err)?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Shared {
        host: host.clone(),
        origin: origin.clone(),
        lan: config.lan,
        tutorials: if config.lan { crate::tutorials::Guides::installed() } else { None },
        published,
        accounts,
        service,
        stop: stop.clone(),
        expensive: Arc::new(Semaphore::new(2)),
        previews: Arc::new(Semaphore::new(4)),
        preview_normal: Arc::new(Semaphore::new(3)),
        preview_large: Arc::new(Semaphore::new(1)),
        downloads: Arc::new(Semaphore::new(2)),
        account_previews: Mutex::new(HashMap::new()),
        logins: Arc::new(Semaphore::new(2)),
        attempts: Mutex::new(HashMap::new()),
        jobs: Mutex::new(vec![]),
        sessions: LaunchSessions::default(),
        pages: Default::default(),
        chat: crate::server_chat::Jobs::default(),
    });
    let (runtime_tx, runtime_rx) = std::sync::mpsc::sync_channel(1);
    let stopping = stop.clone();
    let thread = std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(16)
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(_) => {
                let _ = runtime_tx.send(false);
                return;
            }
        };
        runtime.block_on(async{let listener=match tokio::net::TcpListener::from_std(listener){Ok(l)=>l,Err(_)=>{let _=runtime_tx.send(false);return;}};let _=runtime_tx.send(true);
            let connections=Arc::new(Semaphore::new(32));let router=Router::new().fallback(handle).with_state(shared.clone());let mut tasks=tokio::task::JoinSet::new();
            loop{tokio::select!{accepted=listener.accept()=>{let Ok((stream,peer))=accepted else{break;};let Ok(permit)=connections.clone().try_acquire_owned()else{if !shared.lan{let _=stream.try_write(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");}continue;};
                if shared.lan&&!lan_peer(peer.ip()){continue;}let tls=tls.clone();let app=router.clone().layer(Extension(peer));tasks.spawn(async move{let _permit=permit;let mut stream:Stream=if let Some(tls)=tls{match tokio::time::timeout(Duration::from_secs(10),tls.accept(stream)).await{Ok(Ok(s))=>Box::new(s),_=>return}}else{Box::new(stream)};let prefix=match original_headers(&mut stream).await{Ok(v)=>v,Err(_)=>{use tokio::io::AsyncWriteExt;let _=tokio::time::timeout(Duration::from_secs(2),async{stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;stream.flush().await}).await;return;}};let mut builder=hyper::server::conn::http1::Builder::new();builder.keep_alive(false).timer(hyper_util::rt::TokioTimer::new()).header_read_timeout(Duration::from_secs(10)).max_headers(64).max_buf_size(16384);let _=builder.serve_connection(hyper_util::rt::TokioIo::new(WriteTimeout{stream,prefix:std::io::Cursor::new(prefix),deadline:None}),hyper_util::service::TowerToHyperService::new(app)).await;});},
                _=tokio::time::sleep(Duration::from_millis(50))=>{if stopping.load(Ordering::Relaxed){break;}},Some(_)=tasks.join_next(),if !tasks.is_empty()=>{}}
            }
            shared.chat.stop_owner(None);
            if let Ok(jobs)=shared.jobs.lock(){for job in jobs.iter().filter_map(|w|w.upgrade()){job.store(true,Ordering::Relaxed);}}tasks.abort_all();while tasks.join_next().await.is_some(){}
        });
        runtime.shutdown_timeout(Duration::from_secs(1));
    });
    if !runtime_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or(false)
    {
        stop.store(true, Ordering::Relaxed);
        let _ = thread.join();
        return Err("Rust server runtime could not start".into());
    }
    Ok(Host {
        stop,
        thread: Some(thread),
        url: format!("{origin}/"),
        port,
        fingerprint,
        certificate,
    })
}
pub(crate) fn response(status: u16, bytes: impl Into<Body>, ctype: &str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("connection", "close")
        .header("content-type", ctype)
        .header("cache-control", "no-store")
        .header("x-content-type-options", "nosniff")
        .header("referrer-policy", "no-referrer")
        .header("x-frame-options", "DENY")
        .header(
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'; base-uri 'none'",
        )
        .body(bytes.into())
        .expect("static response")
}
pub(crate) fn fail(status: u16, message: &str) -> Response<Body> {
    response(
        status,
        json!({"error":message}).to_string(),
        "application/json",
    )
}
pub(crate) fn json_response(value: Value) -> Response<Body> {
    response(200, value.to_string(), "application/json")
}
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    if headers.get_all(name).iter().count() != 1 {
        return None;
    }
    headers.get(name)?.to_str().ok()
}
fn lan_peer(ip: std::net::IpAddr) -> bool {
    matches!(ip,std::net::IpAddr::V4(v) if v.is_private()||v.is_loopback())
}
fn trusted(shared: &Shared, headers: &HeaderMap, peer: SocketAddr) -> bool {
    if shared.lan {
        return lan_peer(peer.ip())
            && header(headers, "host") == Some(shared.host.as_str())
            && !headers.keys().any(|name| {
                name.as_str().starts_with("x-forwarded-")
                    || ["forwarded", "cf-connecting-ip", "x-real-ip"].contains(&name.as_str())
            });
    }
    peer.ip().is_loopback()
        && header(headers, "host")
            .is_some_and(|h| h == shared.host || h == format!("{}:443", shared.host))
        && header(headers, "x-forwarded-proto") == Some("https")
        && header(headers, "cf-connecting-ip").is_some_and(|ip| {
            ip.parse::<std::net::IpAddr>()
                .is_ok_and(|ip| !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast())
        })
        && !headers.contains_key("forwarded")
        && (!headers.contains_key("x-forwarded-host")
            || header(headers, "x-forwarded-host")
                .is_some_and(|host| host == shared.host || host == format!("{}:443", shared.host)))
}
fn cookie(headers: &HeaderMap) -> Option<String> {
    let mut value = None;
    for part in header(headers, "cookie")?.split(';') {
        let (name, v) = part.trim().split_once('=')?;
        if name == COOKIE {
            if value.is_some() {
                return None;
            }
            value = Some(v.to_string());
        }
    }
    value
}
fn cookie_header(token: &str, age: u32) -> String {
    format!("{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={age}")
}
fn limited(shared: &Shared, key: String, max: u32) -> bool {
    let Ok(mut entries) = shared.attempts.lock() else {
        return true;
    };
    if entries.len() >= 4096 {
        entries.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(60));
    }
    if entries.len() >= 4096 && !entries.contains_key(&key) {
        return true;
    }
    let row = entries.entry(key).or_insert((Instant::now(), 0));
    if row.0.elapsed() >= Duration::from_secs(60) {
        *row = (Instant::now(), 0);
    }
    row.1 += 1;
    row.1 > max
}
struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}
pub(crate) async fn body(request: Request<Body>, max: usize) -> Res<Value> {
    if request.headers().get("content-encoding").is_some()
        || header(request.headers(), "content-type").is_none_or(|c| {
            !c.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
    {
        return Err("Send an uncompressed JSON request".into());
    }
    if request.headers().get_all("content-length").iter().count() > 1
        || request.headers().contains_key("content-length")
            && request.headers().contains_key("transfer-encoding")
    {
        return Err("Ambiguous request framing".into());
    }
    if let Some(length) = header(request.headers(), "content-length") {
        if length.parse::<usize>().map_err(err)? > max {
            return Err("Request exceeds the limit".into());
        }
    }
    let bytes = tokio::time::timeout(
        Duration::from_secs(30),
        axum::body::to_bytes(request.into_body(), max),
    )
    .await
    .map_err(|_| "Upload timed out".to_string())?
    .map_err(|_| "Request exceeds the limit".to_string())?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid JSON request".to_string())?;
    if !value.is_object() {
        return Err("Expected a JSON object".into());
    }
    Ok(value)
}
async fn revoked(accounts:Accounts,token:String){loop{tokio::time::sleep(Duration::from_millis(500)).await;let accounts=accounts.clone();let token=token.clone();if !matches!(tokio::task::spawn_blocking(move||accounts.session(&token)).await,Ok(Ok(Some(_)))){return;}}}
async fn core(shared: Arc<Shared>, route: &'static str, value: Value) -> Res<(Vec<u8>, String)> {
    core_guarded(shared, route, value, None).await
}
async fn library_status(shared: Arc<Shared>, value: Value, deadline: Duration) -> Res<Option<(Vec<u8>, String)>> {
    let waiter = Arc::new(AtomicBool::new(false));
    let _cancel_wait = Cancel(waiter.clone());
    let task = tokio::task::spawn_blocking(move || shared.service.shared_status(&value, &waiter, &shared.stop));
    match tokio::time::timeout(deadline, task).await {
        Ok(result) => result.map_err(err)?.map(Some),
        Err(_) => Ok(None),
    }
}
async fn core_guarded(
    shared: Arc<Shared>,
    route: &'static str,
    value: Value,
    lease: Option<Arc<PreviewLease>>,
) -> Res<(Vec<u8>, String)> {
    let cancel = Arc::new(AtomicBool::new(false));
    let _cancel_on_drop = Cancel(cancel.clone());
    {
        let mut jobs = shared.jobs.lock().map_err(err)?;
        jobs.retain(|w| w.strong_count() > 0);
        jobs.push(Arc::downgrade(&cancel));
    }
    let stopping = cancel.clone();
    let service = shared.service.clone();
    let task = tokio::task::spawn_blocking(move || {
        let _lease = lease;
        service.call(route, &value, &cancel)
    });
    match tokio::time::timeout(
        Duration::from_secs(120),
        task,
    )
    .await
    {
        Ok(result) => result.map_err(err)?,
        Err(_) => {
            stopping.store(true, Ordering::Relaxed);
            Err("Request timed out".into())
        }
    }
}
async fn handle(
    State(shared): State<Arc<Shared>>,
    Extension(peer): Extension<SocketAddr>,
    request: Request<Body>,
) -> Response<Body> {
    if request.headers().get_all("content-length").iter().count() > 1
        || request
            .headers()
            .get_all("transfer-encoding")
            .iter()
            .count()
            > 1
        || request.headers().contains_key("content-length")
            && request.headers().contains_key("transfer-encoding")
    {
        return fail(400, "Ambiguous request framing");
    }
    if shared.stop.load(Ordering::Relaxed) {
        return fail(503, "Server is stopping");
    }
    if !trusted(&shared, request.headers(), peer) {
        return fail(403, "Use the configured HTTPS server address");
    }
    let path = request.uri().path().to_string();
    let method = request.method().as_str().to_string();
    let headers = request.headers().clone();
    let level=crate::folder_labels::ContentLevel::from_cookie(header(&headers,"cookie").unwrap_or_default());
    if method != "GET" && method != "POST" && method!="HEAD" {
        return fail(405, "Method not allowed");
    }
    if method == "POST" && header(&headers, "origin") != Some(shared.origin.as_str()) {
        return fail(403, "Same-origin request required");
    }
    if method == "GET" && path == "/login" {
        return login_page();
    }
    if method == "GET" {
        if let Some(asset) = asset(&path) {
            return asset;
        }
    }
    if method == "POST" && ["/api/login","/api/invite/redeem"].contains(&path.as_str()) {
        let ip = if shared.lan {
            peer.ip().to_string()
        } else {
            header(&headers, "cf-connecting-ip")
                .unwrap_or("")
                .to_string()
        };
        if limited(&shared, format!("ip:{ip}"), 8) {
            return fail(429, "Too many sign-in attempts");
        }
        let Ok(permit) = shared.logins.clone().try_acquire_owned() else {
            return fail(429, "Sign-in is busy; try again shortly");
        };
        let value = match body(request, 65536).await {
            Ok(v) => v,
            Err(_) => return fail(400, "Invalid login request"),
        };
        let name = value["username"].as_str().unwrap_or("").to_string();
        let password = value["password"].as_str().unwrap_or("").to_string();
        if name.len() > 64
            || password.len() > 512
            || limited(&shared, format!("user:{}", name.to_ascii_lowercase()), 8)
        {
            return fail(429, "Too many sign-in attempts");
        }
        let accounts = shared.accounts.clone();
        let redeem=path=="/api/invite/redeem";let invite=value["key"].as_str().unwrap_or("").to_string();
        let result = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if redeem{accounts.signup_attempt("invite",&ip)?;accounts.redeem_invite(&invite,&name,&password).map(Some)}else{accounts.login(&name, &password)}
        })
        .await;
        return match result {
            Ok(Ok(Some(token))) => {
                if shared.sessions.add(&token).is_err() {
                    let accounts = shared.accounts.clone();
                    let _ = tokio::task::spawn_blocking(move || accounts.logout(&token)).await;
                    return fail(503, "Sign-in is busy; try again shortly");
                }
                if let Some(previous) = cookie(&headers).filter(|v| shared.sessions.accepts(v)) {
                    shared.sessions.remove(&previous);
                    let accounts = shared.accounts.clone();
                    let _ = tokio::task::spawn_blocking(move || accounts.logout(&previous)).await;
                }
                let state=shared.accounts.session(&token).ok().flatten();
                let stage=state.as_ref().map(|s|s.stage.as_str()).unwrap_or("authenticated");
                let mut response = json_response(json!({"ok":true,"stage":stage}));
                response.headers_mut().insert(
                    "set-cookie",
                    cookie_header(&token, if stage=="entry"{600}else{12*3600}).parse().unwrap(),
                );
                response
            }
            Ok(Err(e)) if redeem => fail(400,&e),
            Ok(Ok(None)) => fail(401, "Incorrect username or password"),
            _ => fail(503, "Sign-in is temporarily unavailable"),
        };
    }
    if ["/users","/api/users","/api/users/remove"].contains(&path.as_str()){return fail(403,"Manage accounts in the Server tab on the hosting Desktop");}
    if ["/api/member/login","/api/member/register"].contains(&path.as_str()){return fail(410,"Use your personal account or an invite key");}
    let token = cookie(&headers).unwrap_or_default();
    if !shared.sessions.accepts(&token) {
        return sign_in_required(&method, &path);
    }
    let accounts = shared.accounts.clone();
    let session_token = token.clone();
    let session = tokio::task::spawn_blocking(move || accounts.session(&session_token)).await;
    let session = match session {
        Ok(Ok(Some(s))) => s,
        _ => {
            shared.sessions.remove(&token);
            return sign_in_required(&method, &path);
        }
    };
    if method == "POST"
        && path != "/refseek/v1/session"
        && !header(&headers, "x-refseek-csrf")
            .is_some_and(|v| bool::from(v.as_bytes().ct_eq(session.csrf.as_bytes())))
    {
        return fail(403, "Refresh the page and try again");
    }
    if method=="GET" && path=="/api/auth/state" {
        return json_response(json!({"stage":session.stage,"username":session.user.username,"csrf":session.csrf,"registration_open":session.user.access.registration_open}));
    }
    if method=="GET" && path=="/account" && session.stage!="entry" {let mut r=response(303,"","text/plain");r.headers_mut().insert("location","/".parse().unwrap());return r;}
    if session.stage=="entry" {
        if method=="GET" && ["/","/index.html","/account"].contains(&path.as_str()) {
            if path=="/account" {return login_page();}
            let mut response=json_response(json!({"stage":"entry"}));*response.status_mut()=axum::http::StatusCode::SEE_OTHER;response.headers_mut().insert("location","/account".parse().unwrap());return response;
        }
        if method=="POST" && ["/api/member/login","/api/member/register"].contains(&path.as_str()) {
            let ip=if shared.lan{peer.ip().to_string()}else{header(&headers,"cf-connecting-ip").unwrap_or("").to_string()};
            if limited(&shared,format!("member-ip:{ip}"),8){return fail(429,"Too many sign-in attempts. Try again shortly");}
            let Ok(permit)=shared.logins.clone().try_acquire_owned() else{return fail(429,"Sign-in is busy; try again shortly")};
            let value=match body(request,65536).await {Ok(v)=>v,Err(_)=>return fail(400,"Invalid account request")};
            let name=value["username"].as_str().unwrap_or("").to_string();let password=value["password"].as_str().unwrap_or("").to_string();
            if name.len()>64 || password.len()>512 || limited(&shared,format!("member-user:{}",name.to_ascii_lowercase()),8){return fail(429,"Too many sign-in attempts");}
            let register=path.ends_with("register");let accounts=shared.accounts.clone();let previous=token.clone();let entry=session.user.username.clone();
            let result=tokio::task::spawn_blocking(move||{let _permit=permit;if register{accounts.signup_attempt(&entry,&ip)?;accounts.register(&previous,&name,&password).map(Some)}else{accounts.member_login(&previous,&name,&password)}}).await;
            return match result {
                Ok(Ok(Some(next)))=>{if shared.sessions.add(&next).is_err(){let _=shared.accounts.logout(&next);return fail(503,"Sign-in is busy; try again shortly");}shared.sessions.remove(&token);let mut response=json_response(json!({"ok":true,"stage":"authenticated"}));response.headers_mut().insert("set-cookie",cookie_header(&next,43200).parse().unwrap());response},
                Ok(Ok(None))=>fail(401,"Incorrect personal username or password. Use the account you created through this entry."),
                Ok(Err(e)) if register=>fail(400,&e),
                _=>fail(503,"Sign-in is temporarily unavailable"),
            };
        }
        if path!="/api/logout" {return fail(403,"Finish signing in to your personal account first");}
    }
    if method == "GET" && (path == "/" || path == "/index.html") {
        return index_page(&session, shared.tutorials.is_some() && !session.user.folders.is_empty());
    }
    if method == "POST" && path == "/api/logout" {
        shared.chat.stop_owner(Some(&hash(token.as_bytes())));
        shared.sessions.remove(&token);
        let accounts = shared.accounts.clone();
        if !matches!(
            tokio::task::spawn_blocking(move || accounts.logout(&token)).await,
            Ok(Ok(()))
        ) {
            return fail(
                503,
                "Log out could not be completed. Close this page and try again.",
            );
        }
        let mut r = json_response(json!({"ok":true}));
        r.headers_mut()
            .insert("set-cookie", cookie_header("", 0).parse().unwrap());
        return r;
    }
    if method == "POST" && path == "/refseek/v1/session" {
        return json_response(
            json!({"protocol":1,"owner":false,"csrf":session.csrf,"username":session.user.username,"account_owner":session.user.owner}),
        );
    }
    let scoped_host=shared.clone();
    let user=session.user.clone();
    let scope=tokio::task::spawn_blocking(move||crate::server_config::effective(&scoped_host.published,&user));
    let roots = match tokio::time::timeout(Duration::from_secs(8),scope).await {
        Ok(Ok(Ok(roots))) => roots,
        Ok(Ok(Err(_))) => {
            return access_failure(
                "Shared folder access changed. Check the published folders and account grants in Desktop's Server tab.",
            );
        }
        _ => return fail(503,"Shared folders are temporarily unavailable. Try again shortly."),
    };
    // Recordings show the real DEV library. Keep the player and the videos
    // behind the same session and effective folder checks as the signed-in UI.
    if let Some(name) = path.strip_prefix("/dev-tutorials/") {
        let Some(guides) = &shared.tutorials else { return fail(404, "Tutorials unavailable") };
        if method != "GET" && method != "HEAD" { return fail(405, "Method not allowed"); }
        if roots.is_empty() { return fail(403, "Shared folder access required"); }
        let host = shared.clone();
        return guides.serve(name, &headers, method == "HEAD", shared.stop.clone(), move || {
            if !host.sessions.accepts(&token) {
                return Err("Session expired".into());
            }
            let user = host.accounts.session(&token)?
                .filter(|s| s.stage == "authenticated")
                .ok_or("Account access changed")?.user;
            if crate::server_config::effective(&host.published, &user)?.is_empty() {
                return Err("Shared folder access changed".into());
            }
            Ok(())
        }).await;
    }
    if method == "POST" && ["/api/useless_pages", "/refseek/v1/useless_pages"].contains(&path.as_str()) {
        if !session.user.owner { return fail(403, "Administrator access is required"); }
        let value = match body(request, 65536).await {
            Ok(v) => v,
            Err(_) => return fail(400, "Invalid useless-page report"),
        };
        let report = match serde_json::from_value::<crate::useless_pages::Report>(value) {
            Ok(report) => report,
            Err(_) => return fail(400, "Choose an indexed image or a numbered PDF page"),
        };
        let service = shared.service.clone();
        let accounts = shared.accounts.clone();
        return match tokio::task::spawn_blocking(move || {
            if !accounts.session(&token)?.is_some_and(|session| session.user.owner && session.stage == "authenticated") {
                return Err("Administrator access changed".into());
            }
            service.report_useless_page(report, &roots, level)
        }).await {
            Ok(Ok(())) => json_response(json!({"marked":true})),
            Ok(Err(_)) => fail(400, "The indexed image or PDF page is unavailable for reporting"),
            Err(_) => fail(503, "Could not save the useless-page report"),
        };
    }
    if path.starts_with("/api/chat") {
        let owner=hash(token.as_bytes());let scope=hash(serde_json::to_string(&(&roots,level as u8)).unwrap_or_default().as_bytes());
        if method=="GET"&&path=="/api/chat/status" {
            if limited(&shared,format!("chat-status:{}",session.user.username),120){return fail(429,"Chat status rate limit reached");}
            let configured=crate::chat_config::Configuration::load(&shared.service.home).is_ok_and(|c|c.web_enabled&&c.controls["server"].as_str().is_some_and(|s|!s.trim().is_empty()));
            return json_response(json!({"configured":configured,"configuration_owner":"desktop","history_key":owner}));
        }
        if method=="GET"&&path=="/api/chat/job" {
            if limited(&shared,format!("chat-poll:{}",session.user.username),900){return fail(429,"Chat polling rate limit reached");}
            let values=query_values(request.uri().query().unwrap_or(""));let id=values["id"].as_str().unwrap_or("");
            return match shared.chat.get(id,&owner,&scope).and_then(|j|j.snapshot().ok()){Some(v)=>json_response(v),None=>fail(404,"Chat request not found")};
        }
        if method=="POST"&&path=="/api/chat/stop" {
            let value=match body(request,4096).await{Ok(v)=>v,Err(_)=>return fail(400,"Invalid chat stop request")};
            if value.as_object().is_none_or(|v|v.len()!=1)||!value["id"].is_string(){return fail(400,"Only a chat request id is accepted");}
            return match shared.chat.get(value["id"].as_str().unwrap(),&owner,&scope){Some(job)=>{job.stop();json_response(json!({"ok":true}))},None=>fail(404,"Chat request not found")};
        }
        if method=="POST"&&path=="/api/chat/send" {
            if limited(&shared,format!("chat-send:{}",session.user.username),30){return fail(429,"Chat request rate limit reached; try again shortly");}
            let global=match shared.expensive.clone().try_acquire_owned(){Ok(p)=>p,Err(_)=>return fail(503,"Chat or search is busy; try again shortly")};
            let account=match account_slots(&shared,&session.user.username).and_then(|s|s.try_acquire_owned().map_err(err)){Ok(p)=>p,Err(_)=>return fail(429,"This account already has a request running")};
            let value=match body(request,72*1024*1024).await{Ok(v)=>v,Err(_)=>return fail(400,"Invalid or oversized chat request")};
            let input=match crate::server_chat::Input::parse(value){Ok(v)=>v,Err(e)=>return fail(400,&e)};
            let config=match crate::chat_config::Configuration::load(&shared.service.home){Ok(c) if c.web_enabled&&c.controls["server"].as_str().is_some_and(|s|!s.trim().is_empty())=>c,_=>return fail(503,"The host must enable and configure AI chat in Desktop's Server tab")};
            let(id,job)=match shared.chat.create(owner,session.user.username.clone(),scope){Ok(v)=>v,Err(_)=>return fail(503,"Chat reply cache is full; try again later")};
            let control=job.control.clone();let cancel=job.cancel.clone();let(done,finished)=tokio::sync::oneshot::channel();
            let watch_accounts=shared.accounts.clone();let watch_token=token.clone();tokio::spawn(async move {tokio::select!{_=async{tokio::select!{_=tokio::time::sleep(Duration::from_secs(300))=>{},_=revoked(watch_accounts,watch_token)=>{}}}=>{cancel.store(true,Ordering::Relaxed);let _=tokio::task::spawn_blocking(move||control.stop()).await;},_=finished=>{}}});
            let service=shared.service.clone();tokio::task::spawn_blocking(move||{let(_global,_account)=(global,account);let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||crate::server_chat::run(&job,input,&service,&roots,level,&config))).unwrap_or_else(|_|Err("Chat worker failed".into()));job.finish(result);let _=done.send(());});
            return json_response(json!({"id":id}));
        }
        return fail(403,"AI configuration is available only in Desktop's Server tab");
    }
    if method == "GET" && path == "/api/style_models" {
        return json_response(
            json!({"available":true,"default_method":"style_contrastive","native_shared":true}),
        );
    }
    if method == "GET" && path == "/api/job" {
        return json_response(json!({"running":false}));
    }
    if method=="GET"&&path=="/api/visibility"{return match core(shared.clone(),"/v1/visibility",json!({"allowed_roots":roots,"content_level":level as u8})).await{Ok((b,_))=>response(200,b,"application/json"),Err(_)=>fail(503,"Visibility metadata unavailable")};}
    if ["GET","HEAD"].contains(&method.as_str())&&path.starts_with("/media/"){
        let download=query_values(request.uri().query().unwrap_or(""))["download"]=="1";
        return media_http::serve(shared.clone(),&session,token,roots.clone(),&headers,path.trim_start_matches("/media/"),method=="HEAD",download,level).await;
    }
    if method=="GET"&&path=="/api/media"||method=="POST"&&path=="/refseek/v1/media"{
        let mut value=if method=="GET"{query_values(request.uri().query().unwrap_or(""))}else{match body(request,65536).await{Ok(v)=>v,Err(_)=>return fail(400,"Invalid media request")}};
        for k in ["offset","limit"]{if let Some(n)=value[k].as_str().and_then(|v|v.parse::<u64>().ok()){value[k]=json!(n);}}
        value["allowed_roots"]=json!(roots);value["content_level"]=json!(level as u8);
        return match core(shared.clone(),"/v1/media",value).await{Ok((b,_))=>response(200,b,"application/json"),Err(_)=>fail(404,"Media collection is unavailable")};
    }
    if method=="POST"&&path=="/refseek/v1/media_chunk"{
        if limited(&shared,format!("media:{}",session.user.username),1000){return fail(429,"Playback request limit reached");}
        let _lease=match preview_lease(&shared,&session.user.username,false,true).await{Ok(v)=>v,Err(_)=>return fail(503,"Playback is busy; try again shortly")};
        let mut value=match body(request,4096).await{Ok(v)=>v,Err(_)=>return fail(400,"Invalid media request")};value["allowed_roots"]=json!(roots);value["content_level"]=json!(level as u8);
        return match core(shared.clone(),"/v1/media_chunk",value).await{Ok((b,t))=>response(200,b,&t),Err(_)=>fail(404,"Media is unavailable")};
    }
    let status = (method == "GET" && ["/api/status", "/api/roots"].contains(&path.as_str()))
        || (method == "POST" && path == "/refseek/v1/state");
    if status {
        match library_status(shared.clone(), json!({"allowed_roots":roots,"content_level":level as u8}), Duration::from_secs(25)).await {
            Ok(Some((bytes, _))) => {
                let mut state: Value = match serde_json::from_slice(&bytes) {
                    Ok(s) => s,
                    Err(_) => return fail(503, "Library unavailable"),
                };
                state["host"] = json!("");
                state["library"] = Value::Null;
                state["folder_analysis"] = json!(0);
                state["chat"] = json!(1);
                state["chat_configuration_owner"] = json!("desktop");
                state["can_mark_useless_pages"] = json!(session.user.owner);
                state["browser_session"] = json!(hash(session.csrf.as_bytes()));
                if path == "/refseek/v1/state" {
                    state["owner"] = json!(false);
                    return json_response(state);
                }
                return json_response(browser_status(&state, path == "/api/roots"));
            }
            Ok(None) => {
                crate::debug_event!("browser_status_failed",json!({"timed_out":true}));
                let mut pending = fail(503, "The shared library is still loading.");
                pending.headers_mut().insert("retry-after", "1".parse().unwrap());
                return pending;
            }
            Err(_) => {
                crate::debug_event!("browser_status_failed",json!({"timed_out":false}));
                return fail(503, "Shared library is temporarily unavailable");
            }
        }
    }
    let file_read = matches!(method.as_str(), "GET" | "HEAD");
    if file_read && path == "/pdf-download" {
        let query = query_values(request.uri().query().unwrap_or(""));
        let Some(book) = query["path"].as_str().map(PathBuf::from) else { return fail(400, "Choose a PDF"); };
        let lease = match preview_lease(&shared, &session.user.username, false, true).await {
            Ok(lease) => lease,
            Err(_) => return fail(503, "Downloads are busy; try again shortly"),
        };
        let service = shared.service.clone();
        let stop = shared.stop.clone();
        return media_http::pdf_download(method == "HEAD", stop, lease,
            move |cancel| service.pdf_download(&book, level, &roots, cancel),
            move |path| {
                let session = shared.accounts.session(&token)?.filter(|session| session.stage == "authenticated").ok_or("Account access changed")?;
                let roots = crate::server_config::effective(&shared.published, &session.user)?;
                shared.service.check_pdf_download(path, level, &roots)
            },
        ).await;
    }
    if file_read && ["/thumb", "/file"].contains(&path.as_str())
        || method == "POST" && ["/refseek/v1/image", "/refseek/v1/file"].contains(&path.as_str())
    {
        let mut value = if file_read {
            query_values(request.uri().query().unwrap_or(""))
        } else {
            match body(request, 65536).await {
                Ok(v) => v,
                Err(_) => return fail(400, "Invalid file request"),
            }
        };
        value["allowed_roots"] = json!(roots);value["content_level"]=json!(level as u8);
        if file_read {
            value["large"] = json!(value["large"].as_str() == Some("1"));
            value["strip"] = json!(value["strip"].as_str() == Some("1"));
            value["lossless"] = json!(value["lossless"].as_str() == Some("1"));
            if let Some(page) = value["page"].as_str().and_then(|s| s.parse::<u32>().ok()) {
                value["page"] = json!(page);
            }
            value["photo_view"] = json!(value["view"].as_str() == Some("1"));
        }
        let original = path == "/file" || path.ends_with("/file");
        let lease=match preview_lease(&shared,&session.user.username,value["large"]==true,original).await{Ok(v)=>v,Err(_)=>return fail(503,"Previews are busy; try again shortly")};
        let route = if original { "/v1/file" } else { "/v1/image" };
        let result = core_guarded(shared.clone(), route, value, Some(lease.clone())).await;
        if shared.accounts.session(&token).ok().flatten().is_none(){return fail(401,"Account access changed. Sign in again");}
        return match result {
            Ok((bytes, ctype)) => {
                let length = bytes.len();
                let body = if method == "HEAD" {
                    Body::empty()
                } else {
                    Body::new(GuardedBody {
                        bytes,
                        at: 0,
                        _lease: lease,
                    })
                };
                let mut r = response(
                    200,
                    body,
                    &ctype,
                );
                r.headers_mut().insert("content-length", length.into());
                if original {
                    let disposition=if ctype.starts_with("image/"){"inline"}else{"attachment"};
                    r.headers_mut().insert("content-disposition",disposition.parse().unwrap());
                    r.headers_mut().insert("content-security-policy","sandbox; default-src 'none'".parse().unwrap());
                }
                r
            }
            Err(_) => fail(404, "File or preview is unavailable"),
        };
    }
    if path.starts_with("/api/search_page/") && (method == "POST" || method == "GET") {
        let scope = match crate::search_pages::scope(&shared.service.library_dir, &shared.service.home, &roots, level as u8) {
            Ok(scope) => scope, Err(_) => return fail(503, "Library visibility is unavailable"),
        };
        let user = session.user.username;
        if limited(&shared, format!("page:{}:{user}", method), if method == "GET" {600} else {120}) { return fail(429, "Page request limit reached"); }
        let worker = shared.clone();
        return shared.pages.handle(request, user.clone(), hash(token.as_bytes()), scope, move |value| async move {
            let Ok(account_slots) = account_slots(&worker, &user) else { return fail(503, "Account unavailable"); };
            let Ok(account) = account_slots.acquire_owned().await else { return fail(503, "Account unavailable"); };
            let Ok(permit) = worker.expensive.clone().acquire_owned().await else { return fail(503, "Search unavailable"); };
            if worker.stop.load(Ordering::Relaxed) || !worker.sessions.accepts(&token) { return fail(401, "Session ended"); }
            execute_search(worker, token, roots, level, value, false, permit, account, true).await
        }).await;
    }
    if method == "POST" && ["/api/search_image", "/refseek/v1/search"].contains(&path.as_str()) {
        if limited(&shared, format!("search:{}", session.user.username), 30) {
            return fail(429, "Search rate limit reached; try again shortly");
        }
        let Ok(permit) = shared.expensive.clone().try_acquire_owned() else {
            return fail(503, "Search is busy; try again shortly");
        };
        let account = match account_slots(&shared, &session.user.username)
            .and_then(|s| s.try_acquire_owned().map_err(err))
        {
            Ok(v) => v,
            Err(_) => return fail(429, "This account already has a request running"),
        };
        let value = match body(request, 72 * 1024 * 1024).await {
            Ok(v) => v,
            Err(e) => {
                return fail(
                    if e.contains("limit") { 413 } else { 400 },
                    "Invalid or oversized search request",
                );
            }
        };
        return execute_search(shared, token, roots, level, value, path.starts_with("/refseek/"), permit, account, false).await;
    }
    fail(403, "This operation is not available on the public server")
}
async fn execute_search(shared: Arc<Shared>, token: String, roots: Vec<PathBuf>, level: crate::folder_labels::ContentLevel,
    mut value: Value, native: bool, permit: tokio::sync::OwnedSemaphorePermit, account: tokio::sync::OwnedSemaphorePermit, queued: bool) -> Response<Body> {
        value["content_level"]=json!(level as u8);

        let names = if native {
            value["query"]["name_query"].is_string()
        } else {
            matches!(value["mode"].as_str(), Some("names" | "pdfs"))
        };
        if roots.is_empty() && !names {
            return access_failure(
                "Your account has no folder access. In Desktop: Server > Shared folders > Allow all folders, then Accounts > Edit this account > Folder grants > Allow all folders > Save changes. Owners also need folder grants.",
            );
        }
        let service = shared.service.clone();
        let upload_roots = roots.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let _cancel_on_drop = Cancel(cancel.clone());
        if let Ok(mut jobs) = shared.jobs.lock() {
            jobs.retain(|w| w.strong_count() > 0);
            jobs.push(Arc::downgrade(&cancel));
        }
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let _account = account;
            let request =
                crate::server_requests::search(value, native, &upload_roots, &service, &cancel)
                    .map_err(|e| (true, e))?;
            service
                .call("/v1/search", &request, &cancel)
                .map_err(|e| (false, e))
        });
        return match tokio::select!{result=async {if queued {Ok(task.await)} else {tokio::time::timeout(Duration::from_secs(120),task).await}}=>result,_=revoked(shared.accounts.clone(),token.clone())=>{return fail(401,"Account access changed. Sign in again");}} {
            Ok(Ok(Ok((bytes, _)))) => {
                let result: Value = match serde_json::from_slice(&bytes) {
                    Ok(v) => v,
                    Err(_) => return fail(503, "Search unavailable"),
                };
                json_response(if native {
                    result
                } else {
                    browser_results(result)
                })
            }
            Ok(Ok(Err((true, error)))) => {
                let picture = ["picture", "image", "base64", "validator", "upload"]
                    .iter()
                    .any(|word| error.to_ascii_lowercase().contains(word));
                fail(
                    400,
                    if picture {
                        "The picture could not be validated. Use a still JPEG, PNG or WebP up to 25 MiB and 50 megapixels."
                    } else {
                        "Invalid search controls. Check the reference, tag and folder choices."
                    },
                )
            }
            Ok(Ok(Err((false, error)))) if error.contains("native library is empty") => {
                access_failure(
                    "No indexed files are accessible to this account. Check Shared folders and this account's Folder grants in Desktop's Server tab. Owners also need grants.",
                )
            }
            Ok(Ok(Err((false, error))))
                if error.contains("Invalid search controls")
                    || error.contains("Invalid weighted") =>
            {
                fail(
                    400,
                    "Invalid search controls. Check the reference, tag and folder choices.",
                )
            }
            Err(_) => fail(
                504,
                "Search timed out. Try again after Desktop finishes its current work.",
            ),
            _ => fail(
                503,
                "The search engine could not complete the request. Check that Desktop's model is ready, then try again.",
            ),
        };
}
fn query_values(query: &str) -> Value {
    let mut map = serde_json::Map::new();
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        map.insert(k.into_owned(), json!(v));
    }
    Value::Object(map)
}
fn display(path: &str) -> String {
    crate::util::display_path(&PathBuf::from(path))
}
pub(crate) fn browser_status(state: &Value, roots_only: bool) -> Value {
    let roots = state["roots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["path"].as_str())
        .map(display)
        .collect::<Vec<_>>();
    if roots_only {
        return json!({"roots":roots});
    }
    let folders = state["folders"].as_array().cloned().unwrap_or_default();
    let known = folders
        .iter()
        .filter_map(|r| r["path"].as_str())
        .map(display)
        .collect::<std::collections::HashSet<_>>();
    let folders=folders.iter().filter_map(|r|{let path=display(r["path"].as_str()?);let p=PathBuf::from(&path);let parent=p.parent().map(display_path).filter(|s|known.contains(s));Some(json!({"path":path,"parent":parent,"label":p.file_name().unwrap_or_default().to_string_lossy(),"files":r["files"],"direct_pdfs":r["direct_pdfs"],"file_types":r["file_types"]}))}).collect::<Vec<_>>();
    json!({"spicy_warning":state["spicy_warning"],"library_id":state["library_id"],"folder_labels":state["folder_labels"],"label_revision":state["label_revision"],"files":state["files"],"vectors":state["vectors"],"dim":state["dimension"],"kinds":state["kinds"],"roots":roots,"folder_tree":folders,"catalog_sha256":state["catalog_sha256"],"generation":state["generation_key"],"folder_analysis":0,"general_negative":true,"name_lookup":true,"shared_native":true,"result_batches":true,"permission_stamp":state["permission_stamp"],"browser_session":state["browser_session"],"queued_pages":true,"server_public":true,"can_mark_useless_pages":state["can_mark_useless_pages"]==true,"chat":1,"chat_configuration_owner":"desktop","app_version":env!("CARGO_PKG_VERSION")})
}
pub(crate) fn browser_results(mut value: Value) -> Value {
    let mut results = value["hits"].take();
    if let Some(rows) = results.as_array_mut() {
        for row in rows {
            let path = row["path"].as_str().unwrap_or("").to_string();
            let p = PathBuf::from(&path);
            let uri = url::form_urlencoded::byte_serialize(path.as_bytes()).collect::<String>();
            let page = row["pdf"]["page"]
                .as_u64()
                .map(|p| format!("&page={p}"))
                .unwrap_or_default();
            let scene = row["video"]["start_ms"].as_u64().map(|ms| format!("&video_ms={ms}")).unwrap_or_default();
            row["rel"] = json!(p.file_name().unwrap_or_default().to_string_lossy());
            row["folder"] = json!(p.parent().map(display_path));
            row["thumb"] = json!(format!("/thumb?path={uri}{page}{scene}"));
            row["preview"] = json!(format!("/thumb?path={uri}{page}{scene}&large=1"));
            let view=if row["kind"]=="image"{"&view=1"}else{""};
            row["open"] = json!(format!("/file?path={uri}{view}"));
            row["pos"] = row["positive"].clone();
        }
    }
    value["results"] = results;
    value
}
fn html(page: String, nonce: &str) -> Response<Body> {
    let mut r = response(200, page, "text/html; charset=utf-8");
    let policy = format!(
        "default-src 'none'; script-src 'self' 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; media-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"
    );
    r.headers_mut()
        .insert("content-security-policy", policy.parse().unwrap());
    r.headers_mut().insert(
        "strict-transport-security",
        "max-age=31536000".parse().unwrap(),
    );
    r
}
fn sign_in_required(method: &str, path: &str) -> Response<Body> {
    let mut r = if method == "GET" && ["/", "/index.html", "/account"].contains(&path) {
        let mut response = response(303, "", "text/plain");
        response
            .headers_mut()
            .insert("location", "/login".parse().unwrap());
        response
    } else {
        let mut response=json_response(json!({"error":"Sign in first. The previous session may have ended when the server restarted.","code":"sign_in_required"}));
        *response.status_mut()=axum::http::StatusCode::UNAUTHORIZED;response
    };
    r.headers_mut()
        .insert("set-cookie", cookie_header("", 0).parse().unwrap());
    r
}
fn access_failure(message: &str) -> Response<Body> {
    let mut r = json_response(json!({"error":message,"code":"folder_access"}));
    *r.status_mut() = axum::http::StatusCode::FORBIDDEN;
    r
}
fn login_page() -> Response<Body> {
    let nonce = match crate::server_accounts::token() {
        Ok(n) => n,
        Err(_) => return fail(503, "Secure random generation unavailable"),
    };
    html(
        include_str!("../resources/server/web/login.html")
            .replace("__REFSEEK_NONCE__", &nonce)
            .replace(
                "<html lang=\"en\"",
                "<html lang=\"en\" data-server=\"public\"",
            ),
        &nonce,
    )
}
fn index_page(session: &Session, tutorials: bool) -> Response<Body> {
    let nonce = match crate::server_accounts::token() {
        Ok(n) => n,
        Err(_) => return fail(503, "Secure random generation unavailable"),
    };
    let page = include_str!("../resources/server/web/index.html")
        .replace(
            "<html lang=\"en\">",
            "<html lang=\"en\" data-account=\"guest\" data-server=\"public\">",
        )
        .replace("<script>", &format!("<script nonce=\"{nonce}\">"));
    let page = if tutorials { crate::tutorials::Guides::add_player(page) } else { page };
    let setup = format!(
        r#"<meta name="refseek-csrf" content="{}"><script nonce="{nonce}">{{const original=window.fetch.bind(window);window.fetch=(url,options)=>{{const target=new URL(typeof url==='string'?url:url.url,location.href);if(target.origin===location.origin&&options?.method?.toUpperCase()==='POST'){{const headers=new Headers(options.headers);headers.set('X-Refseek-CSRF',document.querySelector('meta[name=refseek-csrf]').content);options={{...options,headers}};}}return original(url,options).then(r=>{{if(r.status===401&&target.origin===location.origin)location.replace('/login');if(r.status===403&&target.origin===location.origin)r.clone().json().then(d=>{{if(d.code==='folder_access'){{window.RefseekAccessIssue=true;document.dispatchEvent(new Event('refseek-access-issue'));}}}}).catch(()=>{{}});return r;}});}};}}</script>"#,
        session.csrf
    );
    let username = session
        .user
        .username
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\"', "&quot;")
        .replace('\'', "&#39;");
    let role = if session.user.owner {
        "Owner"
    } else {
        "Viewer"
    };
    let empty = session.user.folders.is_empty();
    let account = format!(
        "<meta name=\"refseek-username\" content=\"{username}\"><meta name=\"refseek-account-role\" content=\"{role}\"><meta name=\"refseek-needs-folders\" content=\"{empty}\">"
    );
    html(
        page.replace("</head>", &format!("{account}{setup}</head>")),
        &nonce,
    )
}
pub(crate) fn asset(path: &str) -> Option<Response<Body>> {
    if let Some(name) = path.strip_prefix("/ui-assets/pdfjs/") {
        const PDFJS: &[(&str, &str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/pdfjs_assets.rs"));
        let &(_, mime, bytes) = PDFJS.iter().find(|(file, _, _)| *file == name)?;
        let mut asset = response(200, bytes, mime);
        if name == "pdf.worker.min.mjs" {
            asset.headers_mut().insert(
                "content-security-policy",
                "default-src 'none'; script-src 'self'; connect-src 'self'".parse().unwrap(),
            );
        }
        return Some(asset);
    }
    let (name, ctype) = match path.strip_prefix("/ui-assets/")? {
        "cobalt.css" => ("cobalt.css", "text/css"),
        "folder-map.css" => ("folder-map.css", "text/css"),
        "pdf-book.svg" => ("pdf-book.svg", "image/svg+xml"),
        "media.js" => ("media.js","text/javascript"),
        "navigation.js" => ("navigation.js","text/javascript"),
        "folder-labels.js" => ("folder-labels.js", "text/javascript"),
        "cobalt.js" => ("cobalt.js", "text/javascript"),
        "chat-format.js" => ("chat-format.js", "text/javascript"),
        "folder-map.js" => ("folder-map.js", "text/javascript"),
        "pdf-reader.css" => ("pdf-reader.css", "text/css"),
        "pdf-reader.js" => ("pdf-reader.js", "text/javascript"),
        "refseek-pixel.ttf" => ("refseek-pixel.ttf", "font/ttf"),
        "refseek-pixel-input.ttf" => ("refseek-pixel-input.ttf", "font/ttf"),
        "refseek-pixel-mixed.ttf" => ("refseek-pixel-mixed.ttf", "font/ttf"),
        "mascot.png" => ("mascot.png", "image/png"),
        "wordmark.svg" => ("wordmark.svg", "image/svg+xml"),
        "chat-invitation.svg" => ("chat-invitation.svg", "image/svg+xml"),
        _ => return None,
    };
    let bytes: &'static [u8] = match name {
        "cobalt.css" => include_bytes!("../resources/server/web/cobalt.css"),
        "folder-map.css" => include_bytes!("../resources/server/web/folder-map.css"),
        "pdf-book.svg" => include_bytes!("../resources/server/web/pdf-book.svg"),
        "media.js" => include_bytes!("../resources/server/web/media.js"),
        "navigation.js" => include_bytes!("../resources/server/web/navigation.js"),
        "folder-labels.js" => include_bytes!("../resources/server/web/folder-labels.js"),
        "cobalt.js" => include_bytes!("../resources/server/web/cobalt.js"),
        "chat-format.js" => include_bytes!("../resources/server/web/chat-format.js"),
        "folder-map.js" => include_bytes!("../resources/server/web/folder-map.js"),
        "pdf-reader.css" => include_bytes!("../resources/server/web/pdf-reader.css"),
        "pdf-reader.js" => include_bytes!("../resources/server/web/pdf-reader.js"),
        "refseek-pixel.ttf" => include_bytes!("../resources/server/web/refseek-pixel.ttf"),
        "refseek-pixel-input.ttf" => {
            include_bytes!("../resources/server/web/refseek-pixel-input.ttf")
        }
        "refseek-pixel-mixed.ttf" => include_bytes!("../resources/server/web/refseek-pixel-mixed.ttf"),
        "mascot.png" => include_bytes!("../resources/server/web/mascot.png"),
        "wordmark.svg" => include_bytes!("../resources/server/web/wordmark.svg"),
        _ => include_bytes!("../resources/server/web/chat-invitation.svg"),
    };
    Some(response(200, bytes, ctype))
}
