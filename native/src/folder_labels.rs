//! Host-owned labels do not alter vectors or snapshot recovery references.
use crate::util::*;
use eframe::egui;
use serde::{Deserialize,Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::OpenOptions,
    io::{ErrorKind, Read},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};
#[derive(Clone,Copy,Default,Serialize,Deserialize,PartialEq,Debug)]
#[serde(default)]
pub struct Label {
    pub spicy: bool,
    pub course: bool,
    pub degenerate: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum ContentLevel {
    #[default]
    Standard,
    Spicy,
    Degenerate,
}

impl ContentLevel {
    pub fn from_preferences(spicy: bool, degenerate: bool) -> Self {
        if degenerate { Self::Degenerate } else if spicy { Self::Spicy } else { Self::Standard }
    }

    pub fn from_request(value: &serde_json::Value) -> Self {
        match value["content_level"].as_u64() {
            Some(2) => Self::Degenerate,
            Some(1) => Self::Spicy,
            _ if value["content_level"].is_null() && value["show_spicy"] == true => Self::Spicy,
            _ => Self::Standard,
        }
    }

    pub fn from_cookie(cookie: &str) -> Self {
        match cookie.split(';').find_map(|part| part.trim().strip_prefix("refseek_spicy=")) {
            Some("2") => Self::Degenerate,
            Some("1") => Self::Spicy,
            _ => Self::Standard,
        }
    }

    fn courier_bytes(self) -> &'static [u8] {
        match self {
            Self::Standard => b"Standard",
            Self::Spicy => b"Spicy",
            Self::Degenerate => b"Degenerate",
        }
    }
}

impl Label {
    pub fn content_level(self) -> ContentLevel {
        ContentLevel::from_preferences(self.spicy, self.degenerate)
    }

    fn inherit(&mut self, parent: Self) {
        let level = self.content_level().max(parent.content_level());
        self.spicy = level == ContentLevel::Spicy;
        self.degenerate = level == ContentLevel::Degenerate;
        self.course |= parent.course;
    }
}
#[derive(Clone,Default,Serialize,Deserialize)]
#[serde(default)]
pub struct Labels {
    pub revision: u64,
    pub folders: BTreeMap<String, Label>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub courier_checked: BTreeSet<String>,
}
const MAX_LABELS_BYTES: usize = 4 * 1024 * 1024;
type Cache=HashMap<PathBuf,(Option<SystemTime>,u64,Arc<Labels>)>;
static CACHE:OnceLock<Mutex<Cache>>=OnceLock::new();

/// Reuse normalized labels when summarizing a large number of catalog paths.
pub(super) struct LabelLookup(HashMap<String, Label>);

impl LabelLookup {
    pub(super) fn has_hidden(&self, level: ContentLevel) -> bool {
        self.0.values().any(|label| label.content_level() > level)
    }

    pub(super) fn inherited(&self, path_key: &str) -> Label {
        let ancestors = path_key.rmatch_indices('\\').map(|(end, _)| &path_key[..end]);
        let mut effective = Label::default();
        for ancestor in std::iter::once(path_key).chain(ancestors) {
            if let Some(label) = self.0.get(ancestor) {
                effective.inherit(*label);
            }
        }
        effective
    }
}

impl Labels {
    pub fn get(&self,path:&Path)->Label {self.folders.get(&key(path)).copied().unwrap_or_default()}
    pub fn spicy(&self,path:&Path)->bool {self.content_level(path) == ContentLevel::Spicy}
    pub fn course(&self,path:&Path)->bool {self.folders.iter().any(|(root,label)|label.course&&under(path,Path::new(root)))}
    pub fn content_level(&self, path: &Path) -> ContentLevel {
        self.folders.iter().filter(|(root, _)| under(path, Path::new(root)))
            .map(|(_, label)| label.content_level()).max().unwrap_or_default()
    }

