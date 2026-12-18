//! Index full visual frames through the video decoder and the image embedder.
use crate::{
    extract::Part,
    rpc::{Api, prepared_bytes},
    util::{Res, display_path, err},
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Foundation::TimeSpan,
    Graphics::Imaging::ImageStream,
    Media::Editing::{MediaClip, MediaComposition, VideoFramePrecision},
    Storage::{StorageFile, Streams::DataReader},
    Win32::{
        Foundation::E_INVALIDARG,
        Media::MediaFoundation::MF_E_TOPO_CODEC_NOT_FOUND,
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
    core::HSTRING,
};

#[path = "video_fallback.rs"]
mod fallback;

const TICKS_PER_SECOND: i64 = 10_000_000;

enum DecodeError {
    Windows(windows::core::Error),
    PictureTiming(windows::core::Error),
    Message(String),
}

impl From<windows::core::Error> for DecodeError {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error)
    }
}

impl From<String> for DecodeError {
    fn from(error: String) -> Self {
        Self::Message(error)
    }
}

impl From<&str> for DecodeError {
    fn from(error: &str) -> Self {
        Self::Message(error.into())
    }
}

type DecodeResult<T> = Result<T, DecodeError>;

fn with_fallback<T>(
    path: &Path,
    cancel: &AtomicBool,
    result: DecodeResult<T>,
    decode: impl FnOnce(fallback::Decoder<'_>) -> Res<T>,
) -> Res<T> {
    let message = match result {
        Ok(value) => return Ok(value),
        Err(DecodeError::PictureTiming(error)) => error.to_string(),
        Err(DecodeError::Windows(error)) if error.code() == MF_E_TOPO_CODEC_NOT_FOUND => error.to_string(),
        Err(DecodeError::Windows(error)) => return Err(error.to_string()),
        Err(DecodeError::Message(message)) => return Err(message),
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(message);
    }
    let Some(decoder) = fallback::Decoder::find(path, cancel) else {
        return Err(message);
    };
    crate::debug_event!("video_decoder_fallback", serde_json::json!({"path": display_path(path)}));
    decode(decoder).map_err(|error| format!("{message}. FFmpeg fallback: {error}"))
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

macro_rules! wait {
    ($request:expr, $cancel:expr, $deadline:expr) => {{
        let operation = $request?;
        let deadline = $deadline;
        while operation.Status()?.0 == 0 {
            if $cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                let _ = operation.Cancel();
                return Err("Video decoding cancelled or timed out".into());
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        operation.join()?
    }};
}

fn open_video(
    path: &Path,
    side: u32,
    cancel: &AtomicBool,
    deadline: impl Fn() -> Instant,
) -> DecodeResult<(MediaComposition, i64, i32, i32)> {
    let file = wait!(StorageFile::GetFileFromPathAsync(&HSTRING::from(display_path(path))), cancel, deadline());
    let clip = wait!(MediaClip::CreateFromFileAsync(&file), cancel, deadline());
    let duration = clip.OriginalDuration()?.Duration;
    if duration <= 0 {
        return Err("Video has no duration".into());
    }
    let props = clip.GetVideoEncodingProperties()?;
    let w = props.Width()?;
    let h = props.Height()?;
    if w == 0 || h == 0 {
        return Err("Video has no visual track".into());
    }
    let scale = (side as f64 / w.max(h) as f64).min(1.0);
    let width = (w as f64 * scale).round().max(1.0) as i32;
    let height = (h as f64 * scale).round().max(1.0) as i32;
    let composition = MediaComposition::new()?;
    composition.Clips()?.Append(&clip)?;
    Ok((composition, duration, width, height))
}

fn read_frame(stream: ImageStream, cancel: &AtomicBool, deadline: Instant) -> DecodeResult<Vec<u8>> {
    let size = stream.Size()?;
    if size == 0 || size > 16 * 1024 * 1024 {
        return Err("Invalid video frame size".into());
    }
    let input = stream.GetInputStreamAt(0)?;
    let reader = DataReader::CreateDataReader(&input)?;
    if wait!(reader.LoadAsync(size as u32), cancel, deadline) != size as u32 {
        return Err("Incomplete video frame".into());
    }
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn thumbnail_native(
    path: &Path,
    ticks: i64,
    side: u32,
    cancel: &AtomicBool,
    deadline: Instant,
) -> DecodeResult<Vec<u8>> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)?; }
    let _apartment = Apartment;
    let (composition, duration, width, height) = open_video(path, side, cancel, || deadline)?;
    if ticks >= duration {
        return Err("Video timestamp is outside the clip".into());
    }
    let stream = wait!(composition.GetThumbnailAsync(
        TimeSpan { Duration: ticks }, width, height, VideoFramePrecision::NearestFrame
    ), cancel, deadline);
    read_frame(stream, cancel, deadline)
}

pub fn thumbnail(path: &Path, ms: u64, side: u32, cancel: &AtomicBool) -> Res<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(12);
    let ticks = i64::try_from(ms).ok().and_then(|ms| ms.checked_mul(10_000))
        .ok_or("Video timestamp is outside the clip")?;
    let bytes = with_fallback(path, cancel, thumbnail_native(path, ticks, side, cancel, deadline),
        |decoder| decoder.frame(ticks, side, deadline))?;
    let frame = image::load_from_memory(&bytes).map_err(err)?;
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, crate::previews::PREVIEW_JPEG_QUALITY)
        .encode_image(&frame.to_rgb8()).map_err(err)?;
    Ok(jpeg)
}

