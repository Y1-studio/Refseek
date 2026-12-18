//! Host-owned presentation text. This is not a folder permission or server toggle.
use crate::util::{err, save_json, Res};
use std::path::Path;

pub const DEFAULT: &str = "Spicy folders may contain sensitive or explicit content. Only enable them if you want to see this material.";
pub const MAX_CHARS: usize = 2000;

fn validate(text: &str) -> Res<String> {
    let text = text.trim();
    if text.chars().count() > MAX_CHARS { return Err("Warning must be 2,000 characters or fewer".into()); }
    Ok(if text.is_empty() { DEFAULT.into() } else { text.into() })
}
pub fn load(home: &Path) -> Res<String> {
    let path = home.join("data/server/spicy-warning.json");
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(DEFAULT.into()),
        Err(e) => return Err(err(e)),
    };
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 16384 { return Err("Invalid Spicy warning file".into()); }
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).map_err(err)?).map_err(err)?;
    validate(value["text"].as_str().ok_or("Invalid Spicy warning text")?)
}
pub fn save(home: &Path, text: &str) -> Res<String> {
    let text = validate(text)?;
    save_json(&home.join("data/server/spicy-warning.json"), &serde_json::json!({"text":text}))?;
    Ok(text)
}