    pub fn hidden(&self, level: ContentLevel) -> Vec<PathBuf> {
        self.folders.iter().filter(|(_, label)| label.content_level() > level)
            .map(|(path, _)| PathBuf::from(path)).collect()
    }

    pub(super) fn lookup(&self) -> LabelLookup {
        let mut labels = HashMap::<String, Label>::with_capacity(self.folders.len());
        for (path, label) in &self.folders {
            labels.entry(key(Path::new(path))).or_default().inherit(*label);
        }
        LabelLookup(labels)
    }

}
pub fn load(library:&Path)->Res<Arc<Labels>> {
    let path=library.join("folder-labels.json");
    let meta=match std::fs::symlink_metadata(&path){Ok(m)=>Some(m),Err(e)if e.kind()==std::io::ErrorKind::NotFound=>None,Err(e)=>return Err(err(e))};
    if meta.as_ref().is_some_and(|m|m.len()>MAX_LABELS_BYTES as u64){return Err("Folder labels exceed the limit".into());}
    let modified=meta.as_ref().and_then(|m|m.modified().ok());let len=meta.as_ref().map_or(0,|m|m.len());
    let mut cache=CACHE.get_or_init(Default::default).lock().map_err(err)?;
    if let Some((date,size,labels))=cache.get(&path){if *date==modified&&*size==len{return Ok(labels.clone());}}
    let labels=Arc::new(if meta.is_some(){crate::server_paths::no_links(&path)?;read_json::<Labels>(&path)?}else{Labels::default()});
    if cache.len()>16{cache.clear();}cache.insert(path,(modified,len,labels.clone()));Ok(labels)
}
pub fn save(library:&Path,path:&Path,label:Label)->Res<()> {
    let path=canonical(path)?;if !path.is_dir(){return Err("Choose a folder".into());}
    let mut labels=(*load(library)?).clone();let k=key(&path);
    let level = label.content_level();
    let courier_update = if level != labels.get(&path).content_level() {
        // Keep this explicit choice even if a level file first appears later.
        labels.courier_checked.insert(k.clone());
        CourierUpdate::prepare(path.join("level"), level)?
    } else {
        None
    };
    if label==Label::default(){labels.folders.remove(&k);}else{labels.folders.insert(k,label);}
    save_labels(library, labels, courier_update)
}

fn save_labels(library: &Path, mut labels: Labels, courier_update: Option<CourierUpdate>) -> Res<()> {
    labels.revision=labels.revision.checked_add(1).ok_or("Label revision exhausted")?;
    let bytes = serde_json::to_vec_pretty(&labels).map_err(err)?;
    if bytes.len() > MAX_LABELS_BYTES {
        return Err("Folder labels exceed the limit".into());
    }
    let path = library.join("folder-labels.json");
    if let Some(update) = &courier_update {
        update.write(update.next)?;
    }
    let save = || -> Res<()> {
        let mut cache = CACHE.get_or_init(Default::default).lock().map_err(err)?;
        atomic(&path, &bytes)?;
        cache.remove(&path);
        Ok(())
    };
    if let Err(error) = save() {
        if let Some(update) = &courier_update {
            update.restore().map_err(|restore_error| format!(
                "Could not save the Refseek label: {error}. Could not restore the Pixel Courier file: {restore_error}"
            ))?;
        }
        return Err(error);
    }
    Ok(())
}

struct CourierUpdate {
    path: PathBuf,
    previous: Vec<u8>,
    next: &'static [u8],
}

