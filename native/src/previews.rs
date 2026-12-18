//! Bounded, proportional small previews, shared by native UI and its library API.
use crate::util::*;
use image::{DynamicImage, GenericImageView};
use std::{path::{Path,PathBuf},sync::{Arc,Mutex,OnceLock,mpsc},collections::{HashMap,VecDeque}};
pub const THUMB_SIDE:u32=500;
pub const LARGE_SIDE:u32=500;
pub const STRIP_SIDE:u32=112;
pub const PDF_READING_SIDE: u32 = 1200;
pub const PDF_LOSSLESS_SIDE: u32 = 2048;
pub const STRIP_JPEG_QUALITY:u8=40;
pub const PREVIEW_JPEG_QUALITY:u8=65;
const PDF_READING_JPEG_QUALITY: u8 = 85;
const DISK_CACHE_MAX_BYTES: u64 = 1024 * 1024 * 1024;
const DISK_CACHE_TRIM_BYTES: u64 = 896 * 1024 * 1024;
const DISK_CACHE_MAX_FILES: usize = 10_000;
const DISK_CACHE_TRIM_FILES: usize = 9_000;

fn bounded_side(page: Option<u32>, side: u32) -> u32 {
    match (page, side) {
        (Some(_), PDF_READING_SIDE | PDF_LOSSLESS_SIDE) => side,
        _ => side.clamp(1, THUMB_SIDE),
    }
}

pub fn load(path:&Path,page:Option<u32>,side:u32,cache:&Path)->Res<image::DynamicImage>{
    load_with_renderer(path,page,side,cache,&mut crate::pdf::PreviewRenderer::default())
}
pub fn load_with_renderer(path:&Path,page:Option<u32>,side:u32,cache:&Path,renderer:&mut crate::pdf::PreviewRenderer)->Res<image::DynamicImage>{
    load_preview(path, page, side, cache, renderer).map(|(image, _)| image)
}

fn blank_pdf_image(image: &DynamicImage) -> bool {
    match image {
        DynamicImage::ImageRgb8(rgb) => rgb.as_raw().iter().all(|&channel| channel == 255),
        DynamicImage::ImageRgba8(rgba) => rgba.as_raw().chunks_exact(4).all(|pixel| {
            pixel[3] == 0 || pixel[..3] == [255; 3]
        }),
        _ => image.pixels().all(|(_, _, pixel)| pixel[3] == 0 || pixel.0[..3] == [255; 3]),
    }
}

