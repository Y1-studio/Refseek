//! Decode only the open GIF, with bounded lookahead and no work on the GUI thread.
use crate::util::{Res, err};
use eframe::egui;
use image::{AnimationDecoder, ImageDecoder};
use std::{
    io::{BufRead, BufReader, Cursor, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc},
    time::{Duration, Instant},
};

struct Frame {
    pixels: egui::ColorImage,
    delay: Duration,
}

struct Job {
    path: PathBuf,
    remote: Option<crate::network::Remote>,
    tx: mpsc::SyncSender<Res<Frame>>,
    cancel: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl Job {
    fn run(&self) {
        if let Err(error) = self.decode() {
            let _ = self.tx.send(Err(error));
        }
        self.ctx.request_repaint();
    }

    fn decode(&self) -> Res<()> {
        if self.cancel.load(Ordering::Relaxed) { return Ok(()); }
        if let Some(remote) = self.remote.as_ref().filter(|remote| remote.is_known(&self.path)) {
            let (bytes, _) = remote.client.raw("POST", "/refseek/v1/file",
                Some(&serde_json::json!({"path":self.path})))?;
            self.frames(Cursor::new(bytes))
        } else {
            self.frames(BufReader::new(std::fs::File::open(&self.path).map_err(err)?))
        }
    }

    fn frames(&self, mut reader: impl BufRead + Seek) -> Res<()> {
        let mut remaining = None;
        loop {
            if self.cancel.load(Ordering::Relaxed) { return Ok(()); }
            let mut decoder = image::codecs::gif::GifDecoder::new(&mut reader).map_err(err)?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(128 << 20);
            decoder.set_limits(limits).map_err(err)?;
            if let image::metadata::LoopCount::Finite(repeats) = decoder.loop_count() {
                remaining.get_or_insert(repeats.get());
            }
            let mut count = 0;
            for frame in decoder.into_frames() {
                if self.cancel.load(Ordering::Relaxed) { return Ok(()); }
                let frame = frame.map_err(err)?;
                let (numerator, denominator) = frame.delay().numer_denom_ms();
                let millis = f64::from(numerator) / f64::from(denominator);
                let delay = Duration::from_secs_f64(if millis < 20. { 0.1 } else { millis / 1000. });
                let mut pixels = frame.into_buffer();
                if pixels.width().max(pixels.height()) > 1280 {
                    pixels = image::DynamicImage::ImageRgba8(pixels)
                        .resize(1280, 1280, image::imageops::FilterType::Triangle).into_rgba8();
                }
                let size = [pixels.width() as usize, pixels.height() as usize];
                let pixels = egui::ColorImage::from_rgba_unmultiplied(size, pixels.as_raw());
                if self.tx.send(Ok(Frame { pixels, delay })).is_err() { return Ok(()); }
                self.ctx.request_repaint();
                count += 1;
            }
            if count == 0 { return Err("GIF contains no frames".into()); }
            if count == 1 || remaining == Some(0) { return Ok(()); }
            remaining = remaining.map(|n| n - 1);
            reader.seek(SeekFrom::Start(0)).map_err(err)?;
        }
    }
}

struct Playing {
    path: PathBuf,
    rx: mpsc::Receiver<Res<Frame>>,
    cancel: Arc<AtomicBool>,
    due: Instant,
    ended: bool,
}

impl Drop for Playing {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Relaxed); }
}

#[derive(Default)]
pub(super) struct Viewer {
    queue: Option<crate::preview_queue::Pool<Job>>,
    playing: Option<Playing>,
    pub texture: Option<egui::TextureHandle>,
    pub failed: bool,
    pub displayed: u64,
}

impl Viewer {
    pub fn clear(&mut self) {
        if self.playing.take().is_none() { return; }
        self.texture = None;
        self.failed = false;
        self.displayed = 0;
        if let Some(queue) = &self.queue { queue.clear(); }
    }

    pub fn show(&mut self, path: &Path, remote: Option<crate::network::Remote>, ctx: &egui::Context) {
        if !self.playing.as_ref().is_some_and(|p| p.path == path) {
            self.clear();
            let queue = self.queue.get_or_insert_with(|| crate::preview_queue::Pool::start(2, || |job: Job| job.run()));
            let (tx, rx) = mpsc::sync_channel(2);
            let cancel = Arc::new(AtomicBool::new(false));
            let path = path.to_path_buf();
            queue.push(Job { path: path.clone(), remote, tx, cancel: cancel.clone(), ctx: ctx.clone() }, false);
            self.playing = Some(Playing { path, rx, cancel, due: Instant::now(), ended: false });
        }
        let playing = self.playing.as_mut().unwrap();
        if playing.ended { return; }
        let now = Instant::now();
        if now >= playing.due {
            match playing.rx.try_recv() {
                Ok(Ok(frame)) => {
                    if let Some(texture) = &mut self.texture {
                        texture.set(frame.pixels, egui::TextureOptions::LINEAR);
                    } else {
                        self.texture = Some(ctx.load_texture("GIF preview", frame.pixels, egui::TextureOptions::LINEAR));
                    }
                    self.displayed += 1;
                    playing.due = now + frame.delay;
                }
                Ok(Err(_)) => {
                    self.failed = true;
                    playing.ended = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => playing.ended = true,
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        if !playing.ended { ctx.request_repaint_after(playing.due.saturating_duration_since(now)); }
    }
}