fn frame_count(duration: i64) -> i64 {
    // Cover the timeline uniformly while bounding model work for long videos.
    (1 + (duration - 1) / (5 * TICKS_PER_SECOND)).min(120)
}

fn sample_ticks(duration: i64, i: i64, count: i64) -> i64 {
    ((duration as i128 * (2 * i + 1) as i128) / (2 * count) as i128) as i64
}

fn embed_frame(api: &Api, bytes: &[u8], ticks: i64, cancel: &AtomicBool) -> Res<Part> {
    let (mime, bytes) = prepared_bytes(bytes)?;
    let vector = api.prepared_image_cancellable(&mime, &bytes, cancel)?;
    let ms = ticks / 10_000;
    Ok(Part {
        snippet: format!("Video frame · {}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000),
        vector,
        video_ms: Some(ms as u64),
        pdf: None,
    })
}

fn embed_native(api: &Api, path: &Path, cancel: &AtomicBool) -> DecodeResult<Vec<Part>> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)?; }
    let _apartment = Apartment;
    let deadline = || Instant::now() + Duration::from_secs(60);
    let (composition, duration, width, height) = open_video(path, 1024, cancel, deadline)?;
    let count = frame_count(duration);
    let thumbnail = |i| composition.GetThumbnailAsync(
        TimeSpan { Duration: sample_ticks(duration, i, count) },
        width, height, VideoFramePrecision::NearestFrame,
    );
    let mut next = Some(thumbnail(0));
    let mut frames = Vec::new();
    for i in 0..count {
        if cancel.load(Ordering::Relaxed) {
            if let Some(Ok(op)) = next.take() {
                let _ = op.Cancel();
            }
            return Err("Video indexing cancelled".into());
        }
        let stream = (|| -> DecodeResult<_> {
            Ok(wait!(next.take().ok_or("Missing video frame request")?, cancel, deadline()))
        })().map_err(|error| match error {
            // Windows can reject a time within its reported duration if only audio remains.
            DecodeError::Windows(error) if error.code() == E_INVALIDARG => DecodeError::PictureTiming(error),
            error => error,
        })?;
        let bytes = read_frame(stream, cancel, deadline())?;
        // Schedule only the next decode while this frame is embedded.
        next = if i + 1 < count { Some(thumbnail(i + 1)) } else { None };
        frames.push(embed_frame(api, &bytes, sample_ticks(duration, i, count), cancel)?);
    }
    Ok(frames)
}

pub fn embed(api: &Api, path: &Path, cancel: &AtomicBool) -> Res<Vec<Part>> {
    with_fallback(path, cancel, embed_native(api, path, cancel), |decoder| {
        let deadline = || Instant::now() + Duration::from_secs(60);
        let picture = decoder.picture_range(Instant::now() + Duration::from_secs(300))?;
        let count = frame_count(picture.duration);
        (0..count).map(|i| {
            // Input seeking asks for the next frame, so keep even one-frame clips reachable.
            let ticks = (picture.start + sample_ticks(picture.duration, i, count)).min(picture.last_frame);
            let bytes = decoder.frame(ticks, 1024, deadline())?;
            embed_frame(api, &bytes, ticks, cancel)
        }).collect()
    })
}

pub fn playback(lib: &crate::store::Library, record: &crate::store::Record) -> Option<serde_json::Value> {
    let start = record.video_ms?;
    let item = crate::media::Item {
        path: record.path.clone(), size: record.size, modified: record.modified, kind: record.kind.clone()
    };
    Some(serde_json::json!({
        "start_ms": start, "id": crate::media::id(&lib.dir, &item),
        "size": item.size, "modified": item.modified.to_string()
    }))
}