fn load_preview(path:&Path,page:Option<u32>,side:u32,cache:&Path,renderer:&mut crate::pdf::PreviewRenderer)->Res<(DynamicImage,bool)>{
    let side = bounded_side(page, side);
    let meta=std::fs::metadata(path).map_err(err)?;
    let modified=meta.modified().map_err(err)?.duration_since(std::time::UNIX_EPOCH).map_err(err)?.as_nanos();
    let id=hash(format!("{}:{}:{modified}:{page:?}:{side}:v2",path.display(),meta.len()).as_bytes());
    let target=cache.join(format!("{id}.png"));
    let transient=path.components().any(|c|c.as_os_str()=="paste-cache");
    if !transient && let Ok(image) = image::open(&target)
        && (page.is_none() || !blank_pdf_image(&image)) {
        return Ok((image, true));
    }
    let image = if let Some(page) = page {
        let (first, _) = renderer.render(path, page, side)?;
        if blank_pdf_image(&first) {
            // WinRT can return a valid white bitmap for a page with artwork.
            // Reopen the source to discard its renderer state and vary the raster size.
            *renderer = crate::pdf::PreviewRenderer::default();
            renderer.render(path, page, (side * 2).clamp(1024, 3200))?.0
        } else {
            first
        }
    } else {
        crate::rpc::decoded(path)?
    };
    let image=if image.width()>side||image.height()>side{
        // The existing SIMD Lanczos implementation preserves RGB8 pixels.
        // Alpha/high-bit-depth inputs keep image-rs' original full-color path.
        if matches!(&image,image::DynamicImage::ImageRgb8(_)){
            crate::fast_resize::resize(&image,side,true).map(image::DynamicImage::ImageRgb8)
                .unwrap_or_else(||image.resize(side,side,image::imageops::FilterType::Lanczos3))
        }else{image.resize(side,side,image::imageops::FilterType::Lanczos3)}
    }else{image};
    let cacheable = page.is_none() || !blank_pdf_image(&image);
    if side<=THUMB_SIDE && !transient && cacheable {
        // Cache I/O and directory maintenance never hold up a visible preview.
        let _=writer().try_send(CacheWrite::Image(cache.into(),target,image.clone()));
    }
    Ok((image, cacheable))
}
enum CacheWrite{Image(PathBuf,PathBuf,image::DynamicImage),Flush(mpsc::Sender<()>)}
fn writer()->&'static mpsc::SyncSender<CacheWrite>{
    static WRITER:OnceLock<mpsc::SyncSender<CacheWrite>>=OnceLock::new();WRITER.get_or_init(||{
        let(tx,rx)=mpsc::sync_channel::<CacheWrite>(16);std::thread::spawn(move||{let mut counts=HashMap::<PathBuf,usize>::new();
            while let Ok(job)=rx.recv(){match job{
                CacheWrite::Flush(done)=>{let _=done.send(());},
                CacheWrite::Image(cache,target,image)=>{if std::fs::create_dir_all(&cache).is_err(){continue;}let temp=cache.join(format!("{}-{}.tmp",target.file_stem().unwrap().to_string_lossy(),stamp()));
                    if image.save_with_format(&temp,image::ImageFormat::Png).is_ok(){let _=std::fs::rename(&temp,&target);}let _=std::fs::remove_file(&temp);
                    let count=counts.entry(cache.clone()).or_default();*count+=1;if *count==1||*count%8==0{prune(&cache);}
                }
            }}
        });tx
    })
}
/// Diagnostic synchronization only; normal preview loading never waits for cache writes.
pub fn flush_cache()->Res<()>{let(tx,rx)=mpsc::channel();writer().send(CacheWrite::Flush(tx)).map_err(err)?;rx.recv_timeout(std::time::Duration::from_secs(60)).map_err(err)}
/// Reuse already encoded immutable preview bytes, after the API validates source/grants.
pub fn png(path:&Path,page:Option<u32>,side:u32,cache:&Path)->Res<Vec<u8>>{
    png_with_renderer(path,page,side,cache,&mut crate::pdf::PreviewRenderer::default())
}
pub fn png_with_renderer(path:&Path,page:Option<u32>,side:u32,cache:&Path,renderer:&mut crate::pdf::PreviewRenderer)->Res<Vec<u8>>{
    encoded_with_renderer(path,page,side,cache,renderer,false).map(|preview| preview.bytes)
}
pub fn wire(path:&Path,page:Option<u32>,side:u32,cache:&Path)->Res<Vec<u8>>{
    wire_with_renderer(path,page,side,cache,&mut crate::pdf::PreviewRenderer::default()).map(|preview| preview.bytes)
}
pub(crate) struct EncodedPreview {
    pub bytes: Vec<u8>,
    pub cacheable: bool,
}
pub(crate) fn wire_with_renderer(path:&Path,page:Option<u32>,side:u32,cache:&Path,renderer:&mut crate::pdf::PreviewRenderer)->Res<EncodedPreview>{
    encoded_with_renderer(path,page,side,cache,renderer,true)
}
pub fn content_type(bytes:&[u8])->&'static str{if bytes.starts_with(&[255,216,255]){"image/jpeg"}else{"image/png"}}
fn encoded_with_renderer(path:&Path,page:Option<u32>,side:u32,cache:&Path,renderer:&mut crate::pdf::PreviewRenderer,lossy:bool)->Res<EncodedPreview>{
    type Entries=VecDeque<(String,Arc<Vec<u8>>)>;static ENCODED:OnceLock<Mutex<Entries>>=OnceLock::new();
    let entries=ENCODED.get_or_init(||Mutex::new(VecDeque::new()));let meta=std::fs::metadata(path).map_err(err)?;
    let side = bounded_side(page, side);
    let lossy = lossy && side != PDF_LOSSLESS_SIDE;
    let quality = match side {
        PDF_READING_SIDE => PDF_READING_JPEG_QUALITY,
        1..=STRIP_SIDE => STRIP_JPEG_QUALITY,
        _ => PREVIEW_JPEG_QUALITY,
    };
    let id=format!("{}:{}:{:?}:{page:?}:{side}:{lossy}:q{quality}",path.display(),meta.len(),meta.modified().map_err(err)?);
    if let Ok(mut rows)=entries.lock(){if let Some(at)=rows.iter().position(|(key,_)|key==&id){let row=rows.remove(at).unwrap();let bytes=row.1.clone();rows.push_back(row);return Ok(EncodedPreview{bytes:(*bytes).clone(),cacheable:true});}}
    let (image, cacheable) = load_preview(path, page, side, cache, renderer)?;
    let mut output=std::io::Cursor::new(Vec::new());
    let transparent=lossy&&image.color().has_alpha()&&image.to_rgba8().pixels().any(|p|p.0[3]!=255);
    // Send a page that still looks blank losslessly. Browser clients also treat
    // these PNG page previews as transient rather than memoizing them.
    if lossy&&!transparent&&cacheable{image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output,quality).encode_image(&image.to_rgb8()).map_err(err)?;}
    else{image.write_to(&mut output,image::ImageFormat::Png).map_err(err)?;}
    let bytes=output.into_inner();
    if cacheable&&bytes.len()<=16*1024*1024{if let Ok(mut rows)=entries.lock(){let mut size=rows.iter().map(|(_,b)|b.len()).sum::<usize>();while rows.len()>=16||size+bytes.len()>32*1024*1024{if let Some((_,old))=rows.pop_front(){size-=old.len();}else{break;}}rows.push_back((id,Arc::new(bytes.clone())));}}
    Ok(EncodedPreview { bytes, cacheable })
}
fn prune(cache:&Path){
    use std::os::windows::fs::MetadataExt;
    let Ok(entries)=std::fs::read_dir(cache)else{return;};
    let mut files=entries.flatten().filter_map(|e|{
        let p=e.path();let name=p.file_stem()?.to_str()?;
        if p.extension()?.to_str()? != "png"||name.len()!=64||!name.bytes().all(|b|b.is_ascii_hexdigit()){return None;}
        let m=std::fs::symlink_metadata(&p).ok()?;
        if !m.is_file()||m.file_attributes()&0x400!=0{return None;}
        Some((m.modified().ok()?,m.len(),p))
    }).collect::<Vec<_>>();
    let mut size=files.iter().map(|f|f.1).sum::<u64>();
    if size <= DISK_CACHE_MAX_BYTES && files.len() <= DISK_CACHE_MAX_FILES {
        return;
    }
    files.sort_by_key(|f|f.0);let mut count=files.len();
    for (_,bytes,path) in files {if size <= DISK_CACHE_TRIM_BYTES && count <= DISK_CACHE_TRIM_FILES {break;}
        if std::fs::remove_file(path).is_ok(){size=size.saturating_sub(bytes);count-=1;}}
}
