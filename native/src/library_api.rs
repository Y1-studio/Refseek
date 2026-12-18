//! Optional loopback bridge into the running native library and frozen engine.
//! The Browser host owns LAN/public policy; this endpoint always needs its key.
use crate::{util::*, store::Library, search::{Engine,Query}, rpc::Api};
use base64::Engine as _;
use crate::folder_labels::ContentLevel;
#[path="library_metadata.rs"] mod metadata;
use serde_json::{Value,json};
use std::{collections::{HashMap,HashSet},io::{Read,Write},net::{TcpListener,TcpStream},path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::Duration};
#[link(name="bcrypt")]
unsafe extern "system" {fn BCryptGenRandom(algorithm:*mut std::ffi::c_void,buffer:*mut u8,length:u32,flags:u32)->i32;}
pub struct Host { pub(crate) viewer: LocalViewer, stop:Arc<AtomicBool>, thread:Option<thread::JoinHandle<()>>, address:std::net::SocketAddr, descriptor:PathBuf, key:String }
impl Drop for Host {fn drop(&mut self){self.stop.store(true,Ordering::Relaxed);let _=TcpStream::connect_timeout(&self.address,Duration::from_secs(1));if let Some(t)=self.thread.take(){let _=t.join();}
    if read_json::<Value>(&self.descriptor).ok().is_some_and(|v|v["key"]==self.key){let _=std::fs::remove_file(&self.descriptor);}}}
fn scope_path(path:&Path)->Res<PathBuf>{
    if !path.is_absolute(){return Err("Use an absolute folder path on the host".into());}
    if let Ok(path)=canonical(path){return Ok(path);}
    if path.components().any(|c|c==std::path::Component::ParentDir){return Err("Cannot resolve an offline folder rule containing '..'".into());}
    // Folder rules still apply to saved records when their source is offline.
    let text=display_path(path).replace('/',"\\");
    Ok(if let Some(rest)=text.strip_prefix("\\\\"){PathBuf::from(format!("\\\\?\\UNC\\{rest}"))}
        else{PathBuf::from(format!("\\\\?\\{text}"))})
}
fn grants(v:&Value)->Res<Option<Vec<PathBuf>>>{
    if v.get("allowed_roots").is_none()||v["allowed_roots"].is_null(){return Ok(None);}
    let rows=v["allowed_roots"].as_array().ok_or("Invalid permission roots")?;
    if rows.len()>4096{return Err("Too many permission roots".into());}
    rows.iter().map(|r|{let p=PathBuf::from(r.as_str().ok_or("Invalid permission path")?);if v["__public_scope"]==true{if !p.is_absolute()||key(&canonical(&p)?)!=key(&p){return Err("Published folder identity changed".into());}Ok(p)}else{scope_path(&p)}}).collect::<Res<Vec<_>>>().map(Some)
}
fn permitted(path:&Path,roots:&Option<Vec<PathBuf>>)->bool {roots.as_ref().is_none_or(|roots|roots.iter().any(|r|under(path,r)))}
fn initial_catalog_stamp(lib:&Library)->String {
    if let Some(stamp)=&lib.reader_stamp{return stamp.clone();}
    let Ok(bytes)=std::fs::read(lib.dir.join("catalog.json"))else{return String::new();};
    let Ok(catalog)=serde_json::from_slice::<Value>(&bytes)else{return String::new();};
    if catalog["generation"].to_string().parse()==Ok(lib.generation){hash(&bytes)}else{String::new()}
}
fn blob(v:&Value,field:&str)->Res<Option<Vec<u8>>>{match v[field].as_str(){None=>Ok(None),Some(s)=>{
    if s.len()>36*1024*1024{return Err("Image exceeds 25 MiB".into());}
    let b=base64::engine::general_purpose::STANDARD.decode(s).map_err(err)?;
    if b.is_empty()||b.len()>25*1024*1024{return Err("Choose an image smaller than 25 MiB".into());}Ok(Some(b))}}}
struct Ranking {
    signature: String,
    hits: Vec<crate::search::Hit>,
    folders: std::collections::BTreeSet<PathBuf>,
    small: bool,
}
impl Ranking {
    fn new(signature: String, hits: Vec<crate::search::Hit>, folders: std::collections::BTreeSet<PathBuf>) -> Self {
        // Keep at most one unrestricted ranking alongside two small side searches.
        // Media metadata has variable size and is counted as an unrestricted entry.
        let small = hits.len() <= 2048 && folders.len() <= 2048
            && hits.iter().all(|h| h.video.is_none())
            && hits.iter().map(|h| h.path.as_os_str().len() + h.snippet.len() + h.kind.len()).sum::<usize>()
                + folders.iter().map(|p| p.as_os_str().len()).sum::<usize>() <= 2 * 1024 * 1024;
        Self { signature, hits, folders, small }
    }
}
struct Core { lib:Arc<Library>, stamp:String, rankings:std::collections::VecDeque<Ranking>, engine:Engine, api:Api, data:PathBuf, home:PathBuf }
// Preview metadata is independent of the mutable embedding/search engine.
struct ImageCatalog {lib:Arc<Library>,stamp:String,home:PathBuf,records:Option<HashMap<String,(usize,usize)>>}
impl ImageCatalog {
    fn refresh(&mut self)->Res<()>{
        let path=self.lib.dir.join("catalog.json");let stamp=if path.is_file(){file_hash(&path)?}else{String::new()};
        if stamp!=self.stamp{self.lib=Arc::new(self.lib.reload()?);self.stamp=self.lib.reader_stamp.clone().unwrap_or(stamp);self.records=None;}Ok(())
    }
    fn image_job(&mut self,route:&str,v:&Value)->Res<ImageJob>{
        self.refresh()?;let allowed=grants(v)?;let target=canonical(&PathBuf::from(v["path"].as_str().ok_or("Missing image path")?))?;
        let records=self.records.get_or_insert_with(||{let mut map=HashMap::new();for(root_id,root)in self.lib.roots.iter().enumerate(){for(record_id,record)in root.records.iter().enumerate(){map.entry(key(&record.path)).or_insert((root_id,record_id));}}map});
        let &(root,record)=records.get(&key(&target)).ok_or("File is not in the permitted index")?;let record=&self.lib.roots[root].records[record];
        let level = ContentLevel::from_request(v);
        if (crate::folder_labels::load(&self.lib.dir)?.content_level(&record.path) > level)||!permitted(&record.path,&allowed){return Err("File is not in the permitted index".into());}
        if under(&target,&self.home.join("data")){return Err("Private application files are unavailable".into());}
        let video_ms = if route == "/v1/image" && !v["video_ms"].is_null() {
            if record.kind != "video" || record.video_ms.is_none() || !v["page"].is_null() {
                return Err("A video thumbnail requires an indexed video".into());
            }
            Some(v["video_ms"].as_u64().or_else(|| v["video_ms"].as_str()?.parse().ok()).ok_or("Invalid video timestamp")?)
        } else { None };
        Ok(ImageJob{policy:(self.lib.dir.clone(), level),target,size:record.size,hash:record.hash.clone(),page:v["page"].as_u64().map(|n|n as u32),video_ms,large:v["large"]==true,strip:v["strip"]==true && v["page"].as_u64().is_some(),lossless:v["lossless"]==true,original:route=="/v1/file",photo_view:v["photo_view"]==true && record.kind=="image",cache:self.home.join("data/previews")})
    }

