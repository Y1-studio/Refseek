//! Full-page PDF rendering through Windows' native PDF engine. No browser or
//! external executable; all rendering runs away from the GUI thread.
use crate::util::*;
use serde::{Deserialize, Serialize};
use std::{os::windows::ffi::OsStrExt, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant, SystemTime}};
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream, IRandomAccessStream},
    Win32::{System::{Com::{STGM_READ,STGM_SHARE_DENY_NONE},
        WinRT::{CreateRandomAccessStreamOverStream,BSOS_DEFAULT,RoInitialize,RoUninitialize,RO_INIT_MULTITHREADED}},
        UI::Shell::SHCreateStreamOnFileEx},
    core::PCWSTR,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// Physical page numbers are one-based, independent of printed page labels.
    pub page: u32,
    pub pages: u32,
    pub visual: bool,
}
pub fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}
pub const MAX_SOURCE_BYTES:u64=1024*1024*1024;

struct Apartment;
impl Drop for Apartment { fn drop(&mut self) { unsafe { RoUninitialize(); } } }

// Poll Windows asynchronous operations so cancelling a long PDF never requires
// waiting for the next model call. Bound a stalled OS operation as well.
macro_rules! wait_pdf {
    ($operation:expr, $cancel:expr) => {{
        let operation = $operation.map_err(err)?;
        let since = Instant::now();
        while operation.Status().map_err(err)?.0 == 0 {
            if $cancel.load(Ordering::Relaxed) || since.elapsed() > Duration::from_secs(60) {
                let _ = operation.Cancel();
                return Err("PDF operation cancelled or timed out; previous vectors retained".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        operation.join().map_err(err)?
    }};
}

pub struct Document {
    document: PdfDocument,
    pub pages: u32,
    _stream: IRandomAccessStream,
    recovered: Option<Vec<u8>>,
    _apartment: Apartment,
}
impl Document {
    pub fn open(path: &Path, cancel: &AtomicBool) -> Res<Self> {
        if cancel.load(Ordering::Relaxed) { return Err("PDF loading cancelled".into()); }
        unsafe { RoInitialize(RO_INIT_MULTITHREADED).map_err(err)?; }
        let apartment = Apartment;
        let path = canonical(path)?;
        // StorageFile rejects canonical extended Windows paths. Bridge a native
        // read-only file stream instead, retaining long-path and UNC identity.
        let wide = path.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
        let file = unsafe { SHCreateStreamOnFileEx(PCWSTR(wide.as_ptr()),
            (STGM_READ|STGM_SHARE_DENY_NONE).0,0,false,None).map_err(err)? };
        let stream: IRandomAccessStream = unsafe { CreateRandomAccessStreamOverStream(&file,BSOS_DEFAULT).map_err(err)? };
        let original = (|| -> Res<PdfDocument> { Ok(wait_pdf!(PdfDocument::LoadFromStreamAsync(&stream), cancel)) })();
        let (document, stream, recovered) = match original {
            Ok(document) => (document, stream, None),
            Err(original) => {
                if cancel.load(Ordering::Relaxed) { return Err(original); }
                let (bytes, expected_pages) = recover(&path, cancel)
                    .map_err(|error| format!("Windows PDF reader: {original}; recovery: {error}. Previous vectors retained"))?;
                let memory = InMemoryRandomAccessStream::new().map_err(err)?;
                let writer = DataWriter::CreateDataWriter(&memory).map_err(err)?;
                writer.WriteBytes(&bytes).map_err(err)?;
                let written = wait_pdf!(writer.StoreAsync(), cancel);
                if written as usize != bytes.len() { return Err("Incomplete recovered PDF stream".into()); }
                writer.DetachStream().map_err(err)?;
                memory.Seek(0).map_err(err)?;
                let document = wait_pdf!(PdfDocument::LoadFromStreamAsync(&memory), cancel);
                if document.PageCount().map_err(err)? != expected_pages {
                    return Err("Recovered PDF page count changed; previous vectors retained".into());
                }
                crate::debug_event!("pdf_native_recovered", serde_json::json!({"path":display_path(&path),"pages":expected_pages,"original_error":original}));
                (document, memory.into(), Some(bytes))
            }
        };
        let pages = document.PageCount().map_err(err)?;
        if pages == 0 { return Err("PDF has no pages; previous vectors retained".into()); }
        Ok(Self { document, pages, _stream:stream, recovered, _apartment: apartment })
    }
    pub fn text_pages(&self, path: &Path, cancel:&AtomicBool) -> Res<Vec<String>> {
        let primary=if let Some(bytes) = &self.recovered {
            guarded_text(|| extract_pages(lopdf::Document::load_mem(bytes).map_err(err)?,cancel))
        } else { primary_text_pages(path,cancel) };
        fallback_text(path,primary,Some(self.pages),cancel)
    }
    pub fn render(&self, number: u32, max_side: u32, cancel: &AtomicBool) -> Res<Vec<u8>> {
        if number == 0 || number > self.pages { return Err("PDF page is out of range".into()); }
        if cancel.load(Ordering::Relaxed) { return Err("PDF rendering cancelled".into()); }
        let page = self.document.GetPage(number - 1).map_err(err)?;
        let result = (|| {
            let size = page.Size().map_err(err)?;
            if !size.Width.is_finite() || !size.Height.is_finite() || size.Width <= 0. || size.Height <= 0. {
                return Err("Invalid PDF page dimensions".into());
            }
            let scale = max_side.clamp(64, 3200) as f32 / size.Width.max(size.Height);
            let options = PdfPageRenderOptions::new().map_err(err)?;
            options.SetDestinationWidth((size.Width * scale).round().max(1.) as u32).map_err(err)?;
            options.SetDestinationHeight((size.Height * scale).round().max(1.) as u32).map_err(err)?;
            options.SetBackgroundColor(windows::UI::Color { A: 255, R: 255, G: 255, B: 255 }).map_err(err)?;
            options.SetIsIgnoringHighContrast(true).map_err(err)?;
            let stream = InMemoryRandomAccessStream::new().map_err(err)?;
            wait_pdf!(page.RenderWithOptionsToStreamAsync(&stream, &options), cancel);
            let length = stream.Size().map_err(err)?;
            if length == 0 || length > 64 * 1024 * 1024 { return Err("Invalid rendered PDF page size".into()); }
            let input = stream.GetInputStreamAt(0).map_err(err)?;
            let reader = DataReader::CreateDataReader(&input).map_err(err)?;
            let loaded = wait_pdf!(reader.LoadAsync(length as u32), cancel);
            if loaded as u64 != length { return Err("Incomplete PDF page render".into()); }
            let mut bytes = vec![0; length as usize];
            reader.ReadBytes(&mut bytes).map_err(err)?;
            Ok(bytes)
        })();
        let _ = page.Close();
        result
    }
}

fn guarded_text(f: impl FnOnce() -> Res<Vec<String>> + std::panic::UnwindSafe) -> Res<Vec<String>> {
    // Preserve the PDF crash recovery boundary, including panics in font maps.
    std::panic::catch_unwind(f)
        .map_err(|payload| {
            let message = payload.downcast_ref::<String>().map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or("unknown parser panic");
            format!("PDF reader failed: {message}. Previous vectors retained; file skipped.")
        }).and_then(|parsed| parsed)
}

fn readable_document(document: lopdf::Document) -> Res<lopdf::Document> {
    if document.is_encrypted() {
        // The loader clears /Encrypt after successfully opening an empty-password PDF.
        return Err("PDF requires a password or unsupported encryption".into());
    }
    Ok(document)
}

fn extract_pages(document: lopdf::Document, cancel:&AtomicBool) -> Res<Vec<String>> {
    let document = readable_document(document)?;
    document.get_pages().keys().map(|&page| {
        if cancel.load(Ordering::Relaxed){return Err("PDF text extraction cancelled".into());}
        let mut text = String::new();
        let mut output = pdf_extract::PlainTextOutput::new(&mut text);
        pdf_extract::output_doc_page(&document, &mut output, page).map_err(err)?;
        Ok(text)
    }).collect()
}

// Some old producers put binary bytes on the version line. Replace just the
// separator after %PDF-x.y, preserving every object/xref offset in the source.
fn repair_header(bytes: &mut [u8]) -> bool {
    if bytes.len() > 8 && bytes.starts_with(b"%PDF-") && bytes[5].is_ascii_digit()
        && bytes[6] == b'.' && bytes[7].is_ascii_digit() && matches!(bytes[8], b' ' | b'\t') {
        bytes[8] = b'\n'; true
    } else { false }
}

fn repair_syntax(bytes: &mut [u8]) -> bool {
    let mut changed = repair_header(bytes);
    // A few older producers write CR+CR instead of CR+LF in their 20-byte
    // xref entries. Touch only verified entries in the last plain xref table,
    // never content/image streams, and keep all byte offsets unchanged.
    if let Some(marker) = bytes.windows(9).rposition(|w|w == b"startxref") {
        let tail = &bytes[marker + 9..];
        let digits = tail.iter().position(|b|!b.is_ascii_whitespace()).unwrap_or(tail.len());
        let length = tail[digits..].iter().take_while(|b|b.is_ascii_digit()).count();
        let offset = std::str::from_utf8(&tail[digits..digits + length]).ok().and_then(|s|s.parse::<usize>().ok());
        if let Some(offset) = offset.filter(|&o|o < marker && bytes[o..].starts_with(b"xref")) {
            if let Some(end) = bytes[offset..marker].windows(7).position(|w|w == b"trailer") {
                for i in offset..(offset + end).saturating_sub(19) {
                    let entry = &bytes[i..i + 20];
                    if entry[..10].iter().all(u8::is_ascii_digit) && entry[10] == b' '
                        && entry[11..16].iter().all(u8::is_ascii_digit) && entry[16] == b' '
                        && matches!(entry[17], b'n' | b'f') && &entry[18..] == b"\r\r" {
                        bytes[i + 19] = b'\n'; changed = true;
                    }
                }
            }
        }
    }
    changed
}

pub(crate) fn source_bytes(path: &Path) -> Res<Vec<u8>> {
    if std::fs::metadata(path).map_err(err)?.len() > MAX_SOURCE_BYTES {
        return Err("PDF exceeds the 1 GiB recovery limit".into());
    }
    std::fs::read(path).map_err(err)
}

fn flatten_pages(document: &mut lopdf::Document) -> Res<u32> {
    let pages = document.get_pages();
    let old_root = document.catalog().map_err(err)?.get(b"Pages").map_err(err)?.as_reference().map_err(err)?;
    let expected = document.get_dictionary(old_root).map_err(err)?.get(b"Count").map_err(err)?.as_i64().map_err(err)?;
    if expected <= 0 || expected as usize != pages.len() { return Err("Incomplete PDF page tree; previous vectors retained".into()); }
    let root = document.new_object_id();
    for &id in pages.values() {
        let mut inherited = lopdf::Dictionary::new();
        let mut next = Some(id);
        let mut seen = std::collections::HashSet::new();
        while let Some(ancestor) = next {
            if !seen.insert(ancestor) { return Err("Cyclic PDF page parents; previous vectors retained".into()); }
            let dictionary = document.get_dictionary(ancestor).map_err(err)?;
            for name in [b"Resources".as_slice(), b"MediaBox", b"CropBox", b"Rotate"] {
                if !inherited.has(name) {
                    if let Ok(value) = dictionary.get(name) { inherited.set(name, value.clone()); }
                }
            }
            next = dictionary.get(b"Parent").ok().map(|p|p.as_reference().map_err(err)).transpose()?;
        }
        let page = document.get_object_mut(id).map_err(err)?.as_dict_mut().map_err(err)?;
        for (name, value) in inherited.iter() { page.set(name.clone(), value.clone()); }
        page.set("Parent", root);
    }
    let mut dictionary = lopdf::Dictionary::new();
    dictionary.set("Type", lopdf::Object::Name(b"Pages".to_vec()));
    dictionary.set("Count", expected);
    dictionary.set("Kids", lopdf::Object::Array(pages.values().map(|&id|lopdf::Object::Reference(id)).collect()));
    document.objects.insert(root, lopdf::Object::Dictionary(dictionary));
    document.catalog_mut().map_err(err)?.set("Pages", root);
    Ok(pages.len() as u32)
}

// Only a private in-memory transport is rewritten. The source path, hash,
// page geometry and index identity stay tied to the original file.
fn recover(path: &Path, cancel: &AtomicBool) -> Res<(Vec<u8>, u32)> {
    let mut bytes = source_bytes(path)?;
    repair_syntax(&mut bytes);
    let result = std::panic::catch_unwind(|| -> Res<(Vec<u8>, u32)> {
        let mut document = readable_document(lopdf::Document::load_mem(&bytes).map_err(err)?)?;
        // Windows rejects some otherwise readable, deeply nested page trees.
        // Resolve inheritable attributes before giving every page one parent.
        let pages = flatten_pages(&mut document)?;
        if cancel.load(Ordering::Relaxed) { return Err("PDF recovery cancelled".into()); }
        let mut output = Vec::new();
        document.save_to(&mut output).map_err(err)?;
        Ok((output, pages))
    }).map_err(|_| "PDF recovery parser failed; previous vectors retained".to_string())?;
    if cancel.load(Ordering::Relaxed) { return Err("PDF recovery cancelled".into()); }
    result
}

pub fn text_pages(path: &Path) -> Res<Vec<String>> {
    let cancel=AtomicBool::new(false);
    fallback_text(path,primary_text_pages(path,&cancel),None,&cancel)
}
fn fallback_text(path:&Path,primary:Res<Vec<String>>,expected:Option<u32>,cancel:&AtomicBool)->Res<Vec<String>> {
    match primary {
        Ok(pages)=>Ok(pages),
        Err(error)=>{
            if cancel.load(Ordering::Relaxed){return Err(error);}
            let pages=crate::pdf_text::pages(path,expected,cancel)
                .map_err(|fallback|format!("{error}; native text fallback: {fallback}. Previous vectors retained"))?;
            crate::debug_event!("pdf_text_recovered",serde_json::json!({"path":display_path(path),"pages":pages.len(),"primary_error":error}));
            Ok(pages)
        }
    }
}
fn primary_text_pages(path:&Path,cancel:&AtomicBool)->Res<Vec<String>> {
    if std::fs::metadata(path).map_err(err)?.len()>MAX_SOURCE_BYTES {return Err("PDF exceeds the 1 GiB source limit".into());}
    let mut result = guarded_text(|| extract_pages(lopdf::Document::load(path).map_err(err)?,cancel));
    if result.as_ref().err().is_some_and(|e|e.contains("invalid file header") || e.contains("invalid file trailer")) {
        let mut bytes = source_bytes(path)?;
        if repair_syntax(&mut bytes) {
            result = guarded_text(|| extract_pages(lopdf::Document::load_mem(&bytes).map_err(err)?,cancel));
            crate::debug_event!("pdf_syntax_recovered", serde_json::json!({"path":display_path(path),"passed":result.is_ok()}));
        }
    }
    crate::debug_event!("pdf_extraction_result", serde_json::json!({"path":display_path(path),
        "pages":result.as_ref().ok().map(Vec::len),"error":result.as_ref().err()}));
    result
}

/// One open document on the thumbnail thread; invalidate when its file changes.
#[derive(Default)]
pub struct PreviewRenderer { current: Option<(PathBuf, u64, SystemTime, Document)> }
impl PreviewRenderer {
    pub fn cached_pages(&self,path:&Path)->Option<u32>{self.current.as_ref().filter(|(p,_,_,_)|p==path).map(|(_,_,_,document)|document.pages)}
    pub fn render(&mut self, path: &Path, page: u32, max_side: u32) -> Res<(image::DynamicImage, u32)> {
        let meta = std::fs::metadata(path).map_err(err)?;
        let modified = meta.modified().map_err(err)?;
        if self.current.as_ref().is_none_or(|(p, size, time, _)| p != path || *size != meta.len() || *time != modified) {
            self.current = None;
            let document = Document::open(path, &AtomicBool::new(false))?;
            self.current = Some((path.into(), meta.len(), modified, document));
        }
        let document = &self.current.as_ref().unwrap().3;
        let bytes = document.render(page, max_side, &AtomicBool::new(false))?;
        Ok((image::load_from_memory(&bytes).map_err(err)?, document.pages))
    }
}
