use crate::{
    rpc::{Api, media},
    util::*,
};
use std::{fs, io::Read, path::Path};

const DOCUMENT_XML_LIMIT: u64 = 20 * 1024 * 1024;

pub fn kind(p: &Path) -> Option<&'static str> {
    let e = p.extension()?.to_string_lossy().to_lowercase();
    if [
        "jpg", "jpeg", "png", "webp", "gif", "bmp", "tif", "tiff", "ico", "ppm", "pgm",
    ]
    .contains(&e.as_str())
    {
        Some("image")
    } else if ["pdf", "docx", "pptx", "xlsx", "odt", "ods", "odp"].contains(&e.as_str()) {
        Some("document")
    } else if [
        "txt", "md", "csv", "json", "xml", "html", "htm", "rst", "log", "yaml", "yml", "toml",
        "py", "rs", "js", "ts", "tsx", "jsx", "c", "h", "cpp", "java", "go", "sh", "sql", "css",
    ]
    .contains(&e.as_str())
    {
        Some("text")
    } else if ["wav", "mp3", "flac", "ogg", "m4a"].contains(&e.as_str()) {
        Some("audio")
    } else if ["mp4", "webm", "mkv", "mov", "avi"].contains(&e.as_str()) {
        Some("video")
    } else {
        None
    }
}
pub fn source_limit(path:&Path,kind:&str)->Option<(u64,&'static str)>{
    match kind {
        "video"=>None,
        "audio"=>Some((64<<20,"Media exceeds 64 MiB")),
        "text"=>Some((20<<20,"Text exceeds 20 MiB")),
        _ if crate::pdf::is_pdf(path)=>Some((crate::pdf::MAX_SOURCE_BYTES,"PDF exceeds 1 GiB")),
        _=>Some((256<<20,"File exceeds 256 MiB")),
    }
}
fn bounded_input(path:&Path,kind:&str)->Res<Vec<u8>>{
    let(limit,message)=source_limit(path,kind).ok_or("Missing source limit")?;
    let file=fs::File::open(path).map_err(err)?;
    let size = file.metadata().map_err(err)?.len();
    read_bounded(file, size, limit, message)
}

