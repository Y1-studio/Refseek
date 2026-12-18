//! Native HTTP(S) transport. Windows validates TLS; no browser or Python runtime.
use crate::util::*;
use serde_json::{Value, json};
use std::{ffi::c_void, path::Path, sync::{Arc, Mutex}};
type Handle = *mut c_void;
#[link(name="winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(agent:*const u16, access:u32, proxy:*const u16, bypass:*const u16, flags:u32)->Handle;
    fn WinHttpConnect(session:Handle, host:*const u16, port:u16, reserved:u32)->Handle;
    fn WinHttpOpenRequest(connection:Handle, method:*const u16, path:*const u16, version:*const u16, referer:*const u16, accept:*const *const u16, flags:u32)->Handle;
    fn WinHttpSendRequest(request:Handle, headers:*const u16, header_len:u32, body:*const c_void, body_len:u32, total:u32, context:usize)->i32;
    fn WinHttpReceiveResponse(request:Handle, reserved:*mut c_void)->i32;
    fn WinHttpQueryHeaders(request:Handle, level:u32, name:*const u16, buffer:*mut c_void, length:*mut u32, index:*mut u32)->i32;
    fn WinHttpReadData(request:Handle, buffer:*mut c_void, length:u32, read:*mut u32)->i32;
    fn WinHttpSetTimeouts(session:Handle, resolve:i32, connect:i32, send:i32, receive:i32)->i32;
    fn WinHttpSetOption(handle:Handle, option:u32, buffer:*const c_void, length:u32)->i32;
    fn WinHttpCloseHandle(handle:Handle)->i32;
}
struct Owned(Handle);
impl Drop for Owned { fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0); } } }
#[derive(Default)]
pub struct StreamControl { pub cancelled:std::sync::atomic::AtomicBool, request:Mutex<usize> }
impl StreamControl {
    fn close(&self){if let Ok(mut request)=self.request.lock(){if *request!=0 {unsafe{WinHttpCloseHandle(*request as Handle);}*request=0;}}}
    pub fn stop(&self){self.cancelled.store(true,std::sync::atomic::Ordering::Relaxed);self.close();}
}
struct StreamRequest(Arc<StreamControl>);
impl Drop for StreamRequest {fn drop(&mut self){self.0.close();}}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
fn checked(h:Handle)->Res<Owned>{if h.is_null(){Err(err(std::io::Error::last_os_error()))}else{Ok(Owned(h))}}
fn success(code:i32)->Res<()> {if code==0 {Err(err(std::io::Error::last_os_error()))}else{Ok(())}}
unsafe fn header(h:Handle, level:u32)->String {
    let mut len=0u32;
    unsafe { WinHttpQueryHeaders(h,level,std::ptr::null(),std::ptr::null_mut(),&mut len,std::ptr::null_mut()); }
    if len==0 || len>65536{return String::new();}
    let mut b=vec![0u16;(len as usize/2)+1];
    if unsafe {WinHttpQueryHeaders(h,level,std::ptr::null(),b.as_mut_ptr().cast(),&mut len,std::ptr::null_mut())}==0 {return String::new();}
    String::from_utf16_lossy(&b[..len as usize/2]).trim_end_matches('\0').into()
}
#[derive(Clone)]
pub struct Client { pub content_level:Arc<std::sync::atomic::AtomicU8>,pub base:String, session:Arc<Mutex<(String,String)>> }
impl Client {
    /// Host-only AI endpoints may have a base path. Never accept this from a web body.
    pub fn new_chat(address:&str)->Res<Self>{
        let url=url::Url::parse(address.trim()).map_err(err)?;
        if !["http","https"].contains(&url.scheme())||url.host_str().is_none()||!url.username().is_empty()||url.password().is_some()||url.query().is_some()||url.fragment().is_some(){return Err("Use an HTTP(S) AI address without credentials, query or fragment".into());}
        let mut client=Self::new(&url.origin().ascii_serialization())?;client.base=url.as_str().trim_end_matches('/').into();Ok(client)
    }
    /// Bounded, cancellable model metadata. Carries no browser cookies or credentials.
    pub fn chat_get(&self,route:&str,control:Arc<StreamControl>)->Res<Value>{
        let u=url::Url::parse(&(self.base.clone()+route)).map_err(err)?;
        unsafe {
            let session=checked(WinHttpOpen(wide("RefSeek chat metadata").as_ptr(),1,std::ptr::null(),std::ptr::null(),0))?;
            success(WinHttpSetTimeouts(session.0,5000,5000,15000,15000))?;
            let connection=checked(WinHttpConnect(session.0,wide(u.host_str().unwrap()).as_ptr(),u.port_or_known_default().unwrap(),0))?;
            let target=format!("{}{}",u.path(),u.query().map(|q|format!("?{q}")).unwrap_or_default());
            let request=WinHttpOpenRequest(connection.0,wide("GET").as_ptr(),wide(&target).as_ptr(),std::ptr::null(),std::ptr::null(),std::ptr::null(),if u.scheme()=="https"{0x00800000}else{0});
            if request.is_null(){return Err(err(std::io::Error::last_os_error()));}
            {let mut slot=control.request.lock().map_err(err)?;if control.cancelled.load(std::sync::atomic::Ordering::Relaxed){WinHttpCloseHandle(request);return Err("Stopped".into());}*slot=request as usize;}
            let _request=StreamRequest(control.clone());let disabled=2u32;success(WinHttpSetOption(request,63,(&disabled as *const u32).cast(),4))?;
            success(WinHttpSendRequest(request,std::ptr::null(),0,std::ptr::null(),0,0,0))?;success(WinHttpReceiveResponse(request,std::ptr::null_mut()))?;
            if header(request,19)!="200"{return Err("AI metadata unavailable".into());}
            let mut data=Vec::new();let mut block=[0u8;8192];loop{if control.cancelled.load(std::sync::atomic::Ordering::Relaxed){return Err("Stopped".into());}let mut n=0;success(WinHttpReadData(request,block.as_mut_ptr().cast(),block.len() as u32,&mut n))?;if n==0{break;}if data.len()+n as usize>4*1024*1024{return Err("AI metadata exceeds the limit".into());}data.extend_from_slice(&block[..n as usize]);}serde_json::from_slice(&data).map_err(err)
        }
    }
    /// Direct chat transport. Only the caller's explicit Send attaches any image data.
    pub fn stream(&self,route:&str,payload:&Value,control:Arc<StreamControl>,mut receive:impl FnMut(&[u8])->Res<()>)->Res<()> {
        let u=url::Url::parse(&(self.base.clone()+route)).map_err(err)?;
        let body=serde_json::to_vec(payload).map_err(err)?;
        if body.len()>72*1024*1024{return Err("Chat request exceeds 72 MiB".into());}
        unsafe {
            let session=checked(WinHttpOpen(wide("RefSeek native chat/2.2").as_ptr(),1,std::ptr::null(),std::ptr::null(),0))?;
            success(WinHttpSetTimeouts(session.0,5000,5000,30000,if route.ends_with("media_chunk"){15000}else{600000}))?;
            let connection=checked(WinHttpConnect(session.0,wide(u.host_str().unwrap()).as_ptr(),u.port_or_known_default().unwrap(),0))?;
            let request=WinHttpOpenRequest(connection.0,wide("POST").as_ptr(),wide(u.path()).as_ptr(),std::ptr::null(),std::ptr::null(),std::ptr::null(),if u.scheme()=="https"{0x00800000}else{0});
            if request.is_null(){return Err(err(std::io::Error::last_os_error()));}
            {let mut slot=control.request.lock().map_err(err)?;
                if control.cancelled.load(std::sync::atomic::Ordering::Relaxed){WinHttpCloseHandle(request);return Err("Stopped".into());}*slot=request as usize;}
            let _request=StreamRequest(control.clone());
            let disabled=2u32;success(WinHttpSetOption(request,63,(&disabled as *const u32).cast(),4))?;
            let headers=wide("Content-Type: application/json\r\nAccept: text/event-stream, application/json\r\n");
            success(WinHttpSendRequest(request,headers.as_ptr(),u32::MAX,body.as_ptr().cast(),body.len() as u32,body.len() as u32,0))?;
            success(WinHttpReceiveResponse(request,std::ptr::null_mut()))?;
            let status=header(request,19);if status!="200"{return Err(format!("Chat server returned HTTP {status}"));}
            let mut block=[0u8;8192];let mut total=0usize;
            loop {
                if control.cancelled.load(std::sync::atomic::Ordering::Relaxed){return Err("Stopped".into());}
                let mut n=0;success(WinHttpReadData(request,block.as_mut_ptr().cast(),block.len() as u32,&mut n))?;
                if n==0{break;}total+=n as usize;if total>16*1024*1024{return Err("Chat reply exceeds 16 MiB".into());}
                receive(&block[..n as usize])?;
            }
        }Ok(())
    }
    pub fn new(address:&str)->Res<Self>{
        let address=address.trim();
        let u=url::Url::parse(&if address.contains("://"){address.to_string()}else{format!("http://{address}")}).map_err(err)?;
        if !["http","https"].contains(&u.scheme()) || u.host_str().is_none() || !u.username().is_empty() || u.password().is_some()
            || u.query().is_some() || u.fragment().is_some() || u.path()!="/" {
            return Err("Enter a server's http://LAN-IP:port or https://Cloudflare-host address, without a path or credentials".into());
        }
        if u.scheme()=="http" {
            let host=u.host_str().unwrap();
            if host!="localhost" && !host.parse::<std::net::IpAddr>().is_ok_and(|ip|match ip {
                std::net::IpAddr::V4(v)=>v.is_private()||v.is_loopback()||v.is_link_local(),
                std::net::IpAddr::V6(v)=>v.is_loopback()||v.is_unique_local()||v.is_unicast_link_local(),
            }) {return Err("Use HTTPS for a public server; plain HTTP is available for a literal local-network IP".into());}
        }
        Ok(Self{content_level:Arc::new(std::sync::atomic::AtomicU8::new(0)),base:u.as_str().trim_end_matches('/').into(),session:Arc::new(Mutex::new((String::new(),String::new())))})
    }
    pub fn raw(&self, method:&str, route:&str, payload:Option<&Value>)->Res<(Vec<u8>,String)> {
        if !route.starts_with('/') || route.starts_with("//") {return Err("Invalid API route".into());}
        let u=url::Url::parse(&(self.base.clone()+route)).map_err(err)?;
        let data=payload.map(|p|p.to_string().into_bytes()).unwrap_or_default();
        if data.len()>72*1024*1024{return Err("Request exceeds 72 MiB".into());}
        let (cookie,csrf)=self.session.lock().map_err(err)?.clone();
        let headers=format!("Content-Type: application/json\r\nOrigin: {}\r\n{}{}",self.base,
            format!("Cookie: {}refseek_spicy={}\r\n",if cookie.is_empty(){String::new()}else{format!("{cookie}; ")},self.content_level.load(std::sync::atomic::Ordering::Relaxed)),
            if csrf.is_empty(){String::new()}else{format!("X-Refseek-CSRF: {csrf}\r\n")});
        unsafe {
            let agent=wide("RefSeek Desktop/2.2");
            let session=checked(WinHttpOpen(agent.as_ptr(),1,std::ptr::null(),std::ptr::null(),0))?;
            success(WinHttpSetTimeouts(session.0,5000,5000,30000,600000))?;
            let host=wide(u.host_str().unwrap());
            let connection=checked(WinHttpConnect(session.0,host.as_ptr(),u.port_or_known_default().unwrap(),0))?;
            let verb=wide(method);let target=wide(&format!("{}{}",u.path(),u.query().map(|s|format!("?{s}")).unwrap_or_default()));
            let request=checked(WinHttpOpenRequest(connection.0,verb.as_ptr(),target.as_ptr(),std::ptr::null(),std::ptr::null(),std::ptr::null(),if u.scheme()=="https"{0x00800000}else{0}))?;
            // Never forward cookies, credentials or image bodies through redirects.
            let disabled=2u32;success(WinHttpSetOption(request.0,63,(&disabled as *const u32).cast(),4))?;
            let hw=wide(&headers);
            success(WinHttpSendRequest(request.0,hw.as_ptr(),u32::MAX,data.as_ptr().cast(),data.len() as u32,data.len() as u32,0))?;
            success(WinHttpReceiveResponse(request.0,std::ptr::null_mut()))?;
            let status=header(request.0,19).parse::<u16>().unwrap_or(0);
            let ctype=header(request.0,1);
            let set_cookie=header(request.0,43);
            if !set_cookie.is_empty(){self.session.lock().map_err(err)?.0=set_cookie.split(';').next().unwrap_or("").into();}
            let mut bytes=Vec::new();let mut block=[0u8;32768];
            loop {let mut read=0;success(WinHttpReadData(request.0,block.as_mut_ptr().cast(),block.len() as u32,&mut read))?;
                if read==0{break;} if bytes.len()+read as usize>72*1024*1024{return Err("Response exceeds 72 MiB".into());}
                bytes.extend_from_slice(&block[..read as usize]);}
            if !(200..300).contains(&status){
                let message=serde_json::from_slice::<Value>(&bytes).ok().and_then(|v|v["error"].as_str().map(str::to_string)).unwrap_or_else(||"The server rejected the request".into());
                return Err(format!("HTTP {status}: {message}"));
            }
            Ok((bytes,ctype))
        }
    }
    pub fn request(&self, route:&str, payload:&Value)->Res<Value>{
        let (b,_)=self.raw("POST",route,Some(payload))?;serde_json::from_slice(&b).map_err(err)
    }
    pub fn invite_auth(&self,key:&str,username:&str,password:&str)->Res<Value>{self.request("/api/invite/redeem",&json!({"key":key,"username":username,"password":password}))?;let state=self.request("/refseek/v1/session",&json!({}))?;self.session.lock().map_err(err)?.1=state["csrf"].as_str().unwrap_or("").into();Ok(state)}
    pub fn login_stage(&self, username:&str,password:&str)->Res<Value> {
        let result=self.request("/api/login",&json!({"username":username,"password":password}))?;
        let state=if result["stage"]=="entry"{let(bytes,_)=self.raw("GET","/api/auth/state",None)?;serde_json::from_slice(&bytes).map_err(err)?}else{self.request("/refseek/v1/session",&json!({}))?};
        self.session.lock().map_err(err)?.1=state["csrf"].as_str().unwrap_or("").into();Ok(state)
    }
    pub fn member_auth(&self,username:&str,password:&str,register:bool)->Res<Value>{
        self.request(if register{"/api/member/register"}else{"/api/member/login"},&json!({"username":username,"password":password}))?;
        let state=self.request("/refseek/v1/session",&json!({}))?;self.session.lock().map_err(err)?.1=state["csrf"].as_str().unwrap_or("").into();Ok(state)
    }
    pub fn login(&self,username:&str,password:&str)->Res<()> {if self.login_stage(username,password)?["stage"]=="entry"{Err("Use the Library connection screen to finish personal account sign-in".into())}else{Ok(())}}
    pub fn image(&self,path:&Path,page:Option<u32>,large:bool)->Res<(image::DynamicImage,Option<u32>)>{self.image_kind(path,page,large,false)}
    pub fn image_kind(&self,path:&Path,page:Option<u32>,large:bool,strip:bool)->Res<(image::DynamicImage,Option<u32>)>{
        self.decode_preview(&json!({"path":path,"page":page,"large":large,"strip":strip}))
    }
    pub fn video_thumbnail(&self, path: &Path, ms: u64) -> Res<(image::DynamicImage, Option<u32>)> {
        self.decode_preview(&json!({"path":path,"video_ms":ms}))
    }
    fn decode_preview(&self, payload: &Value) -> Res<(image::DynamicImage, Option<u32>)> {
        for attempt in 0..4 {
            match self.raw("POST","/refseek/v1/image",Some(payload)){
                Ok((bytes,_))=>return Ok((image::load_from_memory(&bytes).map_err(err)?,None)),
                Err(e) if attempt<3&&(e.starts_with("HTTP 503:")||e.starts_with("HTTP 429:"))=>std::thread::sleep(std::time::Duration::from_millis(500*(1<<attempt))),
                Err(e)=>return Err(e),
            }
        }
        unreachable!()
    }
}

