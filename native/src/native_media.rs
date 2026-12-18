//! Windows Media Engine owns playback on its own COM/message-pump thread.
use crate::util::*;
use std::{collections::BTreeMap,path::PathBuf,sync::{Arc,Mutex,mpsc,atomic::{AtomicUsize, Ordering}},thread,time::{Duration,Instant}};
use windows::{core::{Interface,implement,w,BSTR},Win32::{Foundation::*,Media::MediaFoundation::*,System::{Com::*,LibraryLoader::GetModuleHandleW},UI::WindowsAndMessaging::*}};
#[derive(Clone,Default,serde::Serialize)]
pub struct Status {pub time:f64,pub duration:f64,pub paused:bool,pub ended:bool,pub error:Option<String>,pub seek_target:Option<f64>,pub seek_failed:bool}
#[derive(Clone,serde::Serialize,serde::Deserialize)]
struct Progress {time:f64,duration:f64,saved:u128}
pub enum Command {
    Open(String,PathBuf,String,Option<crate::media::Item>,bool),Play,Pause,Seek(f64),
    BeginScrub,Scrub(f64),EndScrub(f64),CancelScrub,RetrySeek,
    Volume(f64),Rate(f64),Resize(i32,i32),Stop,
}
pub struct Player {window:Arc<AtomicUsize>,tx:mpsc::Sender<Command>,pub status:Arc<Mutex<Status>>}
#[implement(IMFMediaEngineNotify)]
struct Notify {events:mpsc::Sender<u32>}
impl IMFMediaEngineNotify_Impl for Notify_Impl {fn EventNotify(&self,event:u32,_param1:usize,_param2:u32)->windows::core::Result<()>{if [MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32,MF_MEDIA_ENGINE_EVENT_ENDED.0 as u32,MF_MEDIA_ENGINE_EVENT_SEEKED.0 as u32].contains(&event){let _=self.events.send(event);}Ok(())}}
fn save(engine:&IMFMediaEngine,path:&PathBuf,key:&str){
    static WRITER:Mutex<()>=Mutex::new(());
    let(time,duration)=unsafe{(engine.GetCurrentTime(),engine.GetDuration())};
    if !time.is_finite()||!duration.is_finite()||duration<=0.{return;}
    let Ok(_writer)=WRITER.lock() else{return};
    let mut progress:BTreeMap<String,Progress>=match read_json(path){
        Ok(map)=>map,Err(_) if !path.exists()=>BTreeMap::new(),Err(_)=>return
    };
    let time=if time>=duration-2.{0.}else{time};
    if progress.get(key).is_some_and(|p|p.time==time && p.duration==duration){return;}
    progress.insert(key.into(),Progress{time,duration,saved:stamp()});
    if progress.len()>2000{if let Some(old)=progress.iter().min_by_key(|(_,p)|p.saved).map(|(k,_)|k.clone()){progress.remove(&old);}}
    let _=save_json(path,&progress);
}
impl Player {
    pub fn new(parent:usize)->Res<Self>{
        // The surface and its parent belong to the same UI thread. The decoder
        // receives the handle, but never creates or moves a cross-thread child.
        let window = unsafe {
            CreateWindowExW(WS_EX_NOPARENTNOTIFY, w!("STATIC"), w!("Refseek video"),
                WS_CHILD | WS_CLIPSIBLINGS, 0, 0, 1, 1, Some(HWND(parent as *mut _)),
                None, Some(GetModuleHandleW(None).map_err(err)?.into()), None)
        }.map_err(err)?;
        let surface = window.0 as usize;
        let handle = Arc::new(AtomicUsize::new(surface));
        let worker_handle = handle.clone();
        let(tx,rx)=mpsc::channel();let status=Arc::new(Mutex::new(Status{paused:true,..Default::default()}));let state=status.clone();
        let worker = thread::Builder::new().name("video-playback".into()).spawn(move || {
            let surface = HWND(surface as *mut _);
            if let Err(error) = unsafe { run(surface, rx, state.clone()) } {
                if let Ok(mut status) = state.lock() {
                    status.error = Some(format!("Video playback unavailable: {error}"));
                }
            }
            // Dispose on the UI thread, after Media Foundation releases the surface.
            worker_handle.store(0, Ordering::Release);
            let _ = unsafe { PostMessageW(Some(surface), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        });
        if let Err(error) = worker {
            let _ = unsafe { DestroyWindow(window) };
            return Err(err(error));
        }
        Ok(Self{window:handle,tx,status})
    }
    pub fn send(&self,command:Command){let _=self.tx.send(command);}
    pub fn snapshot(&self) -> Option<Status> { self.status.try_lock().ok().map(|state| state.clone()) }
    pub fn place(&self, [x, y, width, height]: [i32; 4]) {
        let window = self.window.load(Ordering::Acquire);
        if window == 0 { return; }
        let (width, height) = (width.max(1), height.max(1));
        let _ = unsafe {
            SetWindowPos(HWND(window as *mut _), None, x, y, width, height,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSENDCHANGING | SWP_SHOWWINDOW)
        };
        self.send(Command::Resize(width, height));
    }
    pub fn hide(&self) {
        let window = self.window.load(Ordering::Acquire);
        if window != 0 {
            let _ = unsafe { ShowWindow(HWND(window as *mut _), SW_HIDE) };
        }
        self.send(Command::Pause);
    }
}
impl Drop for Player{fn drop(&mut self){self.hide();self.send(Command::Stop);}}
unsafe fn run(window:HWND,rx:mpsc::Receiver<Command>,status:Arc<Mutex<Status>>)->windows::core::Result<()>{unsafe{
    CoInitializeEx(None,COINIT_APARTMENTTHREADED).ok()?;
    if let Err(error) = MFStartup(MF_VERSION,MFSTARTUP_FULL) {
        CoUninitialize();
        return Err(error);
    }
    let result=(||->windows::core::Result<()>{
        let(events,event_rx)=mpsc::channel();let callback:IMFMediaEngineNotify=Notify{events}.into();let mut attrs=None;MFCreateAttributes(&mut attrs,3)?;let attrs=attrs.unwrap();attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK,&callback)?;attrs.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND,window.0 as u64)?;
        let factory:IMFMediaEngineClassFactory=CoCreateInstance(&CLSID_MFMediaEngineClassFactory,None,CLSCTX_INPROC_SERVER)?;let engine=factory.CreateInstance(0,&attrs)?;let ex:IMFMediaEngineEx=engine.cast()?;
        let mut progress_path = PathBuf::new();
        let mut progress_key = String::new();
        let mut resume = None;
        let mut saved = Instant::now();
        let mut held_source = None;
        let mut paused = true;
        let mut watched = false;
        let mut error = None;
        let mut ended = false;
        let mut running = true;
        let mut scrub = None;
        let mut pending = None;
        let mut in_flight = None::<(f64, Instant)>;
        let mut resume_after_seek = false;
        let mut failed = None;
        while running {
            if let Ok(command) = rx.recv_timeout(Duration::from_millis(30)) {
                let operation = (|| -> windows::core::Result<()> {
                    match command {
                        Command::Open(url, path, key, item, resume_saved) => {
                            if watched && !progress_key.is_empty() && in_flight.is_none() && scrub.is_none() {
                                save(&engine, &progress_path, &progress_key);
                            }
                            engine.Pause()?;
                            held_source = None;
                            if let Some(item) = item {
                                match crate::media::open(&item) {
                                    Ok(file) => held_source = Some(file),
                                    Err(e) => { error = Some(e); return Ok(()); }
                                }
                            }
                            progress_path = path;
                            progress_key = key;
                            resume = if resume_saved {
                                read_json::<BTreeMap<String, Progress>>(&progress_path).ok()
                                    .and_then(|progress| progress.get(&progress_key).cloned())
                            } else { None };
                            error = None;
                            ended = false;
                            paused = true;
                            watched = false;
                            scrub = None;
                            pending = None;
                            in_flight = None;
                            resume_after_seek = false;
                            failed = None;
                            engine.SetAutoPlay(false)?;
                            engine.SetSource(&BSTR::from(url))?;
                            engine.Load()?;
                        }
                        Command::Play if scrub.is_none() => {
                            if ended {
                                pending = Some(0.);
                                resume_after_seek = true;
                            } else if in_flight.is_some() || pending.is_some() {
                                resume_after_seek = true;
                            } else {
                                engine.Play()?;
                                watched = true;
                                paused = false;
                            }
                        }
                        Command::Play => {}
                        Command::Pause => {
                            let dragging = scrub.take().is_some();
                            if dragging { pending = None; }
                            resume_after_seek = false;
                            engine.Pause()?;
                            paused = true;
                            if watched && !dragging && pending.is_none() && in_flight.is_none() {
                                save(&engine, &progress_path, &progress_key);
                            }
                        }
                        Command::BeginScrub => {
                            scrub = Some(!paused || resume_after_seek);
                            resume_after_seek = false;
                            engine.Pause()?;
                            paused = true;
                        }
                        Command::Scrub(time) => {
                            if scrub.is_some() { pending = Some(time); failed = None; }
                        }
                        Command::EndScrub(time) => {
                            if let Some(was_playing) = scrub.take() {
                                pending = Some(time);
                                failed = None;
                                resume_after_seek = was_playing;
                            }
                        }
                        Command::CancelScrub => {
                            scrub = None;
                            pending = None;
                            resume_after_seek = false;
                        }
                        Command::Seek(time) => {
                            pending = Some(time);
                            failed = None;
                        }
                        Command::RetrySeek => {
                            pending = failed.take();
                            resume_after_seek = false;
                        }
                        Command::Volume(v) => engine.SetVolume(v.clamp(0., 1.))?,
                        Command::Rate(v) => engine.SetPlaybackRate(v.clamp(0.5, 2.))?,
                        Command::Resize(width, height) => {
                            let target = RECT {left: 0, top: 0, right: width, bottom: height};
                            ex.UpdateVideoStream(None, Some(&target), None)?;
                        }
                        Command::Stop => running = false,
                    }
                    Ok(())
                })();
                if let Err(e) = operation {
                    error = Some(format!("Unsupported video or playback error: {e}"));
                }
            }
            for event in event_rx.try_iter() {
                if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
                    error = Some("This codec could not be played. Download the original to use another player.".into());
                    pending = None;
                    in_flight = None;
                    scrub = None;
                    resume_after_seek = false;
                } else if event == MF_MEDIA_ENGINE_EVENT_ENDED.0 as u32 {
                    ended = true;
                    paused = true;
                    if watched && scrub.is_none() && in_flight.is_none() {
                        save(&engine, &progress_path, &progress_key);
                    }
                } else if event == MF_MEDIA_ENGINE_EVENT_SEEKED.0 as u32 && !engine.IsSeeking().as_bool() {
                    in_flight = None;
                }
            }
            if let Some((target, launched)) = in_flight
                && launched.elapsed() >= Duration::from_secs(8)
            {
                failed = pending.take().or(Some(target));
                in_flight = None;
                resume_after_seek = false;
                let _ = engine.Pause();
                paused = true;
            }
            let duration = engine.GetDuration();
            if running && error.is_none() && duration.is_finite() && duration > 0. {
                if let Some(progress) = resume.take()
                    && pending.is_none() && (duration - progress.duration).abs() < 2.
                    && progress.time > 0. && progress.time < duration - 2.
                {
                    pending = Some(progress.time);
                }
                if in_flight.is_none() && let Some(time) = pending.take() {
                    let target = time.clamp(0., duration);
                    ended = target >= duration;
                    if (engine.GetCurrentTime() - target).abs() >= 0.001 {
                        if engine.SetCurrentTime(target).is_ok() {
                            in_flight = Some((target, Instant::now()));
                        } else {
                            failed = Some(target);
                            resume_after_seek = false;
                        }
                    }
                }
                if resume_after_seek && scrub.is_none() && pending.is_none() && in_flight.is_none() {
                    resume_after_seek = false;
                    if !ended && failed.is_none() {
                        engine.Play()?;
                        watched = true;
                        paused = false;
                    }
                }
            }
            if watched && scrub.is_none() && pending.is_none() && in_flight.is_none()
                && saved.elapsed() >= Duration::from_secs(5) && !progress_key.is_empty()
            {
                save(&engine, &progress_path, &progress_key);
                saved = Instant::now();
            }
            // Media Engine queries can pump Windows messages. Keep them outside the status lock.
            let time = engine.GetCurrentTime();
            let snapshot = Status {
                time: if time.is_finite() { time } else { 0. },
                duration: if duration.is_finite() { duration } else { 0. },
                paused: paused || engine.IsPaused().as_bool(),
                ended,
                error: error.clone(),
                seek_target: pending.or(in_flight.map(|(target, _)| target)),
                seek_failed: failed.is_some(),
            };
            if let Ok(mut state) = status.lock() { *state = snapshot; }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if watched && !progress_key.is_empty() && scrub.is_none() && pending.is_none() && in_flight.is_none() {
            save(&engine, &progress_path, &progress_key);
        }
        engine.Shutdown()?;drop(held_source);Ok(())
    })();let _=MFShutdown();CoUninitialize();result
}}

