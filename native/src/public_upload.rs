//! Public uploads are decoded in a bounded child. Raw bytes never enter storage or inference.
use crate::util::*;
use base64::Engine as _;
use image::{DynamicImage, ImageDecoder, ImageFormat};
use serde::{Deserialize, Serialize};
use std::{
    io::{Cursor, Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
pub const MAX_BYTES: usize = 25 * 1024 * 1024;
const OUTPUT_LIMIT: u64 = 8 * 1024 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Validated {
    pub base64: String,
    pub original_sha256: String,
    pub width: u32,
    pub height: u32,
    pub format: String,
}
fn structure(bytes: &[u8], format: ImageFormat) -> Res<()> {
    let invalid = || "Malformed picture structure".to_string();
    match format {
        ImageFormat::Png => {
            let mut at = 8;
            let mut chunks = 0;
            loop {
                if at + 12 > bytes.len() {
                    return Err(invalid());
                }
                let n = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
                let end = at
                    .checked_add(12 + n)
                    .filter(|e| *e <= bytes.len())
                    .ok_or_else(invalid)?;
                let kind = &bytes[at + 4..at + 8];
                if chunks == 0 && (kind != b"IHDR" || n != 13) {
                    return Err(invalid());
                }
                if kind == b"acTL" || kind == b"fcTL" || kind == b"fdAT" {
                    return Err("Animated pictures are not supported".into());
                }
                if crc32fast::hash(&bytes[at + 4..end - 4])
                    != u32::from_be_bytes(bytes[end - 4..end].try_into().unwrap())
                {
                    return Err(invalid());
                }
                if kind == b"IEND" {
                    return if n == 0 { Ok(()) } else { Err(invalid()) };
                }
                chunks += 1;
                if chunks > 100000 {
                    return Err(invalid());
                }
                at = end;
            }
        }
        ImageFormat::Jpeg => {
            let mut at = 2;
            let mut entropy = false;
            let mut scan = false;
            while at < bytes.len() {
                if entropy {
                    while at < bytes.len() && bytes[at] != 255 {
                        at += 1;
                    }
                    if at + 1 >= bytes.len() {
                        return Err(invalid());
                    }
                    if bytes[at + 1] == 0 || (0xd0..=0xd7).contains(&bytes[at + 1]) {
                        at += 2;
                        continue;
                    }
                    entropy = false;
                }
                if bytes.get(at) != Some(&255) {
                    return Err(invalid());
                }
                while bytes.get(at) == Some(&255) {
                    at += 1;
                }
                let marker = *bytes.get(at).ok_or_else(invalid)?;
                at += 1;
                if marker == 0xd9 {
                    return if scan { Ok(()) } else { Err(invalid()) };
                }
                if marker == 0 || marker == 0xd8 || (0xd0..=0xd7).contains(&marker) {
                    return Err(invalid());
                }
                if marker == 1 {
                    continue;
                }
                if at + 2 > bytes.len() {
                    return Err(invalid());
                }
                let n = u16::from_be_bytes(bytes[at..at + 2].try_into().unwrap()) as usize;
                if n < 2 || at + n > bytes.len() {
                    return Err(invalid());
                }
                at += n;
                if marker == 0xda {
                    entropy = true;
                    scan = true;
                }
            }
            Err(invalid())
        }
        ImageFormat::WebP => {
            if bytes.len() < 12 {
                return Err(invalid());
            }
            let end = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize + 8;
            if end < 12 || end > bytes.len() {
                return Err(invalid());
            }
            let mut at = 12;
            let mut chunks = 0;
            while at < end {
                if at + 8 > end {
                    return Err(invalid());
                }
                let kind = &bytes[at..at + 4];
                let n = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
                let next = at
                    .checked_add(8 + n + (n % 2))
                    .filter(|n| *n <= end)
                    .ok_or_else(invalid)?;
                if kind == b"ANIM"
                    || kind == b"ANMF"
                    || kind == b"VP8X" && (n < 10 || bytes[at + 8] & 2 != 0)
                {
                    return Err("Animated or malformed WebP is not supported".into());
                }
                at = next;
                chunks += 1;
                if chunks > 100000 {
                    return Err(invalid());
                }
            }
            Ok(())
        }
        _ => Err("Use a still JPEG, PNG or WebP picture".into()),
    }
}
fn pixels<D: ImageDecoder>(mut decoder: D) -> Res<DynamicImage> {
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > 16384 || h > 16384 || u64::from(w) * u64::from(h) > 50_000_000 {
        return Err("Picture dimensions exceed the public upload limit".into());
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    decoder.set_limits(limits).map_err(err)?;
    let orientation = decoder.orientation().map_err(err)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(err)?;
    image.apply_orientation(orientation);
    Ok(image)
}
fn decode(bytes: &[u8]) -> Res<Validated> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err("Choose a picture between 1 byte and 25 MiB".into());
    }
    let format = image::guess_format(bytes).map_err(|_| "Not a supported picture".to_string())?;
    structure(bytes, format)?;
    let reader = std::io::BufReader::new(Cursor::new(bytes));
    let image = match format {
        ImageFormat::Jpeg => pixels(image::codecs::jpeg::JpegDecoder::new(reader).map_err(err)?)?,
        ImageFormat::Png => {
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(256 * 1024 * 1024);
            let decoder =
                image::codecs::png::PngDecoder::with_limits(reader, limits).map_err(err)?;
            if decoder.is_apng().map_err(err)? {
                return Err("Animated pictures are not supported".into());
            }
            pixels(decoder)?
        }
        ImageFormat::WebP => {
            let decoder = image::codecs::webp::WebPDecoder::new(reader).map_err(err)?;
            if decoder.has_animation() {
                return Err("Animated pictures are not supported".into());
            }
            pixels(decoder)?
        }
        _ => return Err("Use a still JPEG, PNG or WebP picture".into()),
    };
    let (width, height) = (image.width(), image.height());
    let normalized = if width > 1024 || height > 1024 {
        image.resize(1024, 1024, image::imageops::FilterType::Lanczos3)
    } else {
        image
    };
    let mut output = Cursor::new(Vec::new());
    normalized
        .write_to(&mut output, ImageFormat::Png)
        .map_err(err)?;
    if output.get_ref().len() > 6 * 1024 * 1024 {
        return Err("Normalized picture exceeds the limit".into());
    }
    Ok(Validated {
        base64: base64::engine::general_purpose::STANDARD.encode(output.into_inner()),
        original_sha256: hash(bytes),
        width,
        height,
        format: format.to_mime_type().into(),
    })
}
/// Runs before logging, Options parsing, opening indicators, or library/model initialization.
pub fn worker() -> i32 {
    let result = (|| -> Res<Validated> {
        let mut input = std::io::stdin().lock();
        let mut length = [0; 8];
        input.read_exact(&mut length).map_err(err)?;
        let length = u64::from_le_bytes(length);
        if length == 0 || length > MAX_BYTES as u64 {
            return Err("Invalid upload length".into());
        }
        let mut data = vec![0; length as usize];
        input.read_exact(&mut data).map_err(err)?;
        let mut extra = [0];
        if input.read(&mut extra).map_err(err)? != 0 {
            return Err("Unexpected upload data".into());
        }
        decode(&data)
    })();
    let value = match result {
        Ok(v) => serde_json::json!({"ok":v}),
        Err(_) => serde_json::json!({"error":"Invalid, unsupported or oversized picture"}),
    };
    if std::io::stdout()
        .write_all(value.to_string().as_bytes())
        .is_err()
    {
        return 1;
    }
    0
}
pub fn validate(encoded: &str) -> Res<Validated> {
    validate_cancellable(encoded, &std::sync::atomic::AtomicBool::new(false))
}
pub fn validate_cancellable(
    encoded: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Res<Validated> {
    let encoded = if encoded.starts_with("data:") {
        let (prefix, value) = encoded.split_once(',').ok_or("Invalid picture data URL")?;
        if ![
            "data:image/jpeg;base64",
            "data:image/png;base64",
            "data:image/webp;base64",
        ]
        .contains(&prefix)
        {
            return Err("Unsupported picture data URL".into());
        }
        value
    } else {
        encoded
    };
    if encoded.len() > MAX_BYTES.div_ceil(3) * 4 {
        return Err("Picture exceeds 25 MiB".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| "Invalid picture encoding".to_string())?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err("Picture exceeds 25 MiB or is empty".into());
    }
    let output = helper_inner(
        "--validate-public-image",
        &bytes,
        OUTPUT_LIMIT,
        Some(cancel),
    )?;
    let value: serde_json::Value = serde_json::from_slice(&output).map_err(err)?;
    let validated: Validated = serde_json::from_value(
        value
            .get("ok")
            .cloned()
            .ok_or("Invalid, unsupported or oversized picture")?,
    )
    .map_err(err)?;
    if validated.width == 0
        || validated.height == 0
        || validated.width > 16384
        || validated.height > 16384
        || u64::from(validated.width) * u64::from(validated.height) > 50_000_000
        || validated.original_sha256.len() != 64
        || !validated
            .original_sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
        || validated.base64.len() > OUTPUT_LIMIT as usize
    {
        return Err("Invalid validator result".into());
    }
    Ok(validated)
}

pub(super) fn helper(flag: &str, input: &[u8], output_limit: u64) -> Res<Vec<u8>> {
    helper_inner(flag, input, output_limit, None)
}
fn helper_inner(
    flag: &str,
    input: &[u8],
    output_limit: u64,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Res<Vec<u8>> {
    let mut command = Command::new(std::env::current_exe().map_err(err)?);
    command
        .arg(flag)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::platform::hidden(&mut command);
    let mut child = command.spawn().map_err(err)?;
    let job = match crate::platform::OwnedJob::attach_with_memory(&child, Some(768 * 1024 * 1024)) {
        Ok(j) => j,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    let stdout = child.stdout.take().ok_or("Missing validator output")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = vec![];
        let result = stdout
            .take(output_limit + 1)
            .read_to_end(&mut out)
            .map(|_| out);
        let _ = tx.send(result);
    });
    let input_bytes = input.to_vec();
    let input = child.stdin.take().ok_or("Missing validator input")?;
    std::thread::spawn(move || {
        let mut input = input;
        let _ = input
            .write_all(&(input_bytes.len() as u64).to_le_bytes())
            .and_then(|_| input.write_all(&input_bytes));
    });
    let started = Instant::now();
    let result = loop {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            break Err("Picture processing cancelled".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                break if status.success() {
                    Ok(())
                } else {
                    Err("Picture validator rejected the file".to_string())
                };
            }
            Ok(None) => {}
            Err(e) => break Err(err(e)),
        }
        if started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            break Err("Picture validation timed out".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(job);
    result?;
    let output = rx
        .recv_timeout(Duration::from_secs(1))
        .map_err(err)?
        .map_err(err)?;
    if output.len() > output_limit as usize {
        return Err("Invalid validator output".into());
    }
    Ok(output)
}

#[derive(Serialize, Deserialize)]
struct PreviewRequest {
    path: std::path::PathBuf,
    page: Option<u32>,
    #[serde(default)]
    video_ms: Option<u64>,
    side: u32,
    cache: std::path::PathBuf,
}
// One reserved viewer helper plus up to three gallery helpers. Each helper
// retains its own memory limit, crash isolation and owning PDF thread. The
// server's existing global/account preview quotas still bound admitted work.
struct PreviewProcess {
    child: std::process::Child,
    input: std::process::ChildStdin,
    output: std::sync::mpsc::Receiver<Res<crate::previews::EncodedPreview>>,
    _job: crate::platform::OwnedJob,
}
const PREVIEW_READY: u8 = 0;
const PREVIEW_ERROR: u8 = 1;
const PREVIEW_TRANSIENT: u8 = 2;
impl Drop for PreviewProcess { fn drop(&mut self) { let _=self.child.kill(); let _=self.child.wait(); } }
impl PreviewProcess {
    fn start()->Res<Self>{
        let mut command=Command::new(std::env::current_exe().map_err(err)?);
        command.arg("--render-public-preview-stream").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        crate::platform::hidden(&mut command);
        let mut child=command.spawn().map_err(err)?;
        let job=match crate::platform::OwnedJob::attach_with_memory(&child,Some(768*1024*1024)){Ok(j)=>j,Err(e)=>{let _=child.kill();let _=child.wait();return Err(e);}};
        let input=child.stdin.take().ok_or("Missing preview input")?;
        let mut output=child.stdout.take().ok_or("Missing preview output")?;
        let(tx,rx)=std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move||loop{
            let result=(||->Res<crate::previews::EncodedPreview>{
                let mut header=[0u8;9];output.read_exact(&mut header).map_err(err)?;
                let length=u64::from_le_bytes(header[1..].try_into().unwrap());
                if length>32*1024*1024{return Err("Preview output exceeds limit".into());}
                let mut bytes=vec![0;length as usize];output.read_exact(&mut bytes).map_err(err)?;
                let cacheable = match header[0] {
                    PREVIEW_READY => true,
                    PREVIEW_TRANSIENT => false,
                    _ => return Err("Preview could not be rendered".into()),
                };
                Ok(crate::previews::EncodedPreview { bytes, cacheable })
            })();
            let failed=result.is_err();if tx.send(result).is_err()||failed{break;}
        });
        Ok(Self{child,input,output:rx,_job:job})
    }
}
fn preview_output(input:&[u8],large:bool,cancel:&std::sync::atomic::AtomicBool)->Res<crate::previews::EncodedPreview>{
    use std::sync::{Mutex,OnceLock,TryLockError};
    static LANES:OnceLock<[Mutex<Option<PreviewProcess>>;4]>=OnceLock::new();
    let lanes=LANES.get_or_init(||std::array::from_fn(|_|Mutex::new(None)));
    let workers=std::thread::available_parallelism().map_or(1,usize::from).saturating_sub(1).clamp(1,3);
    let eligible=if large{&lanes[..1]}else{&lanes[1..=workers]};
    let mut slot=loop{
        if cancel.load(std::sync::atomic::Ordering::Relaxed){return Err("Preview cancelled".into());}
        let mut available=None;
        for lane in eligible{match lane.try_lock(){Ok(slot)=>{available=Some(slot);break;},Err(TryLockError::WouldBlock)=>{},Err(e)=>return Err(err(e))}}
        if let Some(slot)=available{break slot;}
        std::thread::sleep(Duration::from_millis(10));
    };
    if slot.is_none(){*slot=Some(PreviewProcess::start()?);}
    let process=slot.as_mut().unwrap();
    if process.input.write_all(&(input.len() as u64).to_le_bytes()).and_then(|_|process.input.write_all(input)).and_then(|_|process.input.flush()).is_err(){*slot=None;return Err("Preview worker stopped; retry".into());}
    let start=Instant::now();
    loop{
        if cancel.load(std::sync::atomic::Ordering::Relaxed)||start.elapsed()>Duration::from_secs(60){*slot=None;return Err("Preview cancelled or timed out".into());}
        match slot.as_ref().unwrap().output.recv_timeout(Duration::from_millis(20)){
            Ok(Ok(bytes))=>return Ok(bytes),
            Ok(Err(e))=>{*slot=None;return Err(e);},
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>{},
            Err(e)=>{*slot=None;return Err(err(e));}
        }
    }
}
pub fn preview(
    path: &std::path::Path,
    page: Option<u32>,
    side: u32,
    cache: &std::path::Path,
    large: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Res<Vec<u8>> {
    preview_bytes(PreviewRequest { path: path.into(), page, video_ms: None, side, cache: cache.into() }, large, cancel)
}

pub fn video_preview(path: &std::path::Path, ms: u64, cancel: &std::sync::atomic::AtomicBool) -> Res<Vec<u8>> {
    preview_bytes(PreviewRequest {
        path: path.into(), page: None, video_ms: Some(ms), side: crate::previews::THUMB_SIDE, cache: Default::default(),
    }, false, cancel)
}

fn preview_bytes(request: PreviewRequest, large: bool, cancel: &std::sync::atomic::AtomicBool) -> Res<Vec<u8>> {
    // Only helper-produced bytes enter this bounded cache. The caller has already
    // verified current grants, the opened file's final location and indexed hash.
    type Entries = std::collections::VecDeque<(String, std::sync::Arc<Vec<u8>>)>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Entries>> = std::sync::OnceLock::new();
    let entries = CACHE.get_or_init(|| std::sync::Mutex::new(Entries::new()));
    let meta = std::fs::metadata(&request.path).map_err(err)?;
    let id = format!(
        "{}:{}:{:?}:{:?}:{:?}:{}",
        request.path.display(),
        meta.len(),
        meta.modified().map_err(err)?,
        request.page,
        request.video_ms,
        request.side,
    );
    if let Ok(mut rows) = entries.lock() {
        if let Some(i) = rows.iter().position(|r| r.0 == id) {
            let row = rows.remove(i).unwrap();
            let bytes = row.1.clone();
            rows.push_back(row);
            return Ok((*bytes).clone());
        }
    }
    let input = serde_json::to_vec(&request).map_err(err)?;
    let crate::previews::EncodedPreview { bytes: output, cacheable } = preview_output(&input, large, cancel)?;
    if !output.starts_with(b"\x89PNG\r\n\x1a\n")&&!output.starts_with(&[255,216,255]) {
        return Err("Preview could not be decoded safely".into());
    }
    if cacheable && output.len() <= 16 * 1024 * 1024 {
        if let Ok(mut rows) = entries.lock() {
            let mut size = rows.iter().map(|r| r.1.len()).sum::<usize>();
            while rows.len() >= 16 || size + output.len() > 32 * 1024 * 1024 {
                if let Some(row) = rows.pop_front() {
                    size -= row.1.len();
                } else {
                    break;
                }
            }
            rows.push_back((id, std::sync::Arc::new(output.clone())));
        }
    }
    Ok(output)
}
fn render_preview(request: PreviewRequest, renderer: &mut crate::pdf::PreviewRenderer) -> Res<crate::previews::EncodedPreview> {
    use crate::previews::{EncodedPreview, PDF_LOSSLESS_SIDE, PDF_READING_SIDE, STRIP_SIDE, THUMB_SIDE};
    match (request.page, request.side) {
        (_, THUMB_SIDE | STRIP_SIDE) | (Some(_), PDF_READING_SIDE | PDF_LOSSLESS_SIDE) => (),
        _ => return Err("Invalid preview size".into()),
    }
    if let Some(ms) = request.video_ms {
        if request.page.is_some() { return Err("A video preview cannot contain a PDF page".into()); }
        let bytes = crate::video_index::thumbnail(&request.path, ms, request.side, &std::sync::atomic::AtomicBool::new(false))?;
        return Ok(EncodedPreview { bytes, cacheable: true });
    }
    crate::previews::wire_with_renderer(&request.path, request.page, request.side, &request.cache, renderer)
}

pub fn preview_worker() -> i32 {
    let result = (|| -> Res<Vec<u8>> {
        let mut input = std::io::stdin().lock();
        let mut length = [0; 8];
        input.read_exact(&mut length).map_err(err)?;
        let n = u64::from_le_bytes(length);
        if n > 131072 {
            return Err("Invalid preview request".into());
        }
        let mut bytes = vec![0; n as usize];
        input.read_exact(&mut bytes).map_err(err)?;
        let r: PreviewRequest = serde_json::from_slice(&bytes).map_err(err)?;
        render_preview(r, &mut crate::pdf::PreviewRenderer::default()).map(|preview| preview.bytes)
    })();
    match result {
        Ok(bytes) => {
            if std::io::stdout().write_all(&bytes).is_ok() {
                0
            } else {
                1
            }
        }
        Err(_) => 1,
    }
}
pub fn preview_stream_worker()->i32{
    let mut input=std::io::stdin().lock();let mut output=std::io::stdout().lock();
    let mut renderer=crate::pdf::PreviewRenderer::default();
    loop{
        let mut length=[0u8;8];if input.read_exact(&mut length).is_err(){return 0;}
        let n=u64::from_le_bytes(length);if n>131072{return 1;}
        let mut bytes=vec![0;n as usize];if input.read_exact(&mut bytes).is_err(){return 1;}
        let result=(||->Res<crate::previews::EncodedPreview>{
            let r:PreviewRequest=serde_json::from_slice(&bytes).map_err(err)?;
            render_preview(r, &mut renderer)
        })();
        let (status, bytes) = match result {
            Ok(preview) => (if preview.cacheable { PREVIEW_READY } else { PREVIEW_TRANSIENT }, preview.bytes),
            Err(_) => (PREVIEW_ERROR, Vec::new()),
        };
        if bytes.len()>32*1024*1024{return 1;}
        if output.write_all(&[status]).and_then(|_|output.write_all(&(bytes.len() as u64).to_le_bytes())).and_then(|_|output.write_all(&bytes)).and_then(|_|output.flush()).is_err(){return 1;}
    }
}
