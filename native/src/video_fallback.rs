//! Read-only fallback for MOV/MP4 files when Windows cannot supply a decoder.
use super::TICKS_PER_SECOND;
use crate::{platform, util::{Res, err}};
use std::{
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{ChildStdout, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub(super) struct PictureRange {
    pub(super) start: i64,
    pub(super) duration: i64,
    pub(super) last_frame: i64,
}

pub(super) struct Decoder<'a> {
    executable: PathBuf,
    path: &'a Path,
    cancel: &'a AtomicBool,
}

impl<'a> Decoder<'a> {
    pub(super) fn find(path: &'a Path, cancel: &'a AtomicBool) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if !path.is_absolute() || !["mov", "mp4", "m4v"].iter().any(|ext| extension.eq_ignore_ascii_case(ext)) {
            return None;
        }
        // Use only the existing machine-wide executable. Never search the media folder or PATH.
        let windows = PathBuf::from(std::env::var_os("SystemRoot")?);
        let executable = windows.join("ffmpeg.exe");
        (windows.is_absolute() && executable.is_file()).then_some(Self { executable, path, cancel })
    }

    pub(super) fn picture_range(&self, deadline: Instant) -> Res<PictureRange> {
        // Stream-copy only the selected video track and read its presentation timestamps.
        // Normalise against the input start, which is also the origin used by input seeking.
        let mut command = self.command(&["-copyts", "-start_at_zero"], None);
        command.args([
            "-c:v", "copy", "-copytb", "1", "-avoid_negative_ts", "disabled",
            "-f", "framecrc", "pipe:1",
        ]);
        self.run(command, deadline, read_picture_range)
    }

    pub(super) fn frame(&self, ticks: i64, side: u32, deadline: Instant) -> Res<Vec<u8>> {
        let seek = format!("{}.{:07}", ticks / TICKS_PER_SECOND, ticks % TICKS_PER_SECOND);
        let scale = format!("scale=w='min(iw,{side})':h='min(ih,{side})':force_original_aspect_ratio=decrease,setsar=1");
        let mut command = self.command(&[], Some(&seek));
        command.args([
            "-frames:v", "1", "-filter_threads", "1", "-vf", &scale,
            "-c:v", "png", "-threads", "1", "-f", "image2pipe", "pipe:1",
        ]);
        let png = self.run(command, deadline, |stdout| read_limited(stdout, 16 * 1024 * 1024))?;
        if png.is_empty() {
            return Err("No video frame at the requested time".into());
        }
        Ok(png)
    }

    fn command(&self, global: &[&str], seek: Option<&str>) -> Command {
        let mut command = Command::new(&self.executable);
        platform::hidden(&mut command);
        command.current_dir(self.executable.parent().expect("absolute executable path"));
        command.args(["-hide_banner", "-nostdin", "-nostats", "-v", "error", "-xerror", "-max_alloc", "268435456"]);
        command.args(global);
        if let Some(time) = seek {
            command.args(["-ss", time]);
        }
        // Disable external tracks and protocols such as HTTP, then select a real video stream.
        command.args([
            "-protocol_whitelist", "file", "-f", "mov", "-enable_drefs", "0",
            "-use_absolute_path", "0", "-threads", "2", "-i",
        ]);
        command.arg(self.path).args(["-map", "0:V:0"]);
        command
    }

    fn run<T: Send>(
        &self,
        mut command: Command,
        deadline: Instant,
        read_output: impl FnOnce(ChildStdout) -> Res<T> + Send,
    ) -> Res<T> {
        if self.cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return Err("Video decoding cancelled or timed out".into());
        }
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(err)?;
        let job = match platform::OwnedJob::attach(&child) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let stdout = child.stdout.take().expect("piped FFmpeg stdout");
        let stderr = child.stderr.take().expect("piped FFmpeg stderr");
        thread::scope(|scope| {
            let output = scope.spawn(move || read_output(stdout));
            let log = scope.spawn(move || read_limited(stderr, 64 * 1024));
            let status = loop {
                if self.cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    break Err("Video decoding cancelled or timed out".to_owned());
                }
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => thread::sleep(Duration::from_millis(15)),
                    Err(error) => break Err(err(error)),
                }
            };
            drop(job);
            if status.is_err() {
                let _ = child.wait();
            }
            let status = status?;
            let log = log.join().map_err(|_| "Cannot read FFmpeg log")??;
            if !status.success() {
                let diagnostics = String::from_utf8_lossy(&log);
                let detail = diagnostics.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("Video decoding failed");
                return Err(detail.chars().take(500).collect());
            }
            output.join().map_err(|_| "Cannot read FFmpeg output")?
        })
    }
}

fn read_picture_range(stdout: impl Read) -> Res<PictureRange> {
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let mut time_base = None;
    let mut first = i64::MAX;
    let mut last = None;
    let mut end = 0;
    const LINE_LIMIT: u64 = 4096;
    const DISCARD_PACKET: u32 = 0x4; // AV_PKT_FLAG_DISCARD

    loop {
        line.clear();
        let length = reader.by_ref().take(LINE_LIMIT + 1).read_line(&mut line).map_err(err)?;
        if length == 0 {
            break;
        }
        if length as u64 > LINE_LIMIT {
            return Err("Invalid FFmpeg video timing line".into());
        }
        if let Some(value) = line.strip_prefix("#tb 0: ") {
            let (numerator, denominator) = value.trim().split_once('/').ok_or("Invalid video time base")?;
            let numerator = numerator.parse::<u32>().map_err(err)?;
            let denominator = denominator.parse::<u32>().map_err(err)?;
            if numerator == 0 || denominator == 0 {
                return Err("Invalid video time base".into());
            }
            time_base = Some((numerator, denominator));
            continue;
        }

        // framecrc rows start with stream index, decode time, presentation time and duration.
        let mut fields = line.split(',').map(str::trim);
        if fields.next() != Some("0") {
            continue;
        }
        let Some(pts) = fields.nth(1).and_then(|value| value.parse::<i64>().ok()) else {
            continue;
        };
        let duration = fields.next().and_then(|value| value.parse::<i64>().ok()).unwrap_or(0);
        let discard = fields.filter_map(|field| field.strip_prefix("F=0x"))
            .any(|flags| u32::from_str_radix(flags, 16).is_ok_and(|flags| flags & DISCARD_PACKET != 0));
        if pts < 0 || discard {
            continue;
        }

        first = first.min(pts);
        last = Some(last.map_or(pts, |previous: i64| previous.max(pts)));
        end = end.max(pts as i128 + duration.max(0) as i128);
    }

    let (numerator, denominator) = time_base.ok_or("Video time base is unavailable")?;
    let to_ticks = |timestamp: i128| {
        i64::try_from(timestamp * numerator as i128 * TICKS_PER_SECOND as i128 / denominator as i128)
            .map_err(|_| "Video timestamp is out of range".to_owned())
    };
    let last_frame = to_ticks(last.ok_or("No displayable video frames")? as i128)?;
    let start = to_ticks(first as i128)?;
    let duration = (to_ticks(end)? - start).max(1);
    Ok(PictureRange { start, duration, last_frame })
}

fn read_limited(stream: impl Read, limit: usize) -> Res<Vec<u8>> {
    let mut bytes = Vec::new();
    stream.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() > limit {
        return Err("FFmpeg output exceeded its size limit".into());
    }
    Ok(bytes)
}
