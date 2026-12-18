//! Reject client-controlled network/device paths before any filesystem resolution.
use crate::util::*;
use std::{
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};
/// Equate the display and extended Windows spelling, without resolving a path.
pub fn identity(path: &Path) -> String {
    key(Path::new(&display_path(path)))
}
pub fn no_links(path: &Path) -> Res<()> {
    let mut current = PathBuf::new();
    for part in path.components() {
        current.push(part.as_os_str());
        if matches!(part, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_attributes() & 0x400 != 0 {
                    return Err("Links cannot redirect a published path".into());
                }
            }
            Err(e) => {
                if e.kind() == std::io::ErrorKind::NotFound {
                    break;
                } else {
                    return Err("Published path is unavailable".into());
                }
            }
        }
    }
    Ok(())
}
pub fn scoped(path: &Path, roots: &[PathBuf]) -> Res<PathBuf> {
    let text = display_path(path).replace('/', "\\");
    if text.len() > 32768
        || text.contains('\0')
        || !Path::new(&text).is_absolute()
        || text
            .split('\\')
            .any(|s| s == "." || s == ".." || s.ends_with(['.', ' ']))
    {
        return Err("Invalid published path".into());
    }
    // Drive separators are the sole permitted colon; reject alternate streams.
    if text
        .char_indices()
        .any(|(i, c)| c == ':' && !(i == 1 && text.as_bytes()[0].is_ascii_alphabetic()))
    {
        return Err("Invalid published path".into());
    }
    let root = roots
        .iter()
        .filter(|root| under(Path::new(&text), Path::new(&display_path(root))))
        .max_by_key(|r| key(r).len())
        .ok_or("Path is outside the published account folders")?;
    let mut result = root.clone();
    let friendly = display_path(root).replace('/', "\\");
    for part in Path::new(&text)
        .components()
        .skip(Path::new(&friendly).components().count())
    {
        // Push one normal component at a time: a doubled separator must never
        // turn the relative suffix into a new rooted/UNC path.
        match part {
            Component::Normal(name) => result.push(name),
            _ => return Err("Invalid published path".into()),
        }
    }
    if !under(&result, root) {
        return Err("Path is outside the published account folders".into());
    }
    no_links(&result)?;
    Ok(result)
}
