//! Reuse a PDF hash only while the exact verified file remains write-locked.
use crate::util::{Res, err};
use std::{
    collections::HashMap,
    fs::File,
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, TryLockError, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx},
};

const LEASE: Duration = Duration::from_secs(5);
const MAX_FILES: usize = 16;

#[derive(Eq, Hash, PartialEq)]
struct SourceKey {
    path: PathBuf,
    volume: u64,
    file_id: [u8; 16],
    indexed_hash: String,
}

struct Proof {
    _locked_file: File,
    last_use: Instant,
}

type Slot = Arc<Mutex<Option<Proof>>>;
type Cache = Mutex<HashMap<SourceKey, Slot>>;
static CACHE: OnceLock<Option<Arc<Cache>>> = OnceLock::new();

fn cache() -> Option<&'static Arc<Cache>> {
    CACHE.get_or_init(|| {
        let cache = Arc::new(Cache::default());
        let shared = cache.clone();
        std::thread::Builder::new().name("pdf-preview-source-expiry".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            let Ok(mut entries) = shared.lock() else { return; };
            entries.retain(|_, slot| {
                Arc::strong_count(slot) > 1 || slot.lock().ok().is_some_and(|proof| {
                    proof.as_ref().is_some_and(|proof| proof.last_use.elapsed() < LEASE)
                })
            });
        }).ok()?;
        Some(cache)
    }).as_ref()
}

pub(super) fn verify_hash(file: &mut File, expected: &str, cancel: &AtomicBool) -> Res<()> {
    if crate::sha256::reader(file, Some(cancel), "File read cancelled")? != expected {
        return Err("The indexed source changed".into());
    }
    Ok(())
}

pub(super) fn verify(file: &mut File, path: &Path, expected: &str, cancel: &AtomicBool, retain: bool) -> Res<()> {
    let mut id = FILE_ID_INFO::default();
    let file_id = unsafe {
        GetFileInformationByHandleEx(HANDLE(file.as_raw_handle()), FileIdInfo,
            (&mut id as *mut FILE_ID_INFO).cast(), size_of::<FILE_ID_INFO>() as u32)
    };
    if file_id.is_err() || id.FileId.Identifier == [0; 16] {
        return verify_hash(file, expected, cancel);
    }
    let key = SourceKey {
        path: path.into(), volume: id.VolumeSerialNumber, file_id: id.FileId.Identifier,
        indexed_hash: expected.into(),
    };
    let slot = cache().and_then(|cache| {
        let mut entries = cache.lock().ok()?;
        if let Some(slot) = entries.get(&key) { return Some(slot.clone()); }
        if !retain || entries.len() >= MAX_FILES { return None; }
        Some(entries.entry(key).or_default().clone())
    });
    let Some(slot) = slot else { return verify_hash(file, expected, cancel); };
    let mut proof = loop {
        if cancel.load(Ordering::Relaxed) { return Err("File read cancelled".into()); }
        match slot.try_lock() {
            Ok(proof) => break proof,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => return Err(err(error)),
        }
    };
    if let Some(proof) = proof.as_mut().filter(|proof| proof.last_use.elapsed() < LEASE) {
        if retain { proof.last_use = Instant::now(); }
        return Ok(());
    }
    *proof = None;
    verify_hash(file, expected, cancel)?;
    if retain && let Ok(locked_file) = file.try_clone() {
        *proof = Some(Proof { _locked_file: locked_file, last_use: Instant::now() });
    }
    Ok(())
}