    fn pdf_job(&mut self, path: &Path, level: ContentLevel, granted: Option<&[PathBuf]>) -> Res<ImageJob> {
        self.refresh()?;
        let roots;
        let granted = match granted {
            Some(granted) => granted,
            None => {
                roots = self.lib.roots.iter().map(|root| root.info.path.clone()).collect::<Vec<_>>();
                &roots
            }
        };
        let path = crate::server_paths::scoped(path, granted)?;
        if !crate::pdf::is_pdf(&path) { return Err("Choose an indexed PDF".into()); }
        self.image_job("/v1/file", &json!({"path":path,"allowed_roots":granted,"content_level":level as u8}))
    }
 }
/// In-process, read-only boundary for the Rust public server. No bridge key or listener.
pub struct ReadService{pub(crate) library_dir:PathBuf,images:std::sync::Mutex<ImageCatalog>,status:std::sync::Mutex<StatusCatalog>,core:std::sync::Mutex<Core>,scope:std::sync::Mutex<String>,assets:PathBuf,pub home:PathBuf}
impl ReadService{
    pub fn shared_status(&self, body: &Value, waiter: &AtomicBool, server_stop: &AtomicBool) -> Res<(Vec<u8>, String)> {
        if !body["allowed_roots"].is_array() { return Err("Read-only scoped request required".into()); }
        let mut scoped = body.clone();
        scoped["__public_scope"] = json!(true);
        // An abandoned waiter can leave the queue. Once started, the summary belongs
        // to the server and finishes in the scoped cache for the next request.
        lock_request(&self.status, waiter)?.response(&scoped, server_stop)
    }

