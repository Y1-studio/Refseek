//! Per-library review marks live in the application home, beside the catalog.
use crate::{folder_labels::ContentLevel, search::Query, store::Library, util::*};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};

const MAX_BYTES: u64 = 32 * 1024 * 1024;
type FileMarks = BTreeMap<String, BTreeMap<String, BTreeSet<Option<u32>>>>;

#[derive(Default, Deserialize, Serialize)]
#[serde(transparent)]
struct SavedMarks(BTreeMap<String, FileMarks>);

#[derive(Debug)]
pub(crate) struct MarkSet {
    files: FileMarks,
    hashes: HashSet<String>,
    revision: String,
}

impl MarkSet {
    fn new(files: FileMarks) -> Res<Self> {
        let hashes = files.values().flat_map(|versions| versions.keys().cloned()).collect();
        let revision = if files.is_empty() { String::new() } else { hash(&serde_json::to_vec(&files).map_err(err)?) };
        Ok(Self { files, hashes, revision })
    }
    pub(crate) fn is_empty(&self) -> bool { self.files.is_empty() }
    pub(crate) fn revision(&self) -> &str { &self.revision }
    pub(crate) fn contains(&self, path: &Path, page: Option<u32>, hash: &str) -> bool {
        self.hashes.contains(hash) && self.files.get(&crate::server_paths::identity(path))
            .and_then(|versions| versions.get(hash)).is_some_and(|pages| pages.contains(&page))
    }
}

#[cfg(feature = "dev-index-reader")]
pub(crate) fn fixture_marks(items: &[(&Path, Option<u32>, &str)]) -> Arc<MarkSet> {
    let mut files = FileMarks::new();
    for (path, page, hash) in items {
        files.entry(crate::server_paths::identity(path)).or_default()
            .entry((*hash).to_owned()).or_default().insert(*page);
    }
    Arc::new(MarkSet::new(files).expect("fixture marks"))
}

type FileStamp = Option<(SystemTime, u64)>;
struct CachedMarks {
    stamp: FileStamp,
    saved: SavedMarks,
    per_library: HashMap<String, Arc<MarkSet>>,
}
static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedMarks>>> = OnceLock::new();

fn marks_path(home: &Path) -> Res<PathBuf> {
    let data = home.join("data");
    // The configured data directory may be a junction. Check the marks file
    // for links after resolving that trusted directory.
    let data = match std::fs::canonicalize(&data) {
        Ok(path) => path,
        Err(error) if error.kind() == ErrorKind::NotFound => data,
        Err(error) => return Err(err(error)),
    };
    Ok(data.join("useless-pages.json"))
}

