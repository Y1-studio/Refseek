//! Windows image clipboard and disposable session attachments. No conversation image copies.
use crate::util::*;
use std::{path::{Path,PathBuf},ffi::c_void};
#[link(name="user32")]
unsafe extern "system" {
    fn OpenClipboard(window:*mut c_void)->i32;
    fn CloseClipboard()->i32;
    fn GetClipboardData(format:u32)->*mut c_void;
    fn RegisterClipboardFormatW(name:*const u16)->u32;
}
#[link(name="kernel32")]
unsafe extern "system" {
    fn GlobalLock(handle:*mut c_void)->*mut u8;
    fn GlobalUnlock(handle:*mut c_void)->i32;
    fn GlobalSize(handle:*mut c_void)->usize;
}
struct Clipboard;
impl Drop for Clipboard {fn drop(&mut self){unsafe{CloseClipboard();}}}
pub fn clipboard_image()->Res<image::DynamicImage>{unsafe {
    if OpenClipboard(std::ptr::null_mut())==0{return Err("Clipboard is busy; try again".into());}
    let _clipboard=Clipboard;
    let png:Vec<u16>="PNG".encode_utf16().chain(Some(0)).collect();
    for format in [RegisterClipboardFormatW(png.as_ptr()),17,8] {
        let handle=GetClipboardData(format);if handle.is_null(){continue;}
        let size=GlobalSize(handle);if size==0||size>64*1024*1024{continue;}
        let ptr=GlobalLock(handle);if ptr.is_null(){continue;}
        let mut bytes=std::slice::from_raw_parts(ptr,size).to_vec();GlobalUnlock(handle);
        if format==8||format==17 {
            if bytes.len()<40{continue;}
            let header=u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
            let bpp=u16::from_le_bytes(bytes[14..16].try_into().unwrap());
            let compression=u32::from_le_bytes(bytes[16..20].try_into().unwrap());
            let used=u32::from_le_bytes(bytes[32..36].try_into().unwrap()) as usize;
            let colors=if used>0 {used}else if bpp<=8 {1usize<<bpp}else{0};
            let masks=if header==40&&compression==3{12}else{0};
            let offset=14+header+masks+colors*4;
            if offset>bytes.len()+14{continue;}
            let mut bmp=b"BM".to_vec();bmp.extend_from_slice(&((bytes.len()+14) as u32).to_le_bytes());
            bmp.extend_from_slice(&[0;4]);bmp.extend_from_slice(&(offset as u32).to_le_bytes());bmp.append(&mut bytes);bytes=bmp;
        }
        let mut reader=image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(err)?;
        let mut limits=image::Limits::default();limits.max_alloc=Some(256*1024*1024);reader.limits(limits);
        if let Ok(image)=reader.decode(){return Ok(image);}
    }
    Err("The clipboard contains no supported image. Text paste remains available in text fields.".into())
}}
pub struct Cache {pub session:String,dir:PathBuf}
fn plain(path:&Path)->bool {std::fs::symlink_metadata(path).is_ok_and(|m|!m.file_type().is_symlink()&&{use std::os::windows::fs::MetadataExt;m.file_attributes()&0x400==0})}
fn clean(dir:&Path){
    if !plain(dir)||!dir.join("refseek-paste-session").is_file(){return;}
    if let Ok(entries)=std::fs::read_dir(dir){for entry in entries.flatten(){let path=entry.path();
        if plain(&path)&&path.is_file()&&(path.extension().is_some_and(|x|x=="png")||path.file_name().is_some_and(|x|x=="refseek-paste-session")){let _=std::fs::remove_file(path);}
    }}
    let _=std::fs::remove_dir(dir);
}
impl Cache {
    pub fn new(home:&Path)->Res<Self>{
        let root=home.join("paste-cache");std::fs::create_dir_all(&root).map_err(err)?;
        // The app's instance lock is held before this cache is opened.
        if let Ok(entries)=std::fs::read_dir(&root){for e in entries.flatten(){if e.file_name().to_string_lossy().starts_with("native-"){clean(&e.path());}}}
        let session=format!("native-{}-{}",std::process::id(),stamp());let dir=root.join(&session);
        std::fs::create_dir(&dir).map_err(err)?;std::fs::write(dir.join("refseek-paste-session"),b"Refseek disposable images").map_err(err)?;
        Ok(Self{session,dir})
    }
    pub fn save(&self,image:&image::DynamicImage)->Res<PathBuf>{
        let bytes=std::fs::read_dir(&self.dir).map_err(err)?.flatten().filter_map(|e|e.metadata().ok()).map(|m|m.len()).sum::<u64>();
        if bytes>256*1024*1024{return Err("This session's pasted photos reached 256 MiB. Remove attachments or restart to clear them.".into());}
        let path=self.dir.join(format!("{}.png",stamp()));image.save(&path).map_err(err)?;Ok(path)
    }
}
impl Drop for Cache {fn drop(&mut self){clean(&self.dir);}}