    pub(crate) fn verify_completed_status(&self, expected_files: usize) -> Res<()> {
        let status = self.status.lock().map_err(err)?;
        if !status.cache.0.values().any(|state| state["files"] == expected_files) {
            return Err("Timed-out status scan did not finish in the scoped cache".into());
        }
        Ok(())
    }
    pub fn read_independence_check(&self,path:&Path,root:&Path)->Res<()> {
        let body=json!({"path":path,"allowed_roots":[root]});
        let cancel=AtomicBool::new(false);
        self.call("/v1/image",&body,&cancel)?;
        let guard=self.core.lock().map_err(err)?;
        thread::scope(|scope|{
            let (tx,rx)=std::sync::mpsc::channel();
            let stop=&cancel;
            scope.spawn(move||{
                let result=self.call("/v1/image",&body,stop).and_then(|_|self.call("/v1/state",&body,stop));
                let _=tx.send(result);
            });
            let result=rx.recv_timeout(Duration::from_secs(2));
            if result.is_err(){cancel.store(true,Ordering::Relaxed);}
            drop(guard);
            let (bytes,_)=result.map_err(|_|"Library status or a preview waited for the search engine lock".to_string())??;
            let state:Value=serde_json::from_slice(&bytes).map_err(err)?;
            if state["files"]!=2 || state["roots"][0]["path"]!=json!(root){return Err("Independent metadata lost its permission scope".into());}
            Ok(())
        })
    }
    pub fn new(home:&Path,lib:impl Into<Arc<Library>>,assets:&Path,api:&Api)->Res<Self>{
        let lib=lib.into();
        let data=lib.dir.clone();
        let stamp=initial_catalog_stamp(&lib);
        Ok(Self{
            library_dir:data.clone(),
            images:std::sync::Mutex::new(ImageCatalog{lib:lib.clone(),stamp:stamp.clone(),home:home.into(),records:None}),
            status:std::sync::Mutex::new(StatusCatalog{lib:lib.clone(),stamp:stamp.clone(),home:home.into(),cache:StateCache::default()}),
            core:std::sync::Mutex::new(Core{lib,stamp,rankings:Default::default(),engine:Engine::new(assets,&home.join("data"))?,api:api.clone(),data,home:home.into()}),
            scope:std::sync::Mutex::new(String::new()),assets:assets.into(),home:home.into(),
        })
    }
    pub fn call(&self,route:&str,body:&Value,cancel:&AtomicBool)->Res<(Vec<u8>,String)>{
        if !["/v1/state","/v1/search","/v1/image","/v1/file","/v1/media","/v1/media_chunk","/v1/visibility"].contains(&route)||!body["allowed_roots"].is_array(){return Err("Read-only scoped request required".into());}
        if cancel.load(Ordering::Relaxed){return Err("Request cancelled".into());}
        let mut body=body.clone();body["__public_scope"]=json!(true);
        if route=="/v1/visibility"{let dir=self.images.lock().map_err(err)?.lib.dir.clone();return Ok((serde_json::to_vec(&crate::media::visibility(&dir,&body)?).map_err(err)?,"application/json".into()));}
        if route=="/v1/media"{let mut images=self.images.lock().map_err(err)?;images.refresh()?;return Ok((serde_json::to_vec(&crate::media::list(&images.lib,&images.home,&body)?).map_err(err)?,"application/json".into()));}
        if route=="/v1/media_chunk"{let item=self.media_item(&body)?;return Ok((crate::media::chunk(&item,&body)?,crate::media::mime(&item.path).into()));}
        if route=="/v1/image"||route=="/v1/file"{let allowed=grants(&body)?.ok_or("Scoped request required")?;let raw=PathBuf::from(body["path"].as_str().ok_or("Missing published path")?);body["path"]=json!(crate::server_paths::scoped(&raw,&allowed)?);let job=self.images.lock().map_err(err)?.image_job(route,&body)?;return job.run_scoped(&allowed,cancel);}
        if route=="/v1/state" {
            return lock_request(&self.status,cancel)?.response(&body,cancel);
        }
        let mut core=lock_request(&self.core,cancel)?;
        if route=="/v1/search"{core.refresh()?;let mut scope=self.scope.lock().map_err(err)?;let stamp=format!("{}:{}:{}:{}",core.stamp,body["allowed_roots"],crate::folder_labels::load(&core.data)?.revision,ContentLevel::from_request(&body) as u8);if *scope!=stamp{core.engine=Engine::new(&self.assets,&core.home.join("data"))?;*scope=stamp;}}
        core.request(route,&body,cancel)
    }
    pub fn media_item(&self,body:&Value)->Res<crate::media::Item>{let mut images=self.images.lock().map_err(err)?;images.refresh()?;crate::media::item(&images.lib,&images.home,body)}
    pub fn report_useless_page(&self, report: crate::useless_pages::Report, roots: &[PathBuf], level: ContentLevel) -> Res<()> {
        let mut images = self.images.lock().map_err(err)?;
        images.refresh()?;
        crate::useless_pages::apply_reports(&images.home, &images.lib, &[report], level, Some(roots)).map(|_| ())
    }
    pub(crate) fn pdf_download(&self, path: &Path, level: ContentLevel, roots: &[PathBuf], cancel: &AtomicBool) -> Res<PdfDownload> {
        let job = self.images.lock().map_err(err)?.pdf_job(path, level, Some(roots))?;
        job.open_pdf_download(Some(roots), cancel)
    }
    pub(crate) fn check_pdf_download(&self, path: &Path, level: ContentLevel, roots: &[PathBuf]) -> Res<()> {
        self.images.lock().map_err(err)?.pdf_job(path, level, Some(roots)).map(|_| ())
    }
    pub fn uploaded_reference(&self,digest:&str,roots:&[PathBuf])->Res<Option<PathBuf>>{
        self.uploaded_reference_cancellable(digest,roots,ContentLevel::Standard,&AtomicBool::new(false))
    }
    pub fn uploaded_reference_cancellable(&self,digest:&str,roots:&[PathBuf],level:ContentLevel,cancel:&AtomicBool)->Res<Option<PathBuf>>{
        let mut core=lock_request(&self.core,cancel)?;core.refresh()?;
        let labels = crate::folder_labels::load(&core.data)?;
        for record in core.lib.roots.iter().flat_map(|r|&r.records){if record.kind=="image"&&record.hash==digest&&labels.content_level(&record.path)<=level&&roots.iter().any(|root|under(&record.path,root)){
            crate::server_paths::no_links(&record.path)?;let path=canonical(&record.path)?;if roots.iter().any(|root|under(&path,root))&&!under(&path,&core.home.join("data"))&&std::fs::metadata(&path).map_err(err)?.len()==record.size&&file_hash(&path)?==digest{return Ok(Some(path));}
        }}Ok(None)
    }
}
fn lock_request<'a,T>(mutex:&'a std::sync::Mutex<T>,cancel:&AtomicBool)->Res<std::sync::MutexGuard<'a,T>>{
    loop {
        if cancel.load(Ordering::Relaxed){return Err("Request cancelled".into());}
        match mutex.try_lock(){
            Ok(guard)=>return Ok(guard),
            Err(std::sync::TryLockError::Poisoned(error))=>return Err(err(error)),
            Err(std::sync::TryLockError::WouldBlock)=>thread::sleep(Duration::from_millis(5)),
        }
    }
}
struct StatusCatalog {lib:Arc<Library>,stamp:String,home:PathBuf,cache:StateCache}
impl StatusCatalog {
    fn response(&mut self,value:&Value,cancel:&AtomicBool)->Res<(Vec<u8>,String)> {
        let roots=grants(value)?;
        let level=ContentLevel::from_request(value);
        let path=self.lib.dir.join("catalog.json");
        let stamp=if path.is_file(){file_hash(&path)?}else{String::new()};
        if stamp!=self.stamp {
            self.lib=Arc::new(self.lib.reload()?);
            self.stamp=self.lib.reader_stamp.clone().unwrap_or(stamp);
            self.cache.0.clear();
        }
        let state=self.cache.state(&self.lib,&self.stamp,&self.home,&roots,cancel,level)?;
        Ok((serde_json::to_vec(&state).map_err(err)?,"application/json".into()))
    }
}
impl Core {
    fn refresh(&mut self)->Res<()> {
        let current=if self.data.join("catalog.json").is_file(){file_hash(&self.data.join("catalog.json"))?}else{String::new()};
        if current!=self.stamp {let lib=self.lib.reload()?;self.stamp=lib.reader_stamp.clone().unwrap_or(current);self.lib=Arc::new(lib);self.rankings.clear();}Ok(())
    }
}
#[derive(Default)]
struct StateCache(HashMap<String,Value>);
impl StateCache {
    fn state(&mut self,lib:&Library,stamp:&str,home:&Path,roots:&Option<Vec<PathBuf>>,cancel:&AtomicBool,level:ContentLevel)->Res<Value> {
        // Include settings in the key so owner controls update without a catalog publish.
        let settings_stamp = std::fs::read(home.join("data/settings.json")).map(|v|hash(&v)).unwrap_or_default();
        let labels=crate::folder_labels::load(&lib.dir)?;
        let cache_key = format!("{}:{}:{}:{}",serde_json::to_string(roots).unwrap_or_default(),settings_stamp,labels.revision,level as u8);
        let mut state=if let Some(state)=self.0.get(&cache_key){state.clone()}else{
            let state=Self::compute_state(lib,stamp,home,roots,cancel,level,&labels)?;
            if self.0.len()>=32 {self.0.clear();}
            self.0.insert(cache_key,state.clone());
            state
        };
        state["spicy_warning"]=json!(crate::spicy_warning::load(home)?);
        Ok(state)
    }
    fn compute_state(lib:&Library,stamp:&str,home:&Path,roots:&Option<Vec<PathBuf>>,cancel:&AtomicBool,level:ContentLevel,labels:&crate::folder_labels::Labels)->Res<Value> {
        let settings:Value=read_json(&home.join("data/settings.json")).unwrap_or_default();
        let label_lookup = labels.lookup();
        let summary=metadata::build(lib,roots,cancel,&label_lookup,level)?;
        let folders=summary.folders.iter().map(|folder|json!({
            "path":folder.path,"files":folder.files,"depth":folder.depth,
            "direct_pdfs":summary.direct_pdfs.get(&key(&folder.path)).copied().unwrap_or(0),
            "file_types":summary.folder_kinds.get(&key(&folder.path))
        })).collect::<Vec<_>>();
        let(kinds,vectors,files,restricted,infos)=(summary.kinds,summary.vectors,summary.files,summary.folders,summary.infos);
        let infos=infos.iter().map(|info|{let mut row=serde_json::to_value(info).unwrap_or_default();
            row["index_bytes"]=json!(info.index_bytes);row["source_bytes"]=json!(info.source_bytes);row}).collect::<Vec<_>>();
        let visible_labels = restricted.iter().filter_map(|folder| {
            let path_key = key(&folder.path);
            let label = label_lookup.inherited(&path_key);
            (label != crate::folder_labels::Label::default()).then_some((path_key, label))
        }).collect::<std::collections::BTreeMap<_,_>>();
        Ok(json!({"library_id":hash(key(&lib.dir).as_bytes()),"folder_labels":visible_labels,"label_revision":labels.revision,"show_spicy":level>=ContentLevel::Spicy,"content_level":level as u8,"protocol":1,"search_composition":3,"general_negative":true,"name_lookup":true,"pdf_scope":true,"folder_analysis":1,"generation_key":lib.generation.to_string(),"permission_stamp":hash(format!("{}:{}:{}",serde_json::to_string(roots).unwrap_or_default(),labels.revision,level as u8).as_bytes()),"generation":lib.generation,"catalog_sha256":stamp,"dimension":lib.dimension,
            "index_read_only":lib.reader_stamp.is_some(),"locked":vectors>0,"roots":infos,"folders":folders,"files":files,"vectors":vectors,"kinds":kinds,
            "library":if roots.is_none(){Some(display_path(&lib.dir))}else{None},"host":if roots.is_none(){std::env::var("COMPUTERNAME").unwrap_or_default()}else{String::new()},
            "media_support":1,"index_kinds":crate::preferences::index_kinds(&home.join("data/settings.json")),
            "prepare_workers":crate::preferences::preparation_workers(&settings),"max_prepare_workers":crate::image_pipeline::maximum_workers(),
            "version":env!("CARGO_PKG_VERSION")}))
    }
}
impl Core {
    fn public_reference(&self,target:&Path,roots:&Option<Vec<PathBuf>>,cancel:&AtomicBool)->Res<std::fs::File>{
        let record=self.lib.roots.iter().flat_map(|r|&r.records).find(|r|key(&r.path)==key(target)&&r.kind=="image").ok_or("Indexed image reference required")?;
        if record.size>crate::pdf::MAX_SOURCE_BYTES{return Err("Indexed reference exceeds the public limit".into());}
        let(mut file,actual)=crate::platform::locked_source(target)?;
        if key(&actual)!=key(target)||!permitted(&actual,roots)||file.metadata().map_err(err)?.len()!=record.size{return Err("Indexed image reference changed".into());}
        if crate::sha256::reader(&mut file,Some(cancel),"Reference cancelled")?!=record.hash{return Err("Indexed image reference changed".into());}Ok(file)
    }
    fn request(&mut self,route:&str,v:&Value,stop:&AtomicBool)->Res<(Vec<u8>,String)>{
        if route=="/v1/browser_search"{
            let payload=crate::server_requests::bridge_search(v)?;
            let (bytes,_)=self.request("/v1/search",&payload,stop)?;
            let results=crate::server_web::browser_results(serde_json::from_slice(&bytes).map_err(err)?);
            return Ok((serde_json::to_vec(&results).map_err(err)?,"application/json".into()));
        }
        self.refresh()?;let allowed=grants(v)?;let revision=crate::folder_labels::load(&self.data)?.revision;
        let result=match route {
            #[cfg(feature = "dev-index-reader")]
            "/v1/useless_pages_import" => {
                if allowed.is_some() || self.lib.reader_stamp.is_none() || v["catalog_sha256"].as_str() != Some(self.stamp.as_str()) {
                    return Err("Import requires the exact catalog fingerprint of the current DEV read-only library".into());
                }
                let items = v["reports"].as_array().filter(|items| !items.is_empty() && items.len() <= 50_000)
                    .ok_or("Provide between 1 and 50,000 reviewed items")?;
                let reports = items.iter().cloned().map(serde_json::from_value)
                    .collect::<Result<Vec<crate::useless_pages::Report>, _>>().map_err(err)?;
                if reports.iter().any(|report| report.sha256.as_deref().is_none_or(|digest| {
                    digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                })) {
                    return Err("Each reviewed item requires its indexed SHA-256".into());
                }
                let added = crate::useless_pages::apply_reports(&self.home, &self.lib, &reports, ContentLevel::Standard, None)?;
                json!({"reported":reports.len(),"added":added,"catalog_sha256":self.stamp})
            },
            "/v1/match"=>{
                if allowed.is_some(){return Err("Owner access required".into());}
                let encode=|item:&Value|->Res<Vec<f64>>{let bytes=blob(item,"base64")?.ok_or("Choose an image")?;
                    let (mime,bytes)=crate::rpc::prepared_bytes(&bytes)?;self.api.prepared_image_cancellable(&mime,&bytes,stop)};
                let image=encode(&v["image"])?;let mut results=Vec::new();
                if let Some(texts)=v["texts"].as_array(){for text in texts.iter().take(20){let text=text.as_str().ok_or("Invalid text")?;
                    if text.len()>16384{return Err("Comparison text is too long".into());}
                    let vector=self.api.text(text)?;results.push(json!({"kind":"text","text":text,"pct":100.0*dot(&image,&vector)}));}}
                if let Some(images)=v["images"].as_array(){for (index,item) in images.iter().take(10).enumerate(){let vector=encode(item)?;
                    results.push(json!({"kind":"image","name":item["name"],"idx":index,"pct":100.0*dot(&image,&vector)}));}}
                results.sort_by(|a,b|b["pct"].as_f64().unwrap_or(0.0).total_cmp(&a["pct"].as_f64().unwrap_or(0.0)));
                json!({"count":results.len(),"results":results})
            },
            "/v1/search"|"/v1/folders"=>{
                let mut q:Query=serde_json::from_value(v["query"].clone()).map_err(err)?;
                crate::useless_pages::apply_to_query(&self.home, &self.data, &mut q)?;
                if route=="/v1/folders"&&v["mode"]=="similarity"{q.text.clear();q.negative.clear();q.image=None;q.ignore_image=None;q.composition=None;}
                if q.text.len()>65536||q.negative.len()>65536||![q.strength,q.image_weight,q.negative_weight,q.ignore_weight].iter().all(|x|x.is_finite())
                    || !(0.0..=1.0).contains(&q.strength)||!(0.0..=1.0).contains(&q.image_weight)
                    || !(0.0..=2.0).contains(&q.negative_weight)||!(0.0..=2.0).contains(&q.ignore_weight)
                    || !["similarity","style","subject","pose","viewpoint","composition","color","lighting"].contains(&q.aspect.as_str())
                    || !["baseline","current","contrastive"].contains(&q.method.as_str()) {return Err("Invalid search controls".into());}
                let mut _public_sources=Vec::new();let mut public_paths=HashSet::new();
                for p in [&mut q.image,&mut q.ignore_image] {if let Some(path)=p {
                    let resolved=canonical(path)?;
                    if (crate::folder_labels::load(&self.data)?.content_level(&resolved) > ContentLevel::from_request(v))||!permitted(&resolved,&allowed)||!self.lib.roots.iter().any(|r|r.records.iter().any(|r|key(&r.path)==key(&resolved))){return Err("Reference file is not in the permitted index".into());}if v["__public_scope"]==true&&public_paths.insert(key(&resolved)){_public_sources.push(self.public_reference(&resolved,&allowed,stop)?);}*path=resolved;
                }}
                if let Some(composition)=&mut q.composition {
                    composition.validate()?;
                    for cue in composition.positive.iter_mut().chain(&mut composition.negative){if let Some(path)=&mut cue.path{
                        let resolved=canonical(path)?;
                        if (crate::folder_labels::load(&self.data)?.content_level(&resolved) > ContentLevel::from_request(v))||!permitted(&resolved,&allowed)||!self.lib.roots.iter().any(|r|r.records.iter().any(|r|key(&r.path)==key(&resolved))){return Err("Reference file is not in the permitted index".into());}if v["__public_scope"]==true&&public_paths.insert(key(&resolved)){_public_sources.push(self.public_reference(&resolved,&allowed,stop)?);}*path=resolved;
                    }}
                }
                q.set_content_level(ContentLevel::from_request(v));
                q.permission_roots=allowed;
                let pdf_count = q.included_pdfs.len() + q.excluded_pdfs.len();
                if pdf_count > 512 {
                    return Err("Too many PDF scope choices".into());
                }
                for root in q.roots.iter_mut().chain(q.excluded_roots.iter_mut()).chain(q.only_folder.iter_mut())
                    .chain(&mut q.included_pdfs).chain(&mut q.excluded_pdfs)
                {
                    *root=scope_path(root)?;
                }
                let uploaded=blob(v,"image_base64")?;let ignored=blob(v,"ignore_base64")?;
                if route=="/v1/folders"{
                    let mut request:crate::folder_map::Request=serde_json::from_value(v.clone()).map_err(err)?;request.query=q;
                    if let Some(base)=&mut request.base{*base=scope_path(base)?;}
                    let mut report=crate::folder_map::analyze(&self.lib,&mut self.engine,&self.api,&request,uploaded.as_deref(),ignored.as_deref(),stop,&|_|{})?;
                    if request.query.ignore_useless_pages {
                        crate::useless_pages::ensure_current(&self.home, &self.data, request.query.useless_revision())?;
                    }
                    report.catalog_sha256=self.stamp.clone();return Ok((serde_json::to_vec(&report).map_err(err)?,"application/json".into()));
                }
                let offset=usize::try_from(v["offset"].as_u64().unwrap_or(0)).map_err(err)?;
                let limit=v["limit"].as_u64().unwrap_or(1000).clamp(1,1000) as usize;
                if let Some(expected)=v["expected_generation"].as_str(){
                    if expected!=self.lib.generation.to_string(){return Err("Library changed during pagination; repeat the search".into());}
                }
                // A page is a slice of the same authorized ranking. Hash normalized grants
                // separately because their canonical paths can change while the JSON stays equal.
                let mut controls=serde_json::to_value(&q).map_err(err)?;
                if let Some(kinds)=controls["kinds"].as_array_mut(){kinds.sort_by(|a,b|a.as_str().cmp(&b.as_str()));}
                let signature=hash(&serde_json::to_vec(&(
                    &self.stamp,revision,q.useless_revision(),&q.permission_roots,&controls,&v["allowed_roots"],
                    &v["__public_scope"],&v["image_base64"],&v["ignore_base64"]
                )).map_err(err)?);
                let cached=self.rankings.iter().position(|entry|entry.signature==signature);
                // Restart page-zero reference searches to account for changes to source images.
                let has_reference=q.image.is_some() || q.ignore_image.is_some() || q.composition.as_ref().is_some_and(|c|c.positive.iter().chain(&c.negative).any(|cue|cue.path.is_some()));
                if let Some(pos)=cached.filter(|_|offset!=0 || !has_reference){
                    let ranking=self.rankings.remove(pos).unwrap();
                    self.rankings.push_front(ranking);
                } else {
                let hits=if v["__public_scope"]==true {
                    // Scope before vector reuse, feature caching or scoring. The public
                    // service resets its bounded engine cache when account scope changes.
                    let mut scoped=self.lib.snapshot();for root in &mut scoped.roots{root.records.retain(|r|permitted(&r.path,&q.permission_roots));}scoped.roots.retain(|r|!r.records.is_empty());
                    self.engine.search_uploaded(&self.api,&scoped,&q,uploaded.as_deref(),ignored.as_deref(),stop,&|_|{})?
                }else{self.engine.search_uploaded(&self.api,&self.lib,&q,uploaded.as_deref(),ignored.as_deref(),stop,&|_|{})?};
                    let mut folders=std::collections::BTreeSet::new();
                    if q.name_query.is_some(){for hit in &hits{let mut path=hit.path.parent();while let Some(parent)=path{if !permitted(parent,&q.permission_roots){break;}folders.insert(parent.to_path_buf());path=parent.parent();}}}
                    let ranked=Ranking::new(signature,hits,folders);
                    self.rankings.retain(|e|e.signature!=ranked.signature && (ranked.small || e.small));
                    self.rankings.truncate(2);
                    self.rankings.push_front(ranked);
                }
                if crate::folder_labels::load(&self.data)?.revision != revision {
                    return Err("Content visibility changed; repeat the search".into());
                }
                if q.ignore_useless_pages {
                    crate::useless_pages::ensure_current(&self.home, &self.data, q.useless_revision())?;
                }
                let Ranking{hits,folders,..}=self.rankings.front().unwrap();
                let first=offset.min(hits.len());
                let end=first.saturating_add(limit).min(hits.len());
                json!({"generation":self.lib.generation,"generation_key":self.lib.generation.to_string(),"hits":&hits[first..end],"count":hits.len(),"more":end<hits.len(),"name_folders":folders})
            },
            _=>return Err("Unknown native API route".into()),
        };if revision!=crate::folder_labels::load(&self.data)?.revision{return Err("Folder visibility changed; refresh and search again".into());}Ok((serde_json::to_vec(&result).map_err(err)?,"application/json".into()))
    }
}
struct ImageJob{policy:(PathBuf,ContentLevel),target:PathBuf,size:u64,hash:String,page:Option<u32>,video_ms:Option<u64>,large:bool,strip:bool,lossless:bool,original:bool,photo_view:bool,cache:PathBuf}
#[path = "pdf_preview_source.rs"]
mod pdf_preview_source;