fn read_bounded(reader: impl Read, declared_size: u64, limit: u64, message: &str) -> Res<Vec<u8>> {
    if declared_size > limit {
        return Err(message.into());
    }
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() as u64 > limit {
        return Err(message.into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::read_bounded;
    use std::io::Cursor;

    #[test]
    fn bounded_read_uses_actual_bytes_and_stops_after_one_extra_byte() {
        let mut stream = Cursor::new(b"abcdef");
        assert_eq!(read_bounded(&mut stream, 1, 3, "too long"), Err("too long".into()));
        assert_eq!(stream.position(), 4);
        assert_eq!(read_bounded(&mut stream, 0, 2, "too long").unwrap(), b"ef");
        assert!(read_bounded(stream, 0, 0, "too long").unwrap().is_empty());
    }
}

fn strip(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                tag = true;
                out.push(' ');
            }
            '>' => tag = false,
            _ => {
                if !tag {
                    out.push(c)
                }
            }
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}
pub fn text(p: &Path) -> Res<String> {
    let _stage = crate::debug_log::stage("text_extraction", ||serde_json::json!({"path":display_path(p)}));
    let e = p
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if e == "pdf" {
        // Some PDFs trigger assertions inside pdf-extract (e.g. odd-length
        // ToUnicode mappings). Contain those at the read-only parser boundary,
        // so the indexer's ordinary per-file failure handling retains old data.
        let result = std::panic::catch_unwind(|| pdf_extract::extract_text(p))
            .map_err(|payload| {
                let message = payload.downcast_ref::<String>().map(String::as_str)
                    .or_else(|| payload.downcast_ref::<&str>().copied())
                    .unwrap_or("unknown parser panic");
                format!("PDF reader failed: {message}. Previous vectors retained; file skipped.")
            }).and_then(|parsed| parsed.map_err(err));
        crate::debug_event!("pdf_extraction_result", serde_json::json!({"path":display_path(p),
            "text_bytes":result.as_ref().ok().map(String::len),"error":result.as_ref().err()}));
        return result;
    }
    if kind(p) == Some("document") {
        let mut zip = zip::ZipArchive::new(fs::File::open(p).map_err(err)?).map_err(err)?;
        let mut parts = vec![];
        let mut remaining = DOCUMENT_XML_LIMIT;
        for i in 0..zip.len() {
            let f = zip.by_index(i).map_err(err)?;
            let name = f.name();
            if name.ends_with(".xml")
                && (name.starts_with("word/")
                    || name.starts_with("ppt/slides/")
                    || name.starts_with("xl/worksheets/")
                    || name == "xl/sharedStrings.xml"
                    || name == "content.xml")
            {
                let declared_size = f.size();
                let bytes = read_bounded(f, declared_size, remaining, "Document text exceeds 20 MiB")?;
                remaining -= bytes.len() as u64;
                let xml = std::str::from_utf8(&bytes).map_err(err)?;
                parts.push(strip(xml));
            }
        }
        return Ok(parts.join("\n"));
    }
    let b = bounded_input(p,"text")?;
    let s = if b.starts_with(&[0xff, 0xfe]) {
        String::from_utf16_lossy(
            &b[2..]
                .chunks_exact(2)
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(&b).into_owned()
    };
    Ok(if ["html", "htm", "xml"].contains(&e.as_str()) {
        strip(&s)
    } else {
        s
    })
}
pub fn chunks(s: &str) -> Res<Vec<String>> {
    let chars = s.chars().collect::<Vec<_>>();
    let mut out = vec![];
    let mut at = 0;
    let mut covered = 0;
    while at < chars.len() && out.len() < 400 {
        let end = (at + 1600).min(chars.len());
        covered = end;
        let v = chars[at..end].iter().collect::<String>();
        if !v.trim().is_empty() {
            out.push(v)
        }
        if end == chars.len() {
            break;
        }
        at = end - 200;
    }
    if chars[covered..].iter().any(|c| !c.is_whitespace()) {
        return Err("Document exceeds 400 text chunks; split it into smaller files. Previous vectors were retained rather than replacing them with a partial index.".into());
    }
    Ok(out)
}
pub struct Part {
    pub snippet: String,
    pub vector: Vec<f64>,
    pub video_ms: Option<u64>,
    pub pdf: Option<crate::pdf::Location>,
}
impl Part {
    pub fn plain((snippet, vector): (String, Vec<f64>)) -> Self { Self { snippet, vector, video_ms: None, pdf: None } }
}
pub fn embed_pdf(api: &Api, path: &Path, cancel: &std::sync::atomic::AtomicBool,
    progress: &dyn Fn(String)) -> Res<Vec<Part>> {
    let document = crate::pdf::Document::open(path, cancel)?;
    let pages = document.text_pages(path,cancel)?;
    if pages.len() != document.pages as usize {
        return Err("PDF text and rendered page counts disagree; previous vectors retained".into());
    }
    if pages.iter().map(String::len).sum::<usize>() > 20 * 1024 * 1024 {
        return Err("PDF text exceeds 20 MiB; previous vectors retained".into());
    }
    let title = path.file_name().unwrap_or_default().to_string_lossy();
    let mut result = vec![];
    for (index, text) in pages.iter().enumerate() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("PDF indexing cancelled; previous file vectors retained".into());
        }
        let number = index as u32 + 1;
        progress(format!("{} · PDF page {number}/{}", title, document.pages));
        let parts = chunks(text)?;
        let png = document.render(number, 1024, cancel)?;
        let vector = api.prepared_image_cancellable("image/png", &png, cancel)?;
        result.push(Part { snippet: text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(500).collect(),
            vector, video_ms: None, pdf: Some(crate::pdf::Location { page: number, pages: document.pages, visual: true }) });
        for batch in parts.chunks(4) {
            let vectors = api.embed_cancellable(batch.iter().map(|text|
                serde_json::json!(format!("title: {title} | page: {number} | text: {text}"))).collect(), cancel)?;
            if vectors.len() != batch.len() { return Err("Incomplete PDF text embeddings; previous vectors retained".into()); }
            for (text, vector) in batch.iter().zip(vectors) {
                result.push(Part { snippet: text.chars().take(500).collect(), vector,
                    video_ms: None, pdf: Some(crate::pdf::Location { page: number, pages: document.pages, visual: false }) });
            }
        }
    }
    Ok(result)
}
pub fn embed_file(
    api: &Api,
    p: &Path,
    k: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Res<Vec<(String, Vec<f64>)>> {
    let _stage = crate::debug_log::stage("embed_file", ||serde_json::json!({"path":display_path(p),"kind":k}));
    if k == "image" {
        return Ok(vec![(String::new(), api.image_cancellable(p, cancel)?)]);
    }
    if k == "audio" {
        let b = bounded_input(p,"audio")?;
        let ext = p.extension().unwrap_or_default().to_string_lossy();
        let mime = match ext.as_ref() {
            "mp3" => "audio/mpeg".into(),
            "m4a" => "audio/mp4".into(),
            "wav" => "audio/wav".into(),
            "mov" => "video/quicktime".into(),
            _ => format!("{k}/{ext}"),
        };
        return Ok(vec![(
            String::new(),
            api.embed_cancellable(vec![media(&mime, &b)], cancel)?.remove(0),
        )]);
    }
    let s = text(p)?;
    let parts = chunks(&s)?;
    crate::debug_event!("document_chunks", serde_json::json!({"path":display_path(p),"chunks":parts.len()}));
    if parts.is_empty() {
        return Err("No readable text (scanned PDFs need OCR)".into());
    }
    let title = p.file_name().unwrap_or_default().to_string_lossy();
    let mut result = vec![];
    for (batch_index, batch) in parts.chunks(4).enumerate() {
        let _batch_stage = crate::debug_log::stage("document_embedding_batch", ||serde_json::json!({
            "path":display_path(p),"batch":batch_index+1,"chunks":batch.len(),"total_chunks":parts.len()}));
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Indexing cancelled; previous file vectors retained".into());
        }
        let vectors = api.embed_cancellable(
            batch
                .iter()
                .map(|s| serde_json::json!(format!("title: {title} | text: {s}")))
                .collect(), cancel,
        )?;
        for (s, v) in batch.iter().zip(vectors) {
            result.push((s.chars().take(500).collect(), v));
        }
    }
    Ok(result)
}
