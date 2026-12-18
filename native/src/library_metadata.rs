//! Permission-scoped catalog summaries: count each visible file along its ancestors once.
use crate::{
    folder_labels::{ContentLevel, LabelLookup},
    store::{Library, RootInfo, SearchFolder},
    util::*,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) struct Metadata {
    pub kinds: HashMap<String, usize>,
    pub files: usize,
    pub vectors: usize,
    pub folders: Vec<SearchFolder>,
    pub direct_pdfs: HashMap<String, usize>,
    pub folder_kinds: HashMap<String, BTreeMap<&'static str, usize>>,
    pub infos: Vec<RootInfo>,
}
fn within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|tail| tail.starts_with('\\'))
}
pub(super) fn build(
    lib: &Library,
    scope: &Option<Vec<PathBuf>>,
    cancel: &AtomicBool,
    labels: &LabelLookup,
    level: ContentLevel,
) -> Res<Metadata> {
    let mut scope_keys: Vec<_> = scope
        .iter()
        .flatten()
        .map(|p| (key(p), p.clone()))
        .collect();
    scope_keys.sort_by_key(|(k, _)| k.len());
    let mut grants: Vec<(String, RootInfo)> = vec![];
    for (k, p) in scope_keys {
        if grants.iter().any(|(parent, _)| within(&k, parent)) {
            continue;
        }
        grants.push((
            k,
            RootInfo {
                path: p,
                updated: lib.generation,
                ..Default::default()
            },
        ));
    }
    let permitted = |k: &str, grants: &[(String, RootInfo)]| {
        (scope.is_none() || grants.iter().any(|(root, _)| within(k, root)))
            && (level == ContentLevel::Degenerate || labels.inherited(k).content_level() <= level)
    };
    let mut bases: Vec<_> = lib
        .roots
        .iter()
        .map(|r| (key(&r.info.path), r.info.path.components().count()))
        .collect();
    bases.sort_by_key(|(k, _)| k.len());
    let mut folders = BTreeMap::<String, SearchFolder>::new();
    for root in &lib.roots {
        let k = key(&root.info.path);
        if permitted(&k, &grants) {
            folders.entry(k).or_insert(SearchFolder {
                path: root.info.path.clone(),
                files: 0,
                depth: 0,
            });
        }
    }
    let mut files = HashSet::new();
    let mut kinds = HashMap::<String, usize>::new();
    let mut direct_pdfs = HashMap::new();
    let mut folder_kinds = HashMap::<String, BTreeMap<&'static str, usize>>::new();
    let mut vectors = 0;
    if scope.is_none() || !grants.is_empty() {
        for (at, (path,kind,vector,pdf)) in lib.roots.iter().flat_map(|r|r.records.iter().map(|r|(&r.path,&r.kind,true,r.pdf.is_some())).chain(r.media.iter().map(|r|(&r.path,&r.kind,false,false)))).enumerate() {
            if at % 256 == 0 && cancel.load(Ordering::Relaxed) {
                return Err("Metadata request cancelled".into());
            }
            let k = key(path);
            if !permitted(&k, &grants) {
                continue;
            }
            vectors += usize::from(vector);
            if kind!="attachment"&&(vector||!files.contains(&k)){*kinds.entry(kind.clone()).or_default() += 1;}
            let fresh = files.insert(k.clone());
            for (grant, info) in &mut grants {
                if within(&k, grant) {
                    info.vectors += usize::from(vector);
                    if fresh {
                        info.files += 1;
                    }
                }
            }
            if !fresh {
                continue;
            }
            let file_type = match kind.as_str() {
                "image" if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gif")) => "gif",
                "image" => "still",
                "document" => "document",
                "video" => "video",
                "audio" => "audio",
                "text" => "text",
                _ => "other",
            };
            if pdf && let Some(parent) = path.parent() {
                *direct_pdfs.entry(key(parent)).or_insert(0) += 1;
            }
            let Some((base, depth)) = bases.iter().find(|(base, _)| within(&k, base)) else {
                continue;
            };
            for parent in path.ancestors().skip(1) {
                let parent_key = key(parent);
                if !within(&parent_key, base) {
                    break;
                }
                // Permissions are checked before any folder name or count is accumulated.
                if scope.is_some() && !grants.iter().any(|(grant, _)| within(&parent_key, grant)) {
                    continue;
                }
                *folder_kinds.entry(parent_key.clone()).or_default().entry(file_type).or_default() += 1;
                let row = folders.entry(parent_key).or_insert_with(|| SearchFolder {
                    path: parent.into(),
                    files: 0,
                    depth: parent.components().count().saturating_sub(*depth),
                });
                row.files += 1;
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Metadata request cancelled".into());
    }
    Ok(Metadata {
        kinds,
        files: files.len(),
        vectors,
        direct_pdfs,
        folder_kinds,
        folders: folders.into_values().collect(),
        infos: if scope.is_none() && !labels.has_hidden(level) {
            lib.infos()
        } else {
            if scope.is_none() {
                for root in &lib.roots {
                    let root_key = key(&root.info.path);
                    if permitted(&root_key, &[]) {
                        let mut info = root.info.clone();
                        info.files = files.iter().filter(|k| within(k, &root_key)).count();
                        info.vectors = lib.roots.iter().flat_map(|root| &root.records).filter(|record| {
                            let record_key = key(&record.path);
                            within(&record_key, &root_key) && permitted(&record_key, &[])
                        }).count();
                        grants.push((root_key, info));
                    }
                }
            }
            grants
                .into_iter()
                .filter(|(_, info)| info.files > 0)
                .map(|(_, info)| info)
                .collect()
        },
    })
}