struct VerifiedImageSource {
    file: std::fs::File,
    path: PathBuf,
}
pub(crate) struct PdfDownload {
    pub(crate) file: std::fs::File,
    pub(crate) path: PathBuf,
    pub(crate) size: u64,
}
fn check_preview_visibility(policy: &(PathBuf,ContentLevel), target: &Path) -> Res<()> {
    if crate::folder_labels::load(&policy.0)?.content_level(target) > policy.1 {
        return Err("Preview is unavailable".into());
    }
    Ok(())
}
impl ImageJob{fn run(self,cancel:&AtomicBool)->Res<(Vec<u8>,String)>{let policy=self.policy.clone();let target=self.target.clone();check_preview_visibility(&policy,&target)?;let result=self.run_inner(cancel);check_preview_visibility(&policy,&target)?;result}
fn open_pdf_download(self, roots: Option<&[PathBuf]>, cancel: &AtomicBool) -> Res<PdfDownload> {
    use std::io::{Seek, SeekFrom};
    if self.size == 0 || self.size > crate::pdf::MAX_SOURCE_BYTES { return Err("PDF exceeds the source size limit".into()); }
    let VerifiedImageSource { mut file, path } = self.verified_source(roots, cancel)?;
    check_preview_visibility(&self.policy, &path)?;
    file.seek(SeekFrom::Start(0)).map_err(err)?;
    Ok(PdfDownload { file, path, size: self.size })
}
fn preview_side(&self) -> u32 {
    use crate::previews::{LARGE_SIDE, PDF_LOSSLESS_SIDE, PDF_READING_SIDE, STRIP_SIDE, THUMB_SIDE};
    match (self.strip, self.large, self.page, self.lossless) {
        (true, _, _, _) => STRIP_SIDE,
        (_, true, Some(_), true) => PDF_LOSSLESS_SIDE,
        (_, true, Some(_), false) => PDF_READING_SIDE,
        (_, true, None, _) => LARGE_SIDE,
        _ => THUMB_SIDE,
    }
}
fn run_inner(self,cancel:&AtomicBool)->Res<(Vec<u8>,String)>{
    if self.original{return self.read_original(None,cancel);}
    let source=self.verified_source(None,cancel)?;
    let actual=&source.path;
    let side = self.preview_side();
    let bytes=if let Some(ms)=self.video_ms{crate::public_upload::video_preview(actual,ms,cancel)?}else if self.page.is_some(){crate::public_upload::preview(actual,self.page,side,&self.cache,self.large,cancel)?}else{crate::previews::wire(actual,self.page,side,&self.cache)?};
    let ctype=crate::previews::content_type(&bytes).into();Ok((bytes,ctype))
}
fn run_scoped(self,roots:&[PathBuf],cancel:&AtomicBool)->Res<(Vec<u8>,String)>{let policy=self.policy.clone();let target=self.target.clone();check_preview_visibility(&policy,&target)?;let result=self.run_scoped_inner(roots,cancel);check_preview_visibility(&policy,&target)?;result}
fn run_scoped_inner(self,roots:&[PathBuf],cancel:&AtomicBool)->Res<(Vec<u8>,String)>{
    if self.original{return self.read_original(Some(roots),cancel);}
    if self.size>crate::pdf::MAX_SOURCE_BYTES{return Err("Indexed source exceeds the public access limit".into());}
    let source=self.verified_source(Some(roots),cancel)?;
    let actual=&source.path;
    let side = self.preview_side();
    let result=if let Some(ms)=self.video_ms{crate::public_upload::video_preview(actual,ms,cancel)?}else{crate::public_upload::preview(actual,self.page,side,&self.cache,self.large,cancel)?};
    drop(source);let ctype=crate::previews::content_type(&result).into();Ok((result,ctype))
}

fn verified_source(&self, roots:Option<&[PathBuf]>, cancel:&AtomicBool)->Res<VerifiedImageSource>{
    let(mut file,actual)=crate::platform::locked_source(&self.target)?;
    if key(&actual)!=key(&self.target)||roots.is_some_and(|r|!r.iter().any(|p|under(&actual,p)))||file.metadata().map_err(err)?.len()!=self.size{return Err("The permitted source changed".into());}
    if (self.original || self.page.is_some()) && crate::pdf::is_pdf(&actual) {
        pdf_preview_source::verify(&mut file, &actual, &self.hash, cancel, !self.original)?;
    } else {
        pdf_preview_source::verify_hash(&mut file, &self.hash, cancel)?;
    }
    Ok(VerifiedImageSource { file, path: actual })
}
fn read_original(&self,roots:Option<&[PathBuf]>,cancel:&AtomicBool)->Res<(Vec<u8>,String)>{
    use std::io::{Seek,SeekFrom};
    if self.size>64*1024*1024{return Err("Original exceeds the 64 MiB download limit".into());}
    let VerifiedImageSource { mut file, .. } = self.verified_source(roots,cancel)?;
    file.seek(SeekFrom::Start(0)).map_err(err)?;
    let mut bytes=Vec::with_capacity(self.size as usize);
    file.take(self.size).read_to_end(&mut bytes).map_err(err)?;
    let mime=match image::guess_format(&bytes).ok(){
        Some(image::ImageFormat::Png)=>"image/png",Some(image::ImageFormat::Jpeg)=>"image/jpeg",
        Some(image::ImageFormat::WebP)=>"image/webp",Some(image::ImageFormat::Gif)=>"image/gif",
        Some(image::ImageFormat::Bmp)=>"image/bmp",Some(image::ImageFormat::Ico)=>"image/x-icon",
        Some(image::ImageFormat::Tiff)=>"image/tiff",_=>"application/octet-stream"
    };
    if self.photo_view && matches!(image::guess_format(&bytes),Ok(image::ImageFormat::Pnm|image::ImageFormat::Tiff)){
        // Browsers cannot display every indexed image format. Render the original
        // dimensions for the viewer; ordinary file downloads retain source bytes.
        let mut reader=image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().map_err(err)?;
        let mut limits=image::Limits::default();
        limits.max_alloc=Some(256<<20);
        reader.limits(limits);
        let frame=reader.decode().map_err(err)?;
        let mut png=std::io::Cursor::new(Vec::new());
        frame.write_to(&mut png,image::ImageFormat::Png).map_err(err)?;
        return Ok((png.into_inner(),"image/png".into()));
    }
    Ok((bytes,mime.into()))
}
}
#[derive(Clone)]
pub(crate) struct LocalViewer {
    core: Arc<std::sync::Mutex<Core>>,
    images: Arc<std::sync::Mutex<ImageCatalog>>,
    status: Arc<std::sync::Mutex<StatusCatalog>>,
}
impl LocalViewer {
    pub(crate) fn library(&self)->Res<PathBuf>{Ok(self.images.lock().map_err(err)?.lib.dir.clone())}
    pub(crate) fn media(&self, value:&Value)->Res<crate::media::Item>{
        let mut catalog=self.images.lock().map_err(err)?;
        catalog.refresh()?;
        crate::media::item(&catalog.lib,&catalog.home,value)
    }
    pub(crate) fn pdf_download(&self, path: &Path, level: ContentLevel, cancel: &AtomicBool) -> Res<PdfDownload> {
        let job = self.images.lock().map_err(err)?.pdf_job(path, level, None)?;
        job.open_pdf_download(None, cancel)
    }
    pub(crate) fn check_pdf_download(&self, path: &Path, level: ContentLevel) -> Res<()> {
        self.images.lock().map_err(err)?.pdf_job(path, level, None).map(|_| ())
    }
    pub(crate) fn report_useless_page(&self, report: crate::useless_pages::Report, level: ContentLevel) -> Res<()> {
        let mut images = self.images.lock().map_err(err)?;
        images.refresh()?;
        crate::useless_pages::apply_reports(&images.home, &images.lib, &[report], level, None).map(|_| ())
    }
    pub(crate) fn read(&self, route:&str, value:&Value, stop:&AtomicBool)->Res<(Vec<u8>,String)>{
        match route {
            "/v1/image"|"/v1/file"=>{
                let job=self.images.lock().map_err(err)?.image_job(route,value)?;
                job.run(stop)
            }
            "/v1/media_chunk"=>{let item=self.media(value)?;Ok((crate::media::chunk(&item,value)?,crate::media::mime(&item.path).into()))}
            "/v1/media"=>{
                let mut catalog=self.images.lock().map_err(err)?;
                catalog.refresh()?;
                Ok((serde_json::to_vec(&crate::media::list(&catalog.lib,&catalog.home,value)?).map_err(err)?,"application/json".into()))
            }
            "/v1/visibility"=>Ok((serde_json::to_vec(&crate::media::visibility(&self.library()?,value)?).map_err(err)?,"application/json".into())),
            "/v1/state"=>lock_request(&self.status,stop)?.response(value,stop),
            "/v1/search"|"/v1/folders"|"/v1/browser_search"=>self.core.lock().map_err(err)?.request(route,value,stop),
            _=>Err("Viewer route unavailable".into())
        }
    }
}
pub fn start(home:&Path,lib:Library,assets:&Path,api:&Api,closing:Arc<AtomicBool>,operation_cancel:Arc<AtomicBool>,action:impl Fn(Value)->Res<Value>+Send+Sync+'static)->Res<Host>{
    let listener=TcpListener::bind("127.0.0.1:0").map_err(err)?;let address=listener.local_addr().map_err(err)?;
    let mut random=[0u8;32];if unsafe{BCryptGenRandom(std::ptr::null_mut(),random.as_mut_ptr(),32,2)}<0{return Err("Cannot generate API key".into());}
    let key=random.iter().map(|x|format!("{x:02x}")).collect::<String>();
    let descriptor=home.join("data/native-api.json");
    let data=lib.dir.clone();let stamp=initial_catalog_stamp(&lib);
    let lib=Arc::new(lib);
    let images=Arc::new(std::sync::Mutex::new(ImageCatalog{lib:lib.clone(),stamp:stamp.clone(),home:home.into(),records:None}));
    let status=Arc::new(std::sync::Mutex::new(StatusCatalog{lib:lib.clone(),stamp:stamp.clone(),home:home.into(),cache:StateCache::default()}));
    let core=Core{lib,stamp,rankings:Default::default(),engine:Engine::new(assets,&home.join("data"))?,api:api.clone(),data:data.clone(),home:home.into()};
    save_json(&descriptor,&json!({"protocol":1,"browser_search":true,"url":format!("http://{}",listener.local_addr().map_err(err)?),"key":key,"pid":std::process::id(),"library":data}))?;
    let stop=Arc::new(AtomicBool::new(false));let stopped=stop.clone();let secret=key.clone();
    let core=Arc::new(std::sync::Mutex::new(core));let action=Arc::new(action);
    let viewer=LocalViewer{core:core.clone(),images:images.clone(),status};
    let local=viewer.clone();
    let thread=thread::spawn(move||{let mut requests:Vec<thread::JoinHandle<()>>=vec![];
        while !stopped.load(Ordering::Relaxed)&&!closing.load(Ordering::Relaxed){
            match listener.accept(){Ok((mut stream,peer))=>{
                if stopped.load(Ordering::Relaxed)||closing.load(Ordering::Relaxed){break;}
                requests.retain(|t|!t.is_finished());
                if requests.len()>=6 {let _=stream.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");continue;}
                let secret=secret.clone();let core=core.clone();let local=local.clone();let action=action.clone();let closing=closing.clone();let operation_cancel=operation_cancel.clone();
                requests.push(thread::spawn(move||{
                // Windows accept inherits nonblocking mode. Parsing complete HTTP bodies needs blocking I/O with the existing deadlines.
                if stream.set_nonblocking(false).is_err(){return;}
                let _=stream.set_read_timeout(Some(Duration::from_secs(10)));let _=stream.set_write_timeout(Some(Duration::from_secs(30)));
                let result=(||->Res<(Vec<u8>,String)>{
                    if !peer.ip().is_loopback(){return Err("Loopback bridge only".into());}
                    let (route,body)=read_request(&mut stream,&secret)?;
                    if route=="/v1/cancel"{if grants(&body)?.is_some(){return Err("Owner access required".into());}
                        operation_cancel.store(true,Ordering::Relaxed);return Ok((b"{\"ok\":true}".to_vec(),"application/json".into()));}
                    if route=="/v1/action" {if grants(&body)?.is_some(){return Err("Owner access required".into());}
                        return Ok((serde_json::to_vec(&action(body["action"].clone())?).map_err(err)?,"application/json".into()));}
                    if matches!(route.as_str(),"/v1/state"|"/v1/visibility"|"/v1/media"|"/v1/media_chunk"|"/v1/image"|"/v1/file"){return local.read(&route,&body,&closing);}
                    core.lock().map_err(err)?.request(&route,&body,&closing)
                })();
                let (status,bytes,ctype)=match result{Ok((b,t))=>(200,b,t),Err(e)=>(400,json!({"error":e}).to_string().into_bytes(),"application/json".into())};
                let header=format!("HTTP/1.1 {status} Result\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",bytes.len());
                let _=stream.write_all(header.as_bytes()).and_then(|_|stream.write_all(&bytes));
                }));
            },Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(_)=>break}
        }
        for request in requests {let _=request.join();}
    });Ok(Host{viewer,stop,thread:Some(thread),address,descriptor,key})
}
fn read_request(stream:&mut TcpStream,key:&str)->Res<(String,Value)>{
    let mut bytes=vec![];let mut b=[0u8;4096];let header_end=loop {
        let n=stream.read(&mut b).map_err(err)?;if n==0{return Err("Incomplete request".into());}bytes.extend_from_slice(&b[..n]);
        if let Some(i)=bytes.windows(4).position(|x|x==b"\r\n\r\n"){if i>16384{return Err("Headers too large".into());}break i+4;}
        if bytes.len()>16384{return Err("Headers too large".into());}
    };
    let head=std::str::from_utf8(&bytes[..header_end]).map_err(err)?;
    let mut lines=head.split("\r\n");let request=lines.next().unwrap_or("").split_whitespace().collect::<Vec<_>>();
    if request.len()!=3||request[0]!="POST"||request[2]!="HTTP/1.1"{return Err("POST JSON required".into());}
    let route=request[1].to_string();let mut headers=HashMap::new();
    for line in lines.filter(|s|!s.is_empty()){let (k,v)=line.split_once(':').ok_or("Invalid header")?;if headers.insert(k.to_ascii_lowercase(),v.trim()).is_some(){return Err("Duplicate header".into());}}
    if headers.contains_key("transfer-encoding")||headers.get("authorization")!=Some(&format!("Bearer {key}").as_str()) {return Err("Unauthorized bridge request".into());}
    let length=headers.get("content-length").ok_or("Content-Length required")?.parse::<usize>().map_err(err)?;
    if length>72*1024*1024{return Err("Body too large".into());}
    while bytes.len()<header_end+length {let n=stream.read(&mut b).map_err(err)?;if n==0{return Err("Incomplete body".into());}bytes.extend_from_slice(&b[..n]);}
    Ok((route,serde_json::from_slice(&bytes[header_end..header_end+length]).map_err(err)?))
}