#[derive(Clone)]
pub struct Remote {pub client:Client, known:Arc<Mutex<std::collections::HashSet<std::path::PathBuf>>>,composition:Arc<std::sync::atomic::AtomicU8>}
impl Remote {
    pub fn is_known(&self,path:&Path)->bool{self.known.lock().is_ok_and(|known|known.contains(path))}
    pub fn new(url:&str)->Res<Self>{Ok(Self{client:Client::new(url)?,known:Arc::new(Mutex::new(Default::default())),composition:Arc::new(std::sync::atomic::AtomicU8::new(0))})}
    fn query_payload(&self,query:&crate::search::Query)->Res<Value>{
        use base64::Engine as _;
        if query.composition.is_some(){use std::sync::atomic::Ordering;let mut capability=self.composition.load(Ordering::Relaxed);if capability==0{let state=self.client.request("/refseek/v1/state",&json!({}))?;capability=if state["search_composition"].as_u64()==Some(3){3}else{1};self.composition.store(capability,Ordering::Relaxed);}if capability!=3{return Err("Update and restart the host Desktop build for weighted search, then reconnect".into());}}
        if query.name_query.is_some()||query.composition.is_some()&&!query.negative.trim().is_empty(){let state=self.client.request("/refseek/v1/state",&json!({}))?;
            if query.name_query.is_some()&&state["name_lookup"]!=true||query.composition.is_some()&&!query.negative.trim().is_empty()&&state["general_negative"]!=true{return Err("Update and restart the host Desktop for negative queries and name lookup".into());}}
        if query.pdf_picker || !query.included_pdfs.is_empty() || !query.excluded_pdfs.is_empty() {
            let state = self.client.request("/refseek/v1/state", &json!({}))?;
            if state["pdf_scope"] != true {
                return Err("Update the host Desktop to use PDF scope".into());
            }
        }
        let mut q=query.clone();let mut payload=json!({});
        if let Some(composition)=&mut q.composition{for cue in composition.positive.iter_mut().chain(&mut composition.negative){if let Some(path)=cue.path.clone(){if !self.is_known(&path){if std::fs::metadata(&path).map_err(err)?.len()>25*1024*1024{return Err("Choose an image smaller than 25 MiB".into());}cue.base64=Some(base64::engine::general_purpose::STANDARD.encode(std::fs::read(&path).map_err(err)?));cue.path=None;}}}q.image=None;q.ignore_image=None;}
        for (field,path) in [("image_base64",&mut q.image),("ignore_base64",&mut q.ignore_image)] {
            if let Some(p)=path {if !self.known.lock().map_err(err)?.contains(p){
                if std::fs::metadata(&p).map_err(err)?.len()>25*1024*1024{return Err("Choose an image smaller than 25 MiB".into());}
                payload[field]=json!(base64::engine::general_purpose::STANDARD.encode(std::fs::read(&p).map_err(err)?));*path=None;
            }}
        }
        payload["query"]=serde_json::to_value(q).map_err(err)?;Ok(payload)
    }
    pub fn folders(&self,request:&crate::folder_map::Request)->Res<crate::folder_map::Report>{
        if self.client.request("/refseek/v1/state",&json!({}))?["folder_analysis"].as_u64()!=Some(1){return Err("Update and restart the host Desktop build for experimental folder analysis, then reconnect".into());}
        let mut query=request.query.clone();if request.mode=="similarity"{query.text.clear();query.negative.clear();query.image=None;query.ignore_image=None;query.composition=None;}
        let mut payload=self.query_payload(&query)?;payload["mode"]=json!(request.mode);payload["base"]=json!(request.base);payload["expected_generation"]=json!(request.expected_generation);
        let report:crate::folder_map::Report=serde_json::from_value(self.client.request("/refseek/v1/folders",&payload)?).map_err(err)?;
        let mut known=self.known.lock().map_err(err)?;for row in &report.folders{for hit in &row.examples{known.insert(hit.path.clone());}}Ok(report)
    }
    pub fn search(&self,query:&crate::search::Query)->Res<Vec<crate::search::Hit>>{
        let mut payload=self.query_payload(query)?;payload["limit"]=json!(1000);
        let response=self.client.request("/refseek/v1/search",&payload)?;
        let mut hits:Vec<crate::search::Hit>=serde_json::from_value(response["hits"].clone()).map_err(err)?;
        let generation=response["generation_key"].clone();
        payload["expected_generation"]=generation.clone();
        let count=response["count"].as_u64().unwrap_or(hits.len() as u64);
        let mut more=response["more"]==true;
        while query.name_query.is_some() && more && (hits.len() as u64)<count {
            payload["offset"]=json!(hits.len());
            let page=self.client.request("/refseek/v1/search",&payload)?;
            if page["generation_key"]!=generation || page["generation"]!=response["generation"] {return Err("Library changed during search; repeat the search".into());}
            let rows:Vec<crate::search::Hit>=serde_json::from_value(page["hits"].clone()).map_err(err)?;
            if rows.is_empty() || rows.first().is_some_and(|r|hits.last().is_some_and(|last|key(&r.path)<=key(&last.path))){return Err("Server returned an inconsistent name-search page".into());}
            hits.extend(rows);more=page["more"]==true;
        }
        let mut known=self.known.lock().map_err(err)?;if known.len()>4000{known.clear();}
        for h in &hits{known.insert(h.path.clone());}Ok(hits)
    }
    pub fn decode(&self,path:&Path,page:Option<u32>,large:bool,strip:bool)->Res<(image::DynamicImage,Option<u32>)>{
        if self.known.lock().map_err(err)?.contains(path){self.client.image_kind(path,page,large,strip)}
        else if let Some(page)=page {crate::pdf::PreviewRenderer::default().render(path,page,if strip{crate::previews::STRIP_SIDE}else{crate::previews::LARGE_SIDE}).map(|(i,n)|(i,Some(n)))}
        else {crate::rpc::decoded(path).map(|i|(i,None))}
    }
    pub fn save_original(&self,path:&Path,destination:&Path)->Res<String>{
        use std::io::Write;
        let (bytes,_)=self.client.raw("POST","/refseek/v1/file",Some(&json!({"path":path})))?;
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(destination).map_err(err)?;
        file.write_all(&bytes).map_err(err)?;file.sync_all().map_err(err)?;
        Ok(format!("Saved {}",display_path(destination)))
    }
}
