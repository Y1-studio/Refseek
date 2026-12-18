//! Explicit DEV diagnostics use generated colour bars and the Windows codec.
use crate::util::*;
use std::path::Path;
pub fn fixture(path:&Path)->Res<()> {
    if !path.components().any(|p|p.as_os_str()=="verification")||path.exists(){return Err("Use a new file under DEV verification".into());}
    std::fs::create_dir_all(path.parent().ok_or("Missing fixture directory")?).map_err(err)?;
    unsafe{
        use windows::{core::PCWSTR,Win32::{Media::MediaFoundation::*,System::Com::*}};
        CoInitializeEx(None,COINIT_MULTITHREADED).ok().map_err(err)?;MFStartup(MF_VERSION,MFSTARTUP_FULL).map_err(err)?;
        let result=(||->windows::core::Result<()>{let wide=path.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect::<Vec<_>>();let writer=MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()),None,None)?;
            let output=MFCreateMediaType()?;output.SetGUID(&MF_MT_MAJOR_TYPE,&MFMediaType_Video)?;output.SetGUID(&MF_MT_SUBTYPE,&MFVideoFormat_H264)?;output.SetUINT32(&MF_MT_AVG_BITRATE,800000)?;output.SetUINT32(&MF_MT_INTERLACE_MODE,MFVideoInterlace_Progressive.0 as u32)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE,(320u64<<32)|180)?;output.SetUINT64(&MF_MT_FRAME_RATE,(30u64<<32)|1)?;output.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO,(1u64<<32)|1)?;
            let stream=writer.AddStream(&output)?;let input=MFCreateMediaType()?;input.SetGUID(&MF_MT_MAJOR_TYPE,&MFMediaType_Video)?;input.SetGUID(&MF_MT_SUBTYPE,&MFVideoFormat_RGB32)?;input.SetUINT32(&MF_MT_INTERLACE_MODE,MFVideoInterlace_Progressive.0 as u32)?;input.SetUINT64(&MF_MT_FRAME_SIZE,(320u64<<32)|180)?;input.SetUINT64(&MF_MT_FRAME_RATE,(30u64<<32)|1)?;input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO,(1u64<<32)|1)?;writer.SetInputMediaType(stream,&input,None)?;writer.BeginWriting()?;
            for frame in 0..240{let buffer=MFCreateMemoryBuffer(320*180*4)?;let mut data=std::ptr::null_mut();buffer.Lock(&mut data,None,None)?;let pixels=std::slice::from_raw_parts_mut(data,(320*180*4)as usize);let colors=[[220,85,30],[255,175,25],[80,180,245],[135,105,205]];for(y,row)in pixels.chunks_exact_mut(320*4).enumerate(){for(x,p)in row.chunks_exact_mut(4).enumerate(){let c=colors[(x/80+frame/60)%4];p.copy_from_slice(&[c[2],c[1],c[0],255]);if y>70&&y<110&&x>frame%280&&x<frame%280+40{p.copy_from_slice(&[255,255,255,255]);}}}buffer.Unlock()?;buffer.SetCurrentLength(320*180*4)?;let sample=MFCreateSample()?;sample.AddBuffer(&buffer)?;sample.SetSampleTime(frame as i64*10_000_000/30)?;sample.SetSampleDuration(10_000_000/30)?;writer.WriteSample(stream,&sample)?;}writer.Finalize()?;Ok(())})();let _=MFShutdown();CoUninitialize();result.map_err(err)
    }
}
pub fn playback(path:&Path,report:&Path)->Res<serde_json::Value>{
    if !path.components().any(|p|p.as_os_str()=="verification")||!report.components().any(|p|p.as_os_str()=="verification"){return Err("Use isolated DEV verification files".into());}
    use crate::native_media::{Player,Command};use std::{time::{Duration,Instant},thread};
    use windows::{core::w,Win32::{UI::WindowsAndMessaging::*,System::LibraryLoader::GetModuleHandleW}};
    let path=canonical(path)?;let meta=std::fs::metadata(&path).map_err(err)?;let item=crate::media::Item{path:path.clone(),size:meta.len(),modified:meta.modified().map_err(err)?.duration_since(std::time::UNIX_EPOCH).map_err(err)?.as_nanos(),kind:"video".into()};
    unsafe{let window=CreateWindowExW(WS_EX_APPWINDOW,w!("STATIC"),w!("Refseek DEV playback diagnostic"),WS_OVERLAPPEDWINDOW|WS_VISIBLE,80,80,700,460,None,None,Some(GetModuleHandleW(None).map_err(err)?.into()),None).map_err(err)?;
        let result=(||->Res<serde_json::Value>{let progress=report.with_extension("progress.json");let player=Player::new(window.0 as usize)?;player.send(Command::Open(display_path(&path),progress.clone(),"diagnostic".into(),Some(item.clone()),false));player.send(Command::Volume(0.));
            let wait=|test:&dyn Fn(&crate::native_media::Status)->bool|->Res<crate::native_media::Status>{let deadline=Instant::now()+Duration::from_secs(25);loop{let mut msg=MSG::default();while PeekMessageW(&mut msg,None,0,0,PM_REMOVE).as_bool(){let _=TranslateMessage(&msg);DispatchMessageW(&msg);}let status=player.status.lock().map_err(err)?.clone();if let Some(e)=&status.error{return Err(e.clone());}if test(&status){return Ok(status);}if Instant::now()>deadline{return Err("Native playback diagnostic timed out".into());}thread::sleep(Duration::from_millis(30));}};
            let loaded=wait(&|s|s.duration>0. && s.paused)?;
            if loaded.time >= 0.1 { return Err("Native video did not load at the beginning".into()); }
            player.place([8,8,660,370]);
            player.send(Command::Play);
            let played=wait(&|s|s.time>0.3 && !s.paused)?;
            player.send(Command::BeginScrub);
            player.send(Command::Scrub(loaded.duration*0.35));
            let _=wait(&|s|s.paused && s.seek_target.is_none() && (s.time-loaded.duration*0.35).abs()<0.15)?;
            player.send(Command::Scrub(loaded.duration*0.45));
            player.send(Command::EndScrub(loaded.duration*0.5));
            let seeked=wait(&|s|!s.paused && s.time>=loaded.duration*0.5 && s.seek_target.is_none())?;
            player.send(Command::Pause);
            let _=wait(&|s|s.paused)?;
            player.send(Command::BeginScrub);
            player.send(Command::Scrub(loaded.duration*0.55));
            player.send(Command::EndScrub(loaded.duration*0.6));
            let fine=wait(&|s|s.paused && s.seek_target.is_none() && (s.time-loaded.duration*0.6).abs()<0.15)?;
            player.send(Command::Rate(1.5));
            player.send(Command::Pause);
            thread::sleep(Duration::from_millis(200));
            drop(player);
            let resumed=Player::new(window.0 as usize)?;resumed.send(Command::Open(display_path(&path),progress,"diagnostic".into(),Some(item),true));let deadline=Instant::now()+Duration::from_secs(20);let restored=loop{let mut msg=MSG::default();while PeekMessageW(&mut msg,None,0,0,PM_REMOVE).as_bool(){let _=TranslateMessage(&msg);DispatchMessageW(&msg);}let s=resumed.status.lock().map_err(err)?.clone();if let Some(e)=s.error{return Err(e);}if s.time>1.{break s.time;}if Instant::now()>deadline{return Err("Native resume was not restored".into());}thread::sleep(Duration::from_millis(30));};drop(resumed);
            Ok(serde_json::json!({"passed":true,"duration":loaded.duration,"played_to":played.time,"seeked_to":seeked.time,"resumed_to":restored,"paused_scrub_to":fine.time,"backend":"Windows Media Engine","fixture":path,"volume_and_rate_set":true}))
        })();let _=DestroyWindow(window);if let Ok(value)=&result{save_json(report,value)?;}result
    }
}