impl CourierUpdate {
    fn prepare(path: PathBuf, level: ContentLevel) -> Res<Option<Self>> {
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(courier_error(&path, error)),
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(courier_error(&path, "choose an ordinary level file"));
        }
        if !metadata.is_file() {
            return Ok(None);
        }
        // Keep the original bytes for rollback, including unrecognized values.
        const MAX_BACKUP_BYTES: u64 = 64 * 1024;
        let previous = read_courier_bytes(&path, MAX_BACKUP_BYTES)?
            .ok_or_else(|| courier_error(&path, "the file changed during the save"))?;
        if previous.len() as u64 > MAX_BACKUP_BYTES {
            return Err(courier_error(&path, "the file is too large to be a level file"));
        }
        let next = level.courier_bytes();
        if previous == next {
            return Ok(None);
        }
        if metadata.permissions().readonly() {
            return Err(courier_error(&path, "the file is read-only"));
        }
        Ok(Some(Self { path, previous, next }))
    }

    fn write(&self, value: &[u8]) -> Res<()> {
        crate::server_paths::no_links(&self.path).map_err(|error| courier_error(&self.path, error))?;
        atomic(&self.path, value).map_err(|error| courier_error(&self.path, error))
    }

    fn restore(&self) -> Res<()> {
        if read_courier_bytes(&self.path, self.next.len() as u64)?.as_deref() != Some(self.next) {
            return Err(courier_error(&self.path, "the file changed during the save"));
        }
        self.write(&self.previous)
    }
}

fn courier_error(path: &Path, error: impl std::fmt::Display) -> String {
    format!("Pixel Courier level file {}: {error}", display_path(path))
}

pub fn import_courier(library: &Path, current: &Labels, files: Vec<(String, PathBuf)>) -> Res<()> {
    if files.is_empty() {
        return Ok(());
    }
    let mut labels = current.clone();
    for (folder, path) in files {
        let Some(level) = read_courier_level(&path)? else { continue };
        // Record the first read even for Standard or an unrecognized value,
        // so a later manual edit or clear stays authoritative.
        labels.courier_checked.insert(folder.clone());
        if level != ContentLevel::Standard {
            let label = labels.folders.entry(folder).or_default();
            if label.content_level() == ContentLevel::Standard {
                label.spicy = level == ContentLevel::Spicy;
                label.degenerate = level == ContentLevel::Degenerate;
            }
        }
    }
    if labels.courier_checked.len() != current.courier_checked.len() {
        save_labels(library, labels, None)?;
    }
    Ok(())
}

// A missing or redirected file can be tried again if it appears in a later scan.
fn read_courier_level(path: &Path) -> Res<Option<ContentLevel>> {
    const MAX_BYTES: u64 = 64;
    Ok(read_courier_bytes(path, MAX_BYTES)?.map(|bytes| {
        match (bytes.len() as u64 <= MAX_BYTES, bytes.trim_ascii()) {
            (true, b"Standard") => ContentLevel::Standard,
            (true, b"Spicy") => ContentLevel::Spicy,
            (true, b"Degenerate") => ContentLevel::Degenerate,
            _ => ContentLevel::default(),
        }
    }))
}

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

fn read_courier_bytes(path: &Path, limit: u64) -> Res<Option<Vec<u8>>> {
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    let read = || -> std::io::Result<_> {
        let file = OpenOptions::new().read(true).share_mode(1).custom_flags(OPEN_REPARSE_POINT).open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    };
    match read() {
        Ok(level) => Ok(level),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(courier_error(path, error)),
    }
}

pub fn flame(ui:&egui::Ui,rect:egui::Rect){
    let rows=["......rr....",".....roo....",".....roo....","......roo...","..r...roor..",".ror.roooor.",".rooroooyor.","rroooooyyoor","rooooyyyyooor","rooyyyyyyoor","royyywwyyor.","royywwwyyor.",".roywwwyor..","..roywyor...","...rooor....","....rrr....."];
    let cell=(rect.height()/16.).max(1.);for(y,row)in rows.iter().enumerate(){for(x,c)in row.chars().enumerate(){let color=match c{'r'=>egui::Color32::from_rgb(164,43,16),'o'=>egui::Color32::from_rgb(255,113,0),'y'=>egui::Color32::from_rgb(255,211,42),'w'=>egui::Color32::from_rgb(255,248,200),_=>continue};ui.painter().rect_filled(egui::Rect::from_min_size(rect.min+egui::vec2(x as f32*cell,y as f32*cell),egui::vec2(cell,cell)),0.,color);}}
}
