//! Lazy native text-only fallback. Calls are serialized as required by PDFium.
//! Page images still use Windows.Data.Pdf, preserving the frozen image channel.
use crate::util::*;
use std::{ffi::{c_char, c_int, c_void}, os::windows::ffi::OsStrExt,
    path::{Path,PathBuf}, sync::{Mutex,OnceLock,TryLockError,atomic::{AtomicBool,Ordering}},
    time::Duration};
use windows::{core::{PCSTR,PCWSTR}, Win32::System::LibraryLoader::{LoadLibraryExW,GetProcAddress,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,LOAD_LIBRARY_SEARCH_DEFAULT_DIRS}};

const MAX_TEXT:usize=20*1024*1024;
static ASSETS:OnceLock<PathBuf>=OnceLock::new();
static API:OnceLock<Mutex<Res<Bindings>>>=OnceLock::new();
pub fn configure(assets:&Path) { let _=ASSETS.set(assets.into()); }
type Handle=*mut c_void;
type Close=unsafe extern "system" fn(Handle);
struct Scoped { value:Handle, close:Close }
impl Drop for Scoped {fn drop(&mut self){unsafe{(self.close)(self.value)}}}
struct Bindings {
    // Keep the DLL initialized and loaded for the process lifetime. All handles
    // are released while the mutex is still held; no pointer crosses a thread.
    _module:usize,
    load:unsafe extern "system" fn(*const c_void,usize,*const c_char)->Handle,
    close_document:Close,
    count_pages:unsafe extern "system" fn(Handle)->c_int,
    load_page:unsafe extern "system" fn(Handle,c_int)->Handle,
    close_page:Close,
    load_text:unsafe extern "system" fn(Handle)->Handle,
    close_text:Close,
    count_chars:unsafe extern "system" fn(Handle)->c_int,
    unicode:unsafe extern "system" fn(Handle,c_int)->u32,
    error:unsafe extern "system" fn()->u32,
}
impl Bindings {
    fn open()->Res<Self> {
        let assets=ASSETS.get().ok_or("Native PDF text assets are not initialized")?;
        let pin:serde_json::Value=serde_json::from_str(include_str!("../resources/pdf-text-runtime.json")).map_err(err)?;
        let path=canonical(&assets.join(pin["file"].as_str().ok_or("Missing PDF text runtime path")?))?;
        if file_hash(&path)?!=pin["sha256"].as_str().unwrap_or("") {return Err("Native PDF text runtime hash mismatch".into());}
        let wide=path.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
        let module=unsafe{LoadLibraryExW(PCWSTR(wide.as_ptr()),None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_DEFAULT_DIRS).map_err(err)?};
        macro_rules! symbol {($name:literal,$ty:ty)=>{{
            let function=unsafe{GetProcAddress(module,PCSTR(concat!($name,"\0").as_ptr()))}
                .ok_or(concat!("Missing PDFium symbol: ",$name))?;
            unsafe{std::mem::transmute::<unsafe extern "system" fn()->isize,$ty>(function)}
        }}}
        let init=symbol!("FPDF_InitLibrary",unsafe extern "system" fn());
        let api=Self{
            _module:module.0 as usize,
            load:symbol!("FPDF_LoadMemDocument64",unsafe extern "system" fn(*const c_void,usize,*const c_char)->Handle),
            close_document:symbol!("FPDF_CloseDocument",Close),
            count_pages:symbol!("FPDF_GetPageCount",unsafe extern "system" fn(Handle)->c_int),
            load_page:symbol!("FPDF_LoadPage",unsafe extern "system" fn(Handle,c_int)->Handle),
            close_page:symbol!("FPDF_ClosePage",Close),
            load_text:symbol!("FPDFText_LoadPage",unsafe extern "system" fn(Handle)->Handle),
            close_text:symbol!("FPDFText_ClosePage",Close),
            count_chars:symbol!("FPDFText_CountChars",unsafe extern "system" fn(Handle)->c_int),
            unicode:symbol!("FPDFText_GetUnicode",unsafe extern "system" fn(Handle,c_int)->u32),
            error:symbol!("FPDF_GetLastError",unsafe extern "system" fn()->u32),
        };
        unsafe{init();}
        Ok(api)
    }
    fn handle(&self,value:Handle,close:Close,what:&str)->Res<Scoped> {
        if value.is_null(){return Err(format!("Native PDF text {what} failed ({})",unsafe{(self.error)()}));}
        Ok(Scoped{value,close})
    }
}
pub fn pages(path:&Path,expected:Option<u32>,cancel:&AtomicBool)->Res<Vec<String>> {
    let mutex=API.get_or_init(||Mutex::new(Bindings::open()));
    let guard=loop {
        if cancel.load(Ordering::Relaxed){return Err("PDF text extraction cancelled".into());}
        match mutex.try_lock(){
            Ok(guard)=>break guard,
            Err(TryLockError::WouldBlock)=>std::thread::sleep(Duration::from_millis(20)),
            Err(TryLockError::Poisoned(_))=>return Err("Native PDF text reader stopped".into()),
        }
    };
    let api=guard.as_ref().map_err(Clone::clone)?;
    let bytes=crate::pdf::source_bytes(path)?;
    let document=api.handle(unsafe{(api.load)(bytes.as_ptr().cast(),bytes.len(),std::ptr::null())},api.close_document,"open")?;
    let count=unsafe{(api.count_pages)(document.value)};
    if count<=0 || expected.is_some_and(|n|n!=count as u32){return Err("Native PDF text page counts disagree; previous vectors retained".into());}
    let mut pages=Vec::with_capacity(count as usize);
    let mut size=0;
    for number in 0..count {
        if cancel.load(Ordering::Relaxed){return Err("PDF text extraction cancelled".into());}
        let page=api.handle(unsafe{(api.load_page)(document.value,number)},api.close_page,"page load")?;
        let text=api.handle(unsafe{(api.load_text)(page.value)},api.close_text,"text load")?;
        let chars=unsafe{(api.count_chars)(text.value)};
        if chars<0 || chars as usize>MAX_TEXT {return Err("Invalid or oversized PDF text page".into());}
        let mut value=String::new();
        for i in 0..chars {
            if i%256==0 && cancel.load(Ordering::Relaxed){return Err("PDF text extraction cancelled".into());}
            if let Some(character)=char::from_u32(unsafe{(api.unicode)(text.value,i)}).filter(|&c|c!='\0') {value.push(character);}
            if size+value.len()>MAX_TEXT {return Err("PDF text exceeds 20 MiB; previous vectors retained".into());}
        }
        size+=value.len();pages.push(value);
    }
    Ok(pages)
}