/// A nonce-protected local URL lets Media Engine use the authenticated remote client.
pub struct Proxy {pub url:String,stop:Arc<std::sync::atomic::AtomicBool>,handle:Option<thread::JoinHandle<()>>}
impl Proxy {
    pub fn new(client:crate::network::Client,id:String,size:u64,mime:String)->Res<Self>{
        if id.len()!=64||!id.bytes().all(|b|b.is_ascii_hexdigit()){return Err("Invalid media identity".into());}
        if !["video/mp4","video/webm","video/quicktime","video/x-matroska","video/x-msvideo"].contains(&mime.as_str()){return Err("Unsupported video content type".into());}
        use std::net::TcpListener;use std::sync::atomic::Ordering;
        let listener=TcpListener::bind("127.0.0.1:0").map_err(err)?;listener.set_nonblocking(true).map_err(err)?;let nonce=crate::server_accounts::token()?;let path=format!("/{nonce}/{id}");let url=format!("http://{}{}",listener.local_addr().map_err(err)?,path);let stop=Arc::new(std::sync::atomic::AtomicBool::new(false));let stopping=stop.clone();
        let handle=thread::spawn(move||{let mut requests=Vec::<thread::JoinHandle<()>>::new();while !stopping.load(Ordering::Relaxed){requests.retain(|t|!t.is_finished());match listener.accept(){Ok((mut stream,peer))=>{if !peer.ip().is_loopback()||requests.len()>=2{continue;}let client=client.clone();let id=id.clone();let mime=mime.clone();let path=path.clone();let stop=stopping.clone();requests.push(thread::spawn(move||{use std::io::{Read,Write};let _=stream.set_nonblocking(false);let _=stream.set_read_timeout(Some(Duration::from_secs(5)));let _=stream.set_write_timeout(Some(Duration::from_secs(5)));let _=(||->Res<()>{let mut head=vec![];let mut b=[0;1024];while !head.windows(4).any(|w|w==b"\r\n\r\n"){let n=stream.read(&mut b).map_err(err)?;if n==0||head.len()+n>8192{return Err("Invalid playback request".into());}head.extend_from_slice(&b[..n]);}let head=String::from_utf8(head).map_err(err)?;let mut lines=head.split("\r\n");let request=lines.next().unwrap_or("").split_whitespace().collect::<Vec<_>>();if request.len()!=3||request[1]!=path||!["GET","HEAD"].contains(&request[0]){return Err("Invalid playback request".into());}let range=lines.find_map(|l|l.split_once(':').filter(|(k,_)|k.eq_ignore_ascii_case("range")).map(|(_,v)|v.trim()));let(mut at,mut remaining,status)=crate::media::range(range,size)?;let range=if status==206{format!("Content-Range: bytes {at}-{}/{}\r\n",at+remaining-1,size)}else{String::new()};stream.write_all(format!("HTTP/1.1 {status} OK\r\nContent-Type: {mime}\r\nContent-Length: {remaining}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\n{range}Connection: close\r\n\r\n").as_bytes()).map_err(err)?;if request[0]=="HEAD"{return Ok(());}while remaining>0&&!stop.load(Ordering::Relaxed){let(bytes,_)=client.raw("POST","/refseek/v1/media_chunk",Some(&serde_json::json!({"id":id,"offset":at,"length":remaining.min(2*1024*1024)})))?;if bytes.is_empty()||bytes.len() as u64>remaining{return Err("Incomplete playback read".into());}stream.write_all(&bytes).map_err(err)?;at+=bytes.len() as u64;remaining-=bytes.len() as u64;}Ok(())})();}));},Err(e)if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(20)),Err(_)=>break}}});Ok(Self{url,stop,handle:Some(handle)})
    }
}
impl Drop for Proxy{fn drop(&mut self){self.stop.store(true,Ordering::Relaxed);drop(self.handle.take());}}
