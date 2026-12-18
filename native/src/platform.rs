use crate::util::{Res, err};
use std::{
    fs::{File, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, process::CommandExt},
    path::Path,
    process::{Child, Command},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::{Com::*, JobObjects::*, Threading::CREATE_NO_WINDOW},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, PWSTR},
};
fn wide(p: &std::ffi::OsStr) -> Vec<u16> {
    p.encode_wide().chain(Some(0)).collect()
}
pub fn replace(from: &Path, to: &Path) -> Res<()> {
    unsafe {
        MoveFileExW(
            PCWSTR(wide(from.as_os_str()).as_ptr()),
            PCWSTR(wide(to.as_os_str()).as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(err)
    }
}
/// Publish a completed download without replacing a file created in the meantime.
pub fn publish_download(from:&Path,to:&Path)->Res<()> {
    unsafe { MoveFileExW(PCWSTR(wide(from.as_os_str()).as_ptr()),PCWSTR(wide(to.as_os_str()).as_ptr()),MOVEFILE_WRITE_THROUGH).map_err(err) }
}
pub fn lock(p: &Path) -> Res<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(p)
        .map_err(|e| format!("This native library is already open, or is not writable: {e}"))
}
pub fn hidden(c: &mut Command) {
    c.creation_flags(CREATE_NO_WINDOW.0);
}
/// Protect only the server's private account directory/files, never library sources.
pub fn private_acl(path:&Path)->Res<()>{
    use std::ffi::c_void;
    #[link(name="advapi32")]unsafe extern "system"{
        fn OpenProcessToken(process:*mut c_void,access:u32,token:*mut *mut c_void)->i32;
        fn GetTokenInformation(token:*mut c_void,class:u32,data:*mut c_void,length:u32,needed:*mut u32)->i32;
        fn ConvertSidToStringSidW(sid:*const c_void,text:*mut *mut u16)->i32;
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text:*const u16,revision:u32,descriptor:*mut *mut c_void,size:*mut u32)->i32;
        fn SetFileSecurityW(path:*const u16,information:u32,descriptor:*const c_void)->i32;
    }
    #[link(name="kernel32")]unsafe extern "system"{fn GetCurrentProcess()->*mut c_void;fn LocalFree(memory:*mut c_void)->*mut c_void;}
    unsafe{
        let mut token=std::ptr::null_mut();if OpenProcessToken(GetCurrentProcess(),8,&mut token)==0{return Err("Cannot protect the account store".into());}
        let mut needed=0;GetTokenInformation(token,1,std::ptr::null_mut(),0,&mut needed);
        let mut data=vec![0usize;(needed as usize).div_ceil(std::mem::size_of::<usize>())];
        let ok=GetTokenInformation(token,1,data.as_mut_ptr().cast(),needed,&mut needed);let _=CloseHandle(HANDLE(token));
        if ok==0||data.is_empty(){return Err("Cannot identify the account-store owner".into());}
        let mut sid_text=std::ptr::null_mut();if ConvertSidToStringSidW(data[0] as *const c_void,&mut sid_text)==0{return Err("Cannot identify the account-store owner".into());}
        let mut length=0;while *sid_text.add(length)!=0{length+=1;}let sid=String::from_utf16_lossy(std::slice::from_raw_parts(sid_text,length));LocalFree(sid_text.cast());
        let sddl=wide(std::ffi::OsStr::new(&format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)")));let mut descriptor=std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(),1,&mut descriptor,std::ptr::null_mut())==0{return Err("Cannot protect the account store".into());}
        let ok=SetFileSecurityW(wide(path.as_os_str()).as_ptr(),0x80000004,descriptor);LocalFree(descriptor);
        if ok==0{return Err("Account storage must support private Windows permissions".into());}Ok(())
    }
}
/// Keep the source open without write/delete sharing during public access checks.
pub fn locked_source(path:&Path)->Res<(File,std::path::PathBuf)>{
    use std::os::windows::io::AsRawHandle;
    let file=OpenOptions::new().read(true).share_mode(1).open(path).map_err(err)?;
    let mut buffer=vec![0u16;32768];
    let length=unsafe{windows::Win32::Storage::FileSystem::GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()),&mut buffer,windows::Win32::Storage::FileSystem::FILE_NAME_NORMALIZED)};
    if length==0||length as usize>=buffer.len(){return Err("Cannot verify the opened source location".into());}
    let final_path=std::path::PathBuf::from(String::from_utf16(&buffer[..length as usize]).map_err(err)?);Ok((file,final_path))
}
pub struct OwnedJob(HANDLE);
unsafe impl Send for OwnedJob {}
impl OwnedJob {
    pub fn attach(child: &Child) -> Res<Self> {
        Self::attach_with_memory(child,None)
    }
    pub fn attach_with_memory(child:&Child,bytes:Option<usize>)->Res<Self>{
        use std::os::windows::io::AsRawHandle;
        unsafe {
            let h = CreateJobObjectW(None, None).map_err(err)?;
            let job = Self(h);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if let Some(bytes)=bytes{info.BasicLimitInformation.LimitFlags|=JOB_OBJECT_LIMIT_PROCESS_MEMORY;info.ProcessMemoryLimit=bytes;}
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            )
            .map_err(err)?;
            AssignProcessToJobObject(h, HANDLE(child.as_raw_handle())).map_err(err)?;
            Ok(job)
        }
    }
}
impl Drop for OwnedJob {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
pub fn choose(folder: bool) -> Option<std::path::PathBuf> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = (|| -> windows::core::Result<_> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut flags = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
            if folder {
                flags |= FOS_PICKFOLDERS;
            } else {
                flags |= FOS_FILEMUSTEXIST;
            }
            dialog.SetOptions(flags)?;
            dialog.Show(None)?;
            let item = dialog.GetResult()?;
            let value: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = value.to_string()?;
            CoTaskMemFree(Some(value.0 as _));
            Ok(std::path::PathBuf::from(path))
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        result.ok()
    }
}
pub fn reveal(p: &Path, select: bool) {
    let target = if select {
        std::path::PathBuf::from("explorer.exe")
    } else {
        p.to_owned()
    };
    let args = if select {
        format!("/select,\"{}\"", p.display())
    } else {
        String::new()
    };
    unsafe {
        let _ = ShellExecuteW(
            None,
            windows::core::w!("open"),
            PCWSTR(wide(target.as_os_str()).as_ptr()),
            PCWSTR(wide(std::ffi::OsStr::new(&args)).as_ptr()),
            None,
            SW_SHOWNORMAL,
        );
    }
}
pub fn message(s: &str) {
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(wide(std::ffi::OsStr::new(s)).as_ptr()),
            windows::core::w!("Refseek Desktop"),
            MB_OK | MB_ICONERROR,
        );
    }
}