fn load(cache: &mut HashMap<PathBuf, CachedMarks>, path: &Path) -> Res<()> {
    crate::server_paths::no_links(path)?;
    let stamp = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_BYTES => Some((meta.modified().map_err(err)?, meta.len())),
        Ok(_) => return Err("Useless-page marks exceed the size limit or are not a file".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    if cache.get(path).is_some_and(|entry| entry.stamp == stamp) {
        return Ok(());
    }
    let saved = if stamp.is_some() { read_json(path)? } else { SavedMarks::default() };
    cache.insert(path.to_path_buf(), CachedMarks { stamp, saved, per_library: HashMap::new() });
    Ok(())
}

pub(crate) fn apply_to_query(home: &Path, library: &Path, query: &mut Query) -> Res<()> {
    query.useless_marks = if query.ignore_useless_pages { Some(snapshot(home, library)?) } else { None };
    Ok(())
}

pub(crate) fn ensure_current(home: &Path, library: &Path, revision: Option<&str>) -> Res<()> {
    let marks = snapshot(home, library)?;
    if revision != (!marks.is_empty()).then(|| marks.revision()) {
        return Err("Useless-page marks changed. Repeat the search for current results.".into());
    }
    Ok(())
}

pub(crate) fn snapshot(home: &Path, library: &Path) -> Res<Arc<MarkSet>> {
    let path = marks_path(home)?;
    let library = crate::server_paths::identity(library);
    let mut cache = CACHE.get_or_init(Default::default).lock().map_err(err)?;
    load(&mut cache, &path)?;
    let entry = cache.get_mut(&path).ok_or("Missing marks cache")?;
    if let Some(marks) = entry.per_library.get(&library) {
        return Ok(marks.clone());
    }
    let files = entry.saved.0.get(&library).cloned().unwrap_or_default();
    let marks = Arc::new(MarkSet::new(files)?);
    entry.per_library.insert(library, marks.clone());
    Ok(marks)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Report {
    pub(crate) path: PathBuf,
    pub(crate) page: Option<u32>,
    #[serde(default)]
    pub(crate) sha256: Option<String>,
}

#[derive(Clone)]
pub(crate) struct SavedMark {
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
    pub(crate) page: Option<u32>,
}

pub(crate) fn list(home: &Path, library: &Path) -> Res<Vec<SavedMark>> {
    let marks = snapshot(home, library)?;
    let mut rows = Vec::new();
    for (path, versions) in &marks.files {
        for (sha256, pages) in versions {
            rows.extend(pages.iter().map(|&page| SavedMark {
                path: path.into(), sha256: sha256.clone(), page,
            }));
        }
    }
    Ok(rows)
}

pub(crate) fn undo(home: &Path, library: &Path, mark: &SavedMark) -> Res<bool> {
    let sidecar = marks_path(home)?;
    if under(&sidecar, library) { return Err("Review marks require a separate application home".into()); }
    let mut cache = CACHE.get_or_init(Default::default).lock().map_err(err)?;
    load(&mut cache, &sidecar)?;
    let entry = cache.get(&sidecar).ok_or("Missing marks cache")?;
    let mut saved = SavedMarks(entry.saved.0.clone());
    let library_key = crate::server_paths::identity(library);
    let path_key = crate::server_paths::identity(&mark.path);
    let Some(files) = saved.0.get_mut(&library_key) else { return Ok(false); };
    let Some(versions) = files.get_mut(&path_key) else { return Ok(false); };
    let Some(pages) = versions.get_mut(&mark.sha256) else { return Ok(false); };
    if !pages.remove(&mark.page) { return Ok(false); }
    if pages.is_empty() { versions.remove(&mark.sha256); }
    if versions.is_empty() { files.remove(&path_key); }
    if files.is_empty() { saved.0.remove(&library_key); }
    save(&mut cache, &sidecar, &saved)?;
    Ok(true)
}

fn save(cache: &mut HashMap<PathBuf, CachedMarks>, sidecar: &Path, saved: &SavedMarks) -> Res<()> {
    let bytes = serde_json::to_vec_pretty(saved).map_err(err)?;
    if bytes.len() as u64 > MAX_BYTES { return Err("Useless-page marks exceed the size limit".into()); }
    atomic(sidecar, &bytes)?;
    cache.remove(sidecar);
    Ok(())
}

pub(crate) fn report_indexed(home: &Path, lib: &Library, path: &Path, page: Option<u32>, level: ContentLevel) -> Res<()> {
    apply_reports(home, lib, &[Report { path: path.into(), page, sha256: None }], level, None).map(|_| ())
}

pub(crate) fn apply_reports(
    home: &Path, lib: &Library, reports: &[Report], level: ContentLevel, allowed: Option<&[PathBuf]>,
) -> Res<usize> {
    let sidecar = marks_path(home)?;
    if under(&sidecar, &lib.dir) && lib.reader_stamp.is_some() {
        return Err("Review marks require a separate application home".into());
    }
    let mut pending = BTreeMap::<(String, Option<u32>), Option<&str>>::new();
    for report in reports {
        if !report.path.is_absolute() || report.page == Some(0) {
            return Err("Choose an indexed image or a numbered PDF page".into());
        }
        if let Some(roots) = allowed { crate::server_paths::scoped(&report.path, roots)?; }
        let target = (crate::server_paths::identity(&report.path), report.page);
        let sha256 = report.sha256.as_deref();
        if pending.insert(target, sha256).is_some_and(|previous| previous != sha256) {
            return Err("Reports disagree about the source revision".into());
        }
    }
    if pending.is_empty() { return Ok(0); }
    let labels = crate::folder_labels::load(&lib.dir)?;
    let mut marks = Vec::new();
    for record in lib.roots.iter().flat_map(|root| &root.records) {
        let page = match (&record.pdf, record.kind.as_str()) {
            (Some(pdf), _) if pdf.visual => Some(pdf.page),
            (None, "image") => None,
            _ => continue,
        };
        let target = (crate::server_paths::identity(&record.path), page);
        if pending.get(&target).is_none_or(|expected| expected.is_some_and(|hash| hash != record.hash))
            || labels.content_level(&record.path) > level
            || allowed.is_some_and(|roots| !roots.iter().any(|root| under(&record.path, root)))
        {
            continue;
        }
        pending.remove(&target);
        marks.push((target.0, record.hash.as_str(), page));
        if pending.is_empty() { break; }
    }
    if !pending.is_empty() {
        return Err(format!("{} reviewed item(s) are unavailable at the specified indexed version", pending.len()));
    }

    let mut cache = CACHE.get_or_init(Default::default).lock().map_err(err)?;
    load(&mut cache, &sidecar)?;
    let entry = cache.get_mut(&sidecar).ok_or("Missing marks cache")?;
    let mut saved = SavedMarks(entry.saved.0.clone());
    let files = saved.0.entry(crate::server_paths::identity(&lib.dir)).or_default();
    let mut added = 0;
    for (path, hash, page) in marks {
        added += usize::from(files.entry(path).or_default().entry(hash.into()).or_default().insert(page));
    }
    if added > 0 {
        save(&mut cache, &sidecar, &saved)?;
    }
    Ok(added)
}
