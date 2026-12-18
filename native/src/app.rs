use crate::{
    Options, platform,
    folder_labels::Label,
    index_schedule::{self, ScheduleBook, ScheduledResult, Schedules, TimerMode},
    preferences::GuiSettings,
    runtime,
    search::{Engine, Hit, Query},
    store::{Cleanup, IndexProgress, Library, RootInfo, SearchFolder, Stats},
    util::*,
};
use eframe::egui::{self, Color32, RichText, Vec2};
#[path="approved_composer.rs"] mod composer_ui;
#[path="media_ui.rs"] mod media_ui;
#[path="cobalt_ui_checks.rs"] mod cobalt_ui_checks;
#[path="approved_map.rs"] mod approved_map;
#[path="server_ui.rs"] mod server_ui;
#[path="spicy_warning_ui.rs"] mod spicy_warning_ui;
#[path="useless_ui.rs"] mod useless_ui;
#[path="folder_map_ui.rs"] mod folder_analysis_ui;
#[path="index_schedule_ui.rs"] mod index_schedule_ui;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
#[derive(Clone, Debug)]
struct FolderLabelEdit {
    path: PathBuf,
    saved: Label,
    draft: Label,
}

#[derive(Debug)]
enum Command {
    ApiAction(serde_json::Value, mpsc::Sender<Res<serde_json::Value>>),
    Index(Vec<PathBuf>, HashSet<String>),
    IndexWithLabels(FolderLabelEdit, HashSet<String>),
    Labels { path: PathBuf, label: Label, expected: Label, library_editor: bool },
    ReportUseless {
        path: PathBuf,
        page: Option<u32>,
        level: crate::folder_labels::ContentLevel,
        reply: mpsc::Sender<Res<()>>,
    },
    Media(serde_json::Value,mpsc::Sender<Res<serde_json::Value>>),
    Verify(Vec<PathBuf>, HashSet<String>),
    SetIndexSchedule { path: PathBuf, mode: TimerMode },
    PreparationWorkers(usize),
    Remove(PathBuf),
    Dimension(usize),
    CleanupSnapshots,
    Shutdown,
}
enum SearchTask { Images(Query), Folders(u64,crate::folder_map::Request), PdfPicker(u64, Query) }
enum WorkerReply { Hits(Res<Vec<Hit>>), Folders(u64,Res<crate::folder_map::Report>), PdfPicker(u64, Res<Vec<Hit>>) }
enum Event {
    FolderLabels(crate::folder_labels::Labels),
    SpicyWarning(String),
    VisibilityChanged,
    MapLabelSaveFinished,
    LibraryLabelSaveFinished,
    Catalog(u128),
    FolderMap(u64,Res<crate::folder_map::Report>),
    FolderMapStatus(u64,String),
    PdfPicker(u64, Res<Vec<Hit>>),
    RemoteAccess { owner: bool, can_mark_useless_pages: bool },
    Status(String),
    ServerSource(server_ui::Source),
    Ready(String, PathBuf),
    Roots(Vec<RootInfo>),
    Folders(Vec<SearchFolder>),
    Dimension(usize, bool),
    Hits(Vec<Hit>),
    Done(String),
    Error(String),
    Stopped,
    IndexStatus(String),
    IndexProgress(IndexProgress),
    IndexSchedules(Schedules),
    IndexScheduleNotice(String),
    IndexScheduleEditFinished(PathBuf),
    ScheduledIndexStarted(String),
    ScheduledIndexFinished(Res<String>),
    CleanupFinished(Res<Cleanup>),
    SearchStatus(String),
    SearchError(String),
}
fn library_state(tx: &mpsc::Sender<Event>, lib: &Library) {
    let _=tx.send(Event::Catalog(lib.generation));
    let _ = tx.send(Event::Roots(lib.infos()));
    let _ = tx.send(Event::Folders(lib.search_folders()));
    let _ = tx.send(Event::Dimension(lib.dimension, lib.roots.iter().any(|r| !r.records.is_empty())));
}
fn api_action(o:&Options,lib:&mut Library,api:&crate::rpc::Api,action:&serde_json::Value,cancel:&AtomicBool,progress:&dyn Fn(String),published:&dyn Fn(&Library),completed:&mut dyn FnMut(&Stats))->Res<serde_json::Value>{
    use serde_json::json;
    if !matches!(action["type"].as_str(), Some("workers" | "kinds" | "report")) {
        lib.require_writer()?;
    }
    match action["type"].as_str().ok_or("Missing library action")? {
        "index"|"verify"=>{
            let paths:Vec<PathBuf>=serde_json::from_value(action["paths"].clone()).map_err(err)?;
            if paths.is_empty()||paths.len()>64{return Err("Choose 1 through 64 folders on the host computer".into());}
            let kinds:HashSet<String>=serde_json::from_value(action["kinds"].clone()).map_err(err)?;
            if kinds.is_empty()||kinds.iter().any(|k|!crate::preferences::INDEX_KINDS.contains(&k.as_str())){return Err("Choose known file types".into());}
            crate::preferences::merge(&o.home.join("data/settings.json"),"index_kinds",json!(kinds))?;
            let mut reports=Vec::new();
            let mut seen = HashSet::new();
            for path in paths {let path=canonical(&path)?;
                if !seen.insert(key(&path)) { continue; }
                if under(&path,&o.private_data){return Err("Choose a source outside RefSeek's private data".into());}
                let excluded=if under(&path,&o.home){o.private_data.clone()}else{o.home.clone()};
                let stats=if action["type"]=="verify"{lib.index_live(&path,&kinds,api,cancel,progress,&excluded,&|_|{},published)?}
                    else{lib.update_live(&path,&kinds,api,cancel,progress,&excluded,&|_|{},published)?};
                completed(&stats);
                save_json(&o.home.join("data/last-index.json"),&stats)?;reports.push(stats);
            }Ok(json!({"ok":true,"reports":reports}))
        },
        "folder_labels"=>{let p=PathBuf::from(action["path"].as_str().ok_or("Missing folder")?);let label=serde_json::from_value(action["label"].clone()).map_err(err)?;crate::folder_labels::save(&o.data,&p,label)?;Ok(json!({"ok":true}))},
        "kinds"=>{let kinds:HashSet<String>=serde_json::from_value(action["kinds"].clone()).map_err(err)?;
            if kinds.iter().any(|k|!crate::preferences::INDEX_KINDS.contains(&k.as_str())){return Err("Choose known file types".into());}
            crate::preferences::save_index_kinds(&o.home.join("data/settings.json"),&kinds)?;Ok(json!({"ok":true}))},
        "dimension"=>{let d=action["dimension"].as_u64().ok_or("Missing dimension")? as usize;lib.set_dimension(d)?;
            crate::preferences::merge(&o.home.join("data/settings.json"),"index_dimension",json!(d))?;Ok(json!({"ok":true}))},
        "workers"=>{let n=action["workers"].as_u64().ok_or("Missing worker count")? as usize;
            if n>crate::image_pipeline::maximum_workers(){return Err("Worker count exceeds available CPU threads".into());}lib.prepare_workers=n;
            crate::preferences::merge(&o.home.join("data/settings.json"),"prepare_workers",json!(n))?;Ok(json!({"ok":true}))},
        "cleanup"=>serde_json::to_value(crate::store::cleanup_snapshots(&o.data,false)?).map_err(err),
        "report"=>read_json(&o.home.join("data/last-index.json")),
        _=>Err("Unknown native library action".into()),
    }
}

fn publish_index_schedules(
    tx: &mpsc::Sender<Event>,
    book: &ScheduleBook,
    result: Res<bool>,
) {
    match result {
        Ok(true) => { let _ = tx.send(Event::IndexSchedules(book.entries.clone())); }
        Ok(false) => {}
        Err(error) => {
            let _ = tx.send(Event::IndexSchedules(book.entries.clone()));
            let _ = tx.send(Event::IndexScheduleNotice(format!("Indexing timer: {error}")));
        }
    }
}

fn index_schedule_completed(tx: &mpsc::Sender<Event>, book: Option<&mut ScheduleBook>, stats: &Stats) {
    if let Some(book) = book {
        let result = book.completed(stats, index_schedule::now());
        publish_index_schedules(tx, book, result);
    }
}

fn prune_index_schedules(tx: &mpsc::Sender<Event>, book: Option<&mut ScheduleBook>, lib: &Library) {
    if let Some(book) = book {
        let result = book.retain_roots(&lib.roots);
        publish_index_schedules(tx, book, result);
    }
}

fn remove_indexed_folder(
    lib: &mut Library,
    schedules: Option<&mut ScheduleBook>,
    tx: &mpsc::Sender<Event>,
    input: &Path,
) -> Res<()> {
    lib.require_writer()?;
    let requested = key(Path::new(&display_path(input)));
    let canonical_input = canonical(input).ok().map(|path| key(&path));
    let Some(path) = lib.roots.iter().map(|root| &root.info.path).find(|path| {
        key(Path::new(&display_path(path))) == requested
            || canonical_input.as_ref().is_some_and(|requested| key(path) == *requested)
    }).cloned() else { return Ok(()); };
    let book = schedules.ok_or("Indexing timer settings are unavailable. The folder was kept.")?;
    let previous = book.detach(&path)?;
    if let Err(error) = lib.remove(&path) {
        if let Some(previous) = previous
            && let Err(restore_error) = book.restore(&path, previous)
        {
            let _ = tx.send(Event::IndexSchedules(book.entries.clone()));
            return Err(format!("{error}. The folder remains indexed, but its timer could not be restored: {restore_error}"));
        }
        return Err(error);
    }
    if previous.is_some() {
        let _ = tx.send(Event::IndexSchedules(book.entries.clone()));
    }
    Ok(())
}

fn takes_priority_over_timer(command: &Command, due: &Path) -> bool {
    let canonical_key = key(due);
    let display_key = key(Path::new(&display_path(due)));
    let matches = |path: &Path| key(Path::new(&display_path(path))) == display_key
        || canonical(path).is_ok_and(|path| key(&path) == canonical_key);
    match command {
        Command::Index(paths, _) | Command::Verify(paths, _) => paths.iter().any(|path| matches(path)),
        Command::IndexWithLabels(edit, _) => matches(&edit.path),
        Command::Remove(path) | Command::SetIndexSchedule { path, .. } => matches(path),
        Command::Shutdown => true,
        Command::ApiAction(action, _) => match action["type"].as_str() {
            Some("index" | "verify") => action["paths"].as_array().is_some_and(|paths| {
                paths.iter().filter_map(|path| path.as_str()).any(|path| matches(Path::new(path)))
            }),
            Some("remove") => action["path"].as_str().is_some_and(|path| matches(Path::new(path))),
            _ => false,
        },
        _ => false,
    }
}
fn remote_worker(o:Options,rx:mpsc::Receiver<Command>,tx:mpsc::Sender<Event>,closing:Arc<AtomicBool>,searches:mpsc::Receiver<SearchTask>,search_cancel:Arc<AtomicBool>){
    let result=(||->Res<()>{
        let remote=o.remote.as_ref().unwrap();
        if let Some((username,password))=&o.remote_credentials{remote.client.login(username,password)?;}
        let mut visibility=String::new();let mut generation=String::new();let mut next_refresh=Instant::now();let mut searching=false;
        let (search_done,done_rx)=mpsc::channel::<WorkerReply>();
        while !closing.load(Ordering::Relaxed){
            while let Ok(result)=done_rx.try_recv(){searching=false;let event=match result{
                WorkerReply::Hits(result)=>if search_cancel.load(Ordering::Relaxed){Event::SearchError("Search cancelled".into())}else{match result{Ok(h)=>Event::Hits(h),Err(e)=>Event::SearchError(e)}},
                WorkerReply::Folders(id,result)=>Event::FolderMap(id,result),
                WorkerReply::PdfPicker(id,result)=>Event::PdfPicker(id,result),
            };let _=tx.send(event);}
            if Instant::now()>=next_refresh&&!searching {
                let state=remote.client.request("/refseek/v1/state",&serde_json::json!({}))?;
                let fresh=state["permission_stamp"].to_string();if !visibility.is_empty()&&visibility!=fresh{let _=tx.send(Event::VisibilityChanged);}visibility=fresh;
                let stamp=format!("{}:{}",state["catalog_sha256"].as_str().unwrap_or(""),state["permission_stamp"].as_str().unwrap_or(""));
                let _=tx.send(Event::SpicyWarning(state["spicy_warning"].as_str().unwrap_or(crate::spicy_warning::DEFAULT).to_owned()));
                let _ = tx.send(Event::RemoteAccess {
                    owner: state["owner"] == true,
                    can_mark_useless_pages: state["can_mark_useless_pages"] == true,
                });
                if generation.is_empty()||generation!=stamp {
                    let mut roots:Vec<RootInfo>=serde_json::from_value(state["roots"].clone()).map_err(err)?;
                    for (root,row) in roots.iter_mut().zip(state["roots"].as_array().ok_or("Invalid host roots")?){root.index_bytes=row["index_bytes"].as_u64().unwrap_or(0);root.source_bytes=row["source_bytes"].as_u64().unwrap_or(0);}
                    let _=tx.send(Event::FolderLabels(crate::folder_labels::Labels{revision:state["label_revision"].as_u64().unwrap_or(0),folders:serde_json::from_value(state["folder_labels"].clone()).unwrap_or_default(),..Default::default()}));
                    let folders=serde_json::from_value(state["folders"].clone()).map_err(err)?;
                    let g=state["generation_key"].as_str().and_then(|v|v.parse::<u128>().ok()).or_else(||state["generation"].as_u64().map(u128::from)).unwrap_or(0);let _=tx.send(Event::Catalog(g));let _=tx.send(Event::Roots(roots));let _=tx.send(Event::Folders(folders));
                    let _=tx.send(Event::Dimension(state["dimension"].as_u64().unwrap_or(768) as usize,state["locked"].as_bool().unwrap_or(true)));
                    let _=tx.send(Event::Ready(format!("Connected · {} · {}",state["host"].as_str().unwrap_or("host"),remote.client.base),PathBuf::new()));
                    generation=stamp;
                }next_refresh=Instant::now()+Duration::from_secs(3);
            }
            if !searching {if let Ok(q)=searches.try_recv(){let remote=remote.clone();let done=search_done.clone();searching=true;
                thread::spawn(move||{let result=match q{SearchTask::Images(query)=>WorkerReply::Hits(remote.search(&query)),SearchTask::Folders(id,request)=>WorkerReply::Folders(id,remote.folders(&request)),SearchTask::PdfPicker(id,query)=>WorkerReply::PdfPicker(id,remote.search(&query))};let _=done.send(result);});}}
            match rx.recv_timeout(Duration::from_millis(60)) {
                Ok(Command::Shutdown)=>break,
                Ok(Command::ReportUseless { path, page, reply, .. }) => {
                    let result = remote.client.request(
                        "/refseek/v1/useless_pages",
                        &serde_json::json!({"path": path, "page": page}),
                    ).map(|_| ());
                    let _ = reply.send(result);
                }
                Ok(command)=>{
                    let action=match command {
                        Command::Media(_,reply)=>{let _=reply.send(Err("Use the remote media request".into()));continue;},
                        Command::Labels { .. } | Command::IndexWithLabels(..)=>{let _=tx.send(Event::Error("Folder labels are managed on the host Desktop".into()));continue;},
                        Command::Index(paths,kinds)=>serde_json::json!({"type":"index","paths":paths,"kinds":kinds}),
                        Command::Verify(paths,kinds)=>serde_json::json!({"type":"verify","paths":paths,"kinds":kinds}),
                        Command::SetIndexSchedule { .. } => continue,
                        Command::Remove(path)=>serde_json::json!({"type":"remove","path":path}),
                        Command::Dimension(dimension)=>serde_json::json!({"type":"dimension","dimension":dimension}),
                        Command::PreparationWorkers(workers)=>serde_json::json!({"type":"workers","workers":workers}),
                        Command::CleanupSnapshots=>serde_json::json!({"type":"cleanup"}),
                        Command::ApiAction(..)|Command::ReportUseless { .. }|Command::Shutdown=>continue,
                    };
                    match remote.client.request("/refseek/v1/action",&serde_json::json!({"action":action})){
                        Ok(_)=>{let _=tx.send(Event::Done("Host library updated".into()));next_refresh=Instant::now();},
                        Err(e)=>{let _=tx.send(Event::Error(e));},
                    }
                },Err(mpsc::RecvTimeoutError::Timeout)=>{},Err(_)=>break,
            }
        }Ok(())
    })();
    if let Err(e)=result{let _=tx.send(Event::Error(e));}let _=tx.send(Event::Stopped);
}
struct SearchWorker {
    handle: Option<thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}
struct ApiWorkerStop(Arc<AtomicBool>);
impl Drop for ApiWorkerStop {fn drop(&mut self){self.0.store(true,Ordering::Relaxed);}}
impl Drop for SearchWorker {
    fn drop(&mut self) {
        // Worker cleanup must not request that the application window close.
        self.stop.store(true, Ordering::Relaxed);
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(t) = self.handle.take() {
            let _ = t.join();
        }
    }
}
fn worker(
    o: Options,
    rx: mpsc::Receiver<Command>,
    tx: mpsc::Sender<Event>,
    cancel: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
    searches: mpsc::Receiver<SearchTask>,
    search_cancel: Arc<AtomicBool>,
    commands: mpsc::Sender<Command>,
) {
    if o.remote.is_some() { remote_worker(o,rx,tx,closing,searches,search_cancel); return; }
    let _worker_stage = crate::debug_log::stage("model_worker", ||serde_json::json!({"library":display_path(&o.data)}));
    let report = |s: String| {
        crate::debug_event!("worker_status", serde_json::json!({"message":s}));
        let _ = tx.send(Event::Status(s));
    };
    let mut library_loaded = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Res<()> {
        let _library_lock=platform::lock(&o.data.join(".library.lock"))?;
        let mut lib = match &o.readonly_source {
            Some(source) => Library::open_reader(source)?,
            None => Library::open_with_dimension(&o.data, o.dimension)?,
        };
        lib.prepare_workers=o.prepare_workers;
        library_loaded = true;
        let query_snapshot=Arc::new(crate::store::SearchSnapshot::new(&lib));
        let label_revision = std::cell::Cell::new(None);
        let publish = |library: &Library| {
            if let Err(error) = query_snapshot.publish(library) {
                let _ = tx.send(Event::Error(error));
            }
            if let Ok(labels) = crate::folder_labels::load(&library.dir) {
                if label_revision.replace(Some(labels.revision)).is_some_and(|old| old != labels.revision) {
                    let _ = tx.send(Event::VisibilityChanged);
                }
            }
            library_state(&tx, library);
        };
        publish(&lib);
        let assets = runtime::assets(&o.home, o.assets.as_deref(), &cancel, &report)?;
        report("Loading the frozen style adapters…".into());
        let mut engine = Engine::new(&assets, &o.home.join("data"))?;
        engine.styles.verify(&assets.join("math-reference.json"))?;
        let runtime = runtime::Runtime::start(
            &assets,
            &o.home.join("data"),
            &o.backend,
            o.device.as_deref(),
            cancel.clone(),
            &report,
        )?;
        save_json(
            &o.home.join("data/last-backend.json"),
            &serde_json::json!({"backend":runtime.backend,"device":runtime.device,"probes":runtime.probes,"attempts":runtime.attempts}),
        )?;
        let api_worker_stopping=Arc::new(AtomicBool::new(false));
        let api_stopping=api_worker_stopping.clone();
        let _api_host = if o.shared_api {
            let stop=closing.clone();
            Some(crate::library_api::start(&o.home,lib.snapshot(),&assets,&runtime.api,closing.clone(),cancel.clone(),move|action|{
                let (tx,rx)=mpsc::channel();commands.send(Command::ApiAction(action,tx)).map_err(err)?;
                loop {if stop.load(Ordering::Relaxed)||api_stopping.load(Ordering::Relaxed){return Err("Native host is stopping".into());}
                    match rx.recv_timeout(Duration::from_millis(100)){Ok(v)=>return v,Err(mpsc::RecvTimeoutError::Timeout)=>{},Err(e)=>return Err(err(e))}}
            })?)
        } else {None};
        // Drop this guard before joining the API listener. A queued API action
        // must not wait on a worker that has already accepted Shutdown.
        let _api_worker_stop=ApiWorkerStop(api_worker_stopping);
        let _dev_browser = if o.readonly_source.is_some() || std::env::args().any(|a|a=="--dev-browser"){
            Some(crate::dev_browser::start(&o.home,o.readonly_source.as_deref(),_api_host.as_ref().ok_or("DEV Browser needs the library")?.viewer.clone())?)
        }else{None};
        let search_events = tx.clone();
        let search_api = runtime.api.clone();
        let loaded_search = query_snapshot.clone();
        let search_closing = closing.clone();
        let search_stop = Arc::new(AtomicBool::new(false));
        let search_stopping = search_stop.clone();
        let sc = search_cancel.clone();
        let search_home = o.home.clone();
        let search_handle = thread::spawn(move || {
            let check_useless_revision = |library: &Path, query: &Query| -> Res<()> {
                if query.ignore_useless_pages {
                    let latest = crate::useless_pages::snapshot(&search_home, library)?;
                    if query.useless_revision() != (!latest.is_empty()).then(|| latest.revision()) {
                        return Err("Review marks changed during the request. Try again.".into());
                    }
                }
                Ok(())
            };
            while !search_closing.load(Ordering::Relaxed) && !search_stopping.load(Ordering::Relaxed) {
                let task = match searches.recv_timeout(Duration::from_millis(100)) {
                    Ok(q) => q,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                };
                let mut q=match task{
                    SearchTask::Images(q)=>q,
                    SearchTask::PdfPicker(id, query) => {
                        let result = loaded_search.get().and_then(|snapshot| {
                            let mut query = query;
                            query.hidden_roots = crate::folder_labels::load(&snapshot.dir)?.hidden(query.content_level());
                            crate::useless_pages::apply_to_query(&search_home, &snapshot.dir, &mut query)?;
                            let hits = crate::search::name_lookup(&snapshot, &query, &search_closing)?;
                            check_useless_revision(&snapshot.dir, &query)?;
                            Ok(hits)
                        });
                        let _ = search_events.send(Event::PdfPicker(id, result));
                        continue;
                    },
                    SearchTask::Folders(id,mut request)=>{
                        let progress=|s|{let _=search_events.send(Event::FolderMapStatus(id,s));};
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let snapshot = loaded_search.get()?;
                            crate::useless_pages::apply_to_query(&search_home, &snapshot.dir, &mut request.query)?;
                            let report = crate::folder_map::analyze(&snapshot, &mut engine, &search_api, &request, None, None, &sc, &progress)?;
                            check_useless_revision(&snapshot.dir, &request.query)?;
                            Ok(report)
                        })).unwrap_or_else(|_| Err("Folder analysis worker could not complete this request".into()));
                        let _=search_events.send(Event::FolderMap(id,result));continue;
                    }
                };
                let status = |s| {
                    let _ = search_events.send(Event::SearchStatus(s));
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    // The catalog is atomically published; its referenced files are immutable.
                    let snapshot = loaded_search.get()?;
                    crate::useless_pages::apply_to_query(&search_home, &snapshot.dir, &mut q)?;
                    let hits = engine.search(&search_api, &snapshot, &q, &sc, &status)?;
                    check_useless_revision(&snapshot.dir, &q)?;
                    Ok(hits)
                }));
                match result {
                    Ok(Ok(h)) => {
                        let _ = search_events.send(Event::Hits(h));
                    }
                    Ok(Err(e)) => {
                        let _ = search_events.send(Event::SearchError(e));
                    }
                    Err(_) => {
                        let _ = search_events.send(Event::SearchError(
                            "Search worker could not complete this query".into(),
                        ));
                    }
                }
            }
        });
        let _search_guard = SearchWorker {
            handle: Some(search_handle),
            stop: search_stop,
            cancel: search_cancel,
        };
        if o.server {
            let _=tx.send(Event::ServerSource(server_ui::Source{
                catalog:query_snapshot.clone(),
                home:o.home.clone(),
                assets:assets.clone(),
                api:runtime.api.clone(),
            }));
        }
        let _ = tx.send(Event::Ready(
            format!("{} · {}{}", runtime.backend.to_uppercase(), runtime.device,
                if runtime.backend == "cpu" && o.backend == "auto" {" · GPU unavailable; see backend-attempts.json"} else {""}),
            assets.clone(),
        ));
        let mut schedules = if o.readonly_source.is_none() {
            match ScheduleBook::open(&lib.dir) {
                Ok(book) => {
                    let _ = tx.send(Event::IndexSchedules(book.entries.clone()));
                    Some(book)
                }
                Err(error) => {
                    let _ = tx.send(Event::IndexScheduleNotice(error));
                    None
                }
            }
        } else {
            None
        };
        prune_index_schedules(&tx, schedules.as_mut(), &lib);
        let timer_poll = Duration::from_secs(3);
        let mut next_timer_poll = Instant::now() + timer_poll;
        let mut waiting = VecDeque::new();
        loop {
            let mut pending = match waiting.pop_front() {
                Some(command) => Some(command),
                None => match rx.recv_timeout(next_timer_poll.saturating_duration_since(Instant::now())) {
                    Ok(command) => Some(command),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                },
            };
            if closing.load(Ordering::Relaxed) {
                break;
            }
            let mut scheduled_path = None;
            if Instant::now() >= next_timer_poll {
                next_timer_poll = Instant::now() + timer_poll;
                if let Some(book) = schedules.as_mut()
                    && let Err(error) = book.flush_pending(false)
                {
                    let _ = tx.send(Event::IndexScheduleNotice(format!("Indexing timer: {error}")));
                }
                let catalog = read_json::<serde_json::Value>(&lib.dir.join("catalog.json"));
                if catalog.ok().and_then(|value| value["generation"].to_string().parse::<u128>().ok())
                    .is_some_and(|generation| generation != lib.generation)
                {
                    match lib.reload() {
                        Ok(mut latest) => {
                            latest.prepare_workers = lib.prepare_workers;
                            lib = latest;
                            publish(&lib);
                            prune_index_schedules(&tx, schedules.as_mut(), &lib);
                        }
                        Err(error) => {
                            let _ = tx.send(Event::Error(format!("Published library refresh failed; keeping the loaded library: {error}")));
                        }
                    }
                }
                if let Some(book) = schedules.as_mut()
                    && book.due(&lib.roots, index_schedule::now(), |_| true).is_some()
                {
                    // Give queued writes a chance to satisfy, change, or remove the timer.
                    // A bounded lookahead keeps a stream of read requests from starving it.
                    while waiting.len() < 32 {
                        let Ok(command) = rx.try_recv() else { break; };
                        waiting.push_back(command);
                    }
                    let available = |path: &Path| {
                        !pending.as_ref().is_some_and(|command| takes_priority_over_timer(command, path))
                            && !waiting.iter().any(|command| takes_priority_over_timer(command, path))
                    };
                    if let Some(path) = book.due(&lib.roots, index_schedule::now(), available) {
                        let kinds = crate::preferences::index_kinds(&o.home.join("data/settings.json"));
                        if !kinds.is_empty() {
                            match book.check_before_run(&path) {
                                Ok(()) => {
                                    if let Some(command) = pending.take() {
                                        waiting.push_front(command);
                                    }
                                    scheduled_path = Some(path.clone());
                                    pending = Some(Command::Index(vec![path], kinds));
                                    if !closing.load(Ordering::Relaxed) {
                                        cancel.store(false, Ordering::Relaxed);
                                    }
                                }
                                Err(error) => {
                                    let _ = tx.send(Event::IndexScheduleNotice(format!("Indexing timer: {error}")));
                                }
                            }
                        }
                    }
                }
            }
            let Some(command) = pending else { continue; };
            let scheduled = scheduled_path.is_some();
            crate::debug_event!("worker_command", serde_json::json!({"command":format!("{command:?}"),"scheduled":scheduled,"closing":closing.load(Ordering::Relaxed)}));
            if closing.load(Ordering::Relaxed) {
                break;
            }
            if matches!(&command, Command::Index(..) | Command::IndexWithLabels(..) | Command::Verify(..) | Command::Remove(..) |
                Command::Dimension(..) | Command::CleanupSnapshots) {
                if let Err(error) = lib.require_writer() {
                    let _ = tx.send(Event::Error(error));
                    continue;
                }
            }
            let verify_contents = matches!(&command, Command::Verify(..));
            let indexing_command = matches!(&command, Command::Index(..) | Command::IndexWithLabels(..) | Command::Verify(..));
            let mut scheduled_result = ScheduledResult::Failed;
            if o.gui_smoke && std::env::args().any(|a|a=="--worker-failure-check") {
                panic!("Intentional model-worker failure for GUI verification");
            }
            let outcome = match command {
                Command::Media(value,reply)=>{let _=reply.send(crate::media::list(&lib,&o.home,&value));continue;},
                Command::ReportUseless { path, page, level, reply } => {
                    let result = if o.server {
                        crate::useless_pages::report_indexed(&o.home, &lib, &path, page, level)
                    } else {
                        Err("Only a server administrator can report useless pages.".into())
                    };
                    let _ = reply.send(result);
                    continue;
                }
                Command::Labels { path, label, expected, library_editor } => {
                    let result = (|| {
                        lib.require_writer()?;
                        let resolved = canonical(&path)?;
                        if library_editor && (key(&resolved) != key(&path) || under(&resolved, &o.private_data)) {
                            return Err("The folder location changed. Choose the folder again before saving.".into());
                        }
                        let path = resolved;
                        let labels = crate::folder_labels::load(&o.data)?;
                        if labels.get(&path) != expected {
                            return Err("Folder labels changed. Choose the folder again to reload its saved labels.".into());
                        }
                        crate::folder_labels::save(&o.data, &path, label)
                    })();
                    publish(&lib);
                    let _ = tx.send(match result {
                        Ok(()) => Event::Status("Folder labels saved".into()),
                        Err(error) => Event::Error(error),
                    });
                    let _ = tx.send(if library_editor { Event::LibraryLabelSaveFinished } else { Event::MapLabelSaveFinished });
                    continue;
                }
                Command::ApiAction(action, reply) => {
                    let action_type = action["type"].as_str();
                    let is_index = matches!(action_type, Some("index" | "verify"));
                    if is_index && !closing.load(Ordering::Relaxed) {
                        cancel.store(false, Ordering::Relaxed);
                    }
                    if closing.load(Ordering::Relaxed) {
                        cancel.store(true, Ordering::Relaxed);
                        let _ = reply.send(Err("Native host is stopping".into()));
                        break;
                    }
                    let response = if action_type == Some("remove") {
                        action["path"].as_str().ok_or_else(|| "Missing folder".to_owned()).and_then(|path| {
                            remove_indexed_folder(&mut lib, schedules.as_mut(), &tx, Path::new(path))
                                .map(|_| serde_json::json!({"ok":true}))
                        })
                    } else {
                        api_action(&o,&mut lib,&runtime.api,&action,&cancel,&report,&publish,
                            &mut |stats| index_schedule_completed(&tx, schedules.as_mut(), stats))
                    };
                    if is_index && !closing.load(Ordering::Relaxed) {
                        cancel.store(false, Ordering::Relaxed);
                    }
                    if response.is_ok() || is_index { publish(&lib); }
                    prune_index_schedules(&tx, schedules.as_mut(), &lib);
                    let _=reply.send(response);
                    continue;
                },
                Command::Shutdown => break,
                Command::SetIndexSchedule { path, mode } => {
                    let Some(book) = schedules.as_mut() else {
                        let _ = tx.send(Event::IndexScheduleNotice("Indexing timers are unavailable for this library.".into()));
                        let _ = tx.send(Event::IndexScheduleEditFinished(path));
                        continue;
                    };
                    let result = if lib.roots.iter().any(|root| !root.info.snapshot.is_empty() && key(&root.info.path) == key(&path)) {
                        book.edit(&path, mode, index_schedule::now())
                    } else {
                        Err("This folder is no longer indexed in the library.".into())
                    };
                    publish_index_schedules(&tx, book, result);
                    let _ = tx.send(Event::IndexScheduleEditFinished(path));
                    continue;
                }
                Command::CleanupSnapshots => {
                    let result = crate::store::cleanup_snapshots(&o.data, false);
                    let _ = save_json(&o.data.join("last-cleanup.json"), &result);
                    let _ = tx.send(Event::CleanupFinished(result));
                    continue;
                },
                Command::Dimension(d) => lib.set_dimension(d).map(|_| format!("New library dimension: {d}")),
                Command::PreparationWorkers(n)=>{lib.prepare_workers=n;Ok(format!("Image preparation: {}",counted(crate::image_pipeline::worker_count(n), "CPU worker")))},
                Command::Remove(p) => remove_indexed_folder(&mut lib, schedules.as_mut(), &tx, &p).map(|_| {
                    "Folder removed from the native library. Original files are unchanged.".into()
                }),
                operation @ (Command::Index(..) | Command::IndexWithLabels(..) | Command::Verify(..)) => {
                    let (paths, kinds, edit) = match operation {
                        Command::Index(paths, kinds) | Command::Verify(paths, kinds) => (paths, kinds, None),
                        Command::IndexWithLabels(edit, kinds) => (vec![edit.path.clone()], kinds, Some(edit)),
                        _ => unreachable!(),
                    };
                    if scheduled {
                        let name = paths.first().map(|path| display_path(path)).unwrap_or_default();
                        let _ = tx.send(Event::ScheduledIndexStarted(name));
                    }
                    let mut summaries = vec![];
                    let mut result = Ok(());
                    let mut pending_root = PathBuf::new();
                    for p in paths {
                        pending_root = p.clone();
                        if cancel.load(Ordering::Relaxed) {
                            scheduled_result = ScheduledResult::Cancelled;
                            summaries.push("Indexing cancelled; remaining folders were not updated".into());
                            let _ = tx.send(Event::IndexProgress(IndexProgress {phase:"Cancelled".into(), ..Default::default()}));
                            break;
                        }
                        lib.last_stats = None;
                        let source = match canonical(&p) {
                            Ok(path) => path,
                            Err(e) => {result = Err(e); break;}
                        };
                        if scheduled && key(&source) != key(&p) {
                            result = Err(format!("Scheduled folder changed location: {}.", display_path(&p)));
                            break;
                        }
                        if under(&source, &o.private_data) {
                            result = Err("Choose a picture folder outside Refseek's private data folder.".into());
                            break;
                        }
                        if let Some(edit) = &edit {
                            let save = (|| -> Res<()> {
                                let labels = crate::folder_labels::load(&o.data)?;
                                if key(&source) != key(&edit.path) || labels.get(&source) != edit.saved {
                                    return Err("Folder labels changed. Choose the folder again to reload its saved labels.".into());
                                }
                                crate::folder_labels::save(&o.data, &source, edit.draft)
                            })();
                            if let Err(error) = save {
                                result = Err(format!("Could not save the folder labels. Indexing did not start. {error}"));
                                break;
                            }
                            publish(&lib);
                        }
                        // A collection explicitly selected inside the app folder
                        // must still include its own subfolders. Protect working
                        // data, and exclude the whole app when scanning a parent.
                        let linked_data_inside_source = under(&o.private_data, &source) && !under(&o.private_data, &o.home);
                        let excluded = if under(&source, &o.home) || linked_data_inside_source {
                            o.private_data.clone()
                        } else { o.home.clone() };
                        let index_report = |s| {
                            crate::debug_event!("index_status", serde_json::json!({"message":s}));
                            let _ = tx.send(Event::IndexStatus(s));
                        };
                        let live = |p| {
                            let _ = tx.send(Event::IndexProgress(p));
                        };
                        let committed = |library: &Library| publish(library);
                        let scan = if verify_contents { lib.index_live(
                            &source,
                            &kinds,
                            &runtime.api,
                            &cancel,
                            &index_report,
                            &excluded,
                            &live,
                            &committed,
                        ) } else if scheduled {
                            lib.update_scheduled(&p, &kinds, &runtime.api, &cancel, &index_report, &excluded, &live, &committed)
                        } else {
                            lib.update_live(&source, &kinds, &runtime.api, &cancel, &index_report, &excluded, &live, &committed)
                        };
                        match scan {
                            Ok(stats) => {
                                if scheduled {
                                    scheduled_result = if stats.cancelled {
                                        ScheduledResult::Cancelled
                                    } else if stats.incomplete || stats.failed != 0 {
                                        result = Err("Some files could not be indexed. The scheduled update will retry in 15 minutes.".into());
                                        ScheduledResult::Failed
                                    } else {
                                        ScheduledResult::Complete
                                    };
                                } else {
                                    index_schedule_completed(&tx, schedules.as_mut(), &stats);
                                }
                                let _ = save_json(&o.home.join("data/last-index.json"), &stats);
                                summaries.push(format!(
                                    "{} embedded · {} reused · {} skipped{}",
                                    stats.embedded,
                                    stats.reused,
                                    stats.failed,
                                    if stats.cancelled { " · cancelled" } else { "" }
                                ));
                            }
                            Err(e) => {
                                if scheduled && cancel.load(Ordering::Relaxed) {
                                    scheduled_result = ScheduledResult::Cancelled;
                                    summaries.push("Indexing cancelled".into());
                                } else {
                                    result = Err(e);
                                }
                                break;
                            }
                        }
                    }
                    if let Err(error) = &result {
                        let mut stats = lib.last_stats.clone().unwrap_or(Stats {
                            root:pending_root, index_dimension:lib.dimension, ..Default::default()
                        });
                        stats.error = Some(error.clone());
                        let _ = save_json(&o.home.join("data/last-index.json"), &stats);
                    }
                    result.map(|_| summaries.join("\n"))
                }
            };
            if indexing_command && !closing.load(Ordering::Relaxed) {
                cancel.store(false, Ordering::Relaxed);
                if scheduled {
                    next_timer_poll = Instant::now() + timer_poll;
                }
            }
            publish(&lib);
            prune_index_schedules(&tx, schedules.as_mut(), &lib);
            if let Some(path) = scheduled_path {
                if !closing.load(Ordering::Relaxed) && let Some(book) = schedules.as_mut() {
                    let result = book.scheduled_result(&path, index_schedule::now(), scheduled_result);
                    publish_index_schedules(&tx, book, result);
                }
                if outcome.is_err() && let Ok(mut latest) = lib.reload() {
                    latest.prepare_workers = lib.prepare_workers;
                    lib = latest;
                    publish(&lib);
                }
                let _ = tx.send(Event::ScheduledIndexFinished(outcome));
                continue;
            }
            match outcome {
                Ok(s) => {
                    crate::debug_event!("worker_done", serde_json::json!({"message":s}));
                    let _ = tx.send(Event::Done(s));
                }
                Err(e) => {
                    crate::debug_event!("worker_error", serde_json::json!({"error":e}));
                    if let Ok(mut reload) = lib.reload() {
                        reload.prepare_workers=lib.prepare_workers;
                        lib = reload;
                        publish(&lib);
                    }
                    let _ = tx.send(Event::Error(e));
                }
            }
        }
        if let Some(book) = schedules.as_mut() {
            book.flush_pending(true)?;
        }
        Ok(())
    }));
    match result {
        Ok(Err(e)) => {
            let _ = tx.send(Event::Error(e.clone()));
            let recovery = if library_loaded { serde_json::Value::Null }
                else { crate::store::inspect_saved_catalog(&o.data, true)
                    .unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e,"activated":false})) };
            let _ = save_json(&o.home.join("data/startup-error.json"),
                &serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"library":display_path(&o.data),"error":&e,"recovery":recovery}));
        }
        Err(_) => {
            let _ = tx.send(Event::Error(
                "The model worker stopped unexpectedly. Existing snapshots are preserved.".into(),
            ));
        }
        _ => {}
    }
    let _ = tx.send(Event::Stopped);
    crate::debug_event!("worker_stopped", serde_json::json!({"closing":closing.load(Ordering::Relaxed),"cancelled":cancel.load(Ordering::Relaxed)}));
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
enum PictureKind{Thumb,Viewer,Strip,VideoScene{ms:u64,size:u64,modified:u128}}
impl From<bool> for PictureKind{fn from(large:bool)->Self{if large{Self::Viewer}else{Self::Thumb}}}
impl PictureKind{
    fn side(self)->u32{if self==Self::Strip{crate::previews::STRIP_SIDE}else{crate::previews::THUMB_SIDE}}
    fn peer(self)->Option<Self>{match self{Self::Thumb=>Some(Self::Viewer),Self::Viewer=>Some(Self::Thumb),_=>None}}
    fn video_scene(video: &serde_json::Value) -> Option<Self> {
        Some(Self::VideoScene {
            ms: video["start_ms"].as_u64()?,
            size: video["size"].as_u64()?,
            modified: video["modified"].as_str()?.parse().ok()?,
        })
    }
}
type PictureKey = (PathBuf, Option<u32>, PictureKind);
struct PictureRequest { key: PictureKey, pdf_revision: u64, remote:Option<crate::network::Remote> }
struct Thumb {
    key: PictureKey,
    image: Option<egui::ColorImage>,
    pdf_pages: Option<u32>,
    error: Option<String>,
    pdf_revision: u64,
}
#[derive(Clone)]
struct PdfPreview { path: PathBuf, page: u32, pages: u32, zoom: f32 }
struct PreviewPosition {
    path: PathBuf,
    names: bool,
    at: usize,
    count: usize,
    previous: Option<usize>,
    next: Option<usize>,
}
#[derive(Default)]
struct FolderTree {
    folders: Vec<SearchFolder>,
    keys: Vec<String>,
    children: Vec<Vec<usize>>,
    parents: Vec<Option<usize>>,
    roots: Vec<usize>,
}
impl FolderTree {
    fn new(folders: Vec<SearchFolder>) -> Self {
        let keys: Vec<_> = folders.iter().map(|folder| key(&folder.path)).collect();
        let by_key: HashMap<_, _> = keys.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect();
        let mut children = vec![vec![]; folders.len()];
        let mut parents = vec![None; folders.len()];
        let mut roots = vec![];
        for (i, folder) in folders.iter().enumerate() {
            let parent = folder.path.ancestors().skip(1)
                .find_map(|ancestor| by_key.get(key(ancestor).as_str()).copied());
            if let Some(parent) = parent {
                children[parent].push(i);parents[i]=Some(parent);
            } else {
                roots.push(i);
            }
        }
        Self { folders, keys, children, parents, roots }
    }
    fn visible_rows(&self, expanded: &HashSet<String>) -> Vec<(usize, usize)> {
        let mut rows = Vec::new();
        let mut stack: Vec<_> = self.roots.iter().rev().map(|&i| (i, 0)).collect();
        while let Some((i, depth)) = stack.pop() {
            rows.push((i, depth));
            if expanded.contains(&self.keys[i]) {
                stack.extend(self.children[i].iter().rev().map(|&child| (child, depth + 1)));
            }
        }
        rows
    }
}
fn navigation_button(ui: &mut egui::Ui, label: &str, next: bool, enabled: bool) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let id = ui.make_persistent_id(("navigation-chevron", label));
        let side = ui.text_style_height(&egui::TextStyle::Button);
        let button = egui::Button::new((egui::Atom::custom(id, Vec2::splat(side)), label))
            .wrap_mode(egui::TextWrapMode::Extend).atom_ui(ui);
        if let Some(rect) = button.rect(id) {
            let c = rect.center();
            let d = side * 0.24;
            let direction = if next { 1. } else { -1. };
            let color = ui.style().interact(&button.response).fg_stroke.color;
            ui.painter().add(egui::Shape::line(
                vec![c + Vec2::new(-direction*d, -d), c + Vec2::new(direction*d, 0.), c + Vec2::new(-direction*d, d)],
                egui::Stroke::new((side / 10.).max(1.5), color),
            ));
        }
        button.response
    }).inner
}
pub struct App {
    media:media_ui::Media,
    server:server_ui::State,
    names:approved_map::Names,
    pdf_picker: approved_map::PdfPicker,
    preview_skips: Vec<approved_map::PreviewSkipChange>,
    reveal_skip: Option<approved_map::PreviewSkip>,
    folder_map:folder_analysis_ui::State,catalog_generation:u128,
    result_scope:Option<approved_map::Selection>,
    pending_scope:Option<approved_map::Selection>,
    composition:crate::search::Composition,want_draft:String,remove_draft:String,reference_at:[usize;2],gallery_classic:bool,active_preview:Option<PictureKey>,
    pixel_mascot:Option<egui::TextureHandle>,
    chat_ad:Option<egui::TextureHandle>,chat_ad_dismissed:bool,
    gallery_layout:Option<(usize,usize,u32,bool,Vec<Vec<usize>>)>,
    picture_dimensions:HashMap<(PathBuf,Option<u32>),Vec2>,
    texture_used:HashMap<PictureKey,u64>,
    chat: crate::chat::Chat,
    paste_cache: Option<Arc<crate::paste::Cache>>,
    paste_result:Option<mpsc::Receiver<Res<PathBuf>>>,
    repaint:egui::Context,
    selected_result: Option<Hit>,
    remote_owner: bool,
    useless_report: useless_ui::State,
    downloading: bool,
    download_result: Arc<std::sync::Mutex<Option<Res<String>>>>,
    remote_url: String,
    remote_auth_pending: Option<mpsc::Receiver<Res<(crate::network::Remote,serde_json::Value)>>>,
    remote_entry: Option<crate::network::Remote>,
    remote_entry_name: String,
    remote_register: bool,remote_invite:String,
    remote_confirm: String,
    remote_user: String,
    remote_password: String,
    pending_options: Option<Options>,
    library_path: String,
    picture_remote: Arc<std::sync::Mutex<Option<crate::network::Remote>>>,
    o: Options,
    tx: mpsc::Sender<Command>,
    rx: mpsc::Receiver<Event>,
    cancel: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    ready: bool,
    stopped: bool,
    busy: bool,
    status: String,
    backend: String,
    assets: Option<PathBuf>,
    tab: usize,
    q: Query,
    wants: Vec<String>,
    opening: Option<crate::opening::Opening>,
    opened_at: Instant,
    roots: Vec<RootInfo>,
    scope: HashSet<String>,
    excluded_scope: HashSet<String>,
    folder_tree: FolderTree,
    map_labels:crate::folder_labels::Labels,
    map_label_editor: approved_map::MapLabelEditor,
    spicy_warning:String,
    pending_spicy_warning:Option<(crate::folder_labels::ContentLevel, String)>,
    expanded_folders: HashSet<String>,
    settings_dimension: usize,
    dimension_locked: bool,
    hits: Vec<Hit>,
    page: usize,
    error: Option<String>,
    index_path: String,
    index_label: Option<FolderLabelEdit>,
    index_schedule_ui: index_schedule_ui::State,
    index_schedule_pending: HashSet<String>,
    scheduled_indexing: bool,
    kinds: HashSet<String>,
    preview: Option<PathBuf>,
    preview_position: Option<PreviewPosition>,
    gif_preview: crate::gif_preview::Viewer,
    pdf_preview: Option<PdfPreview>,
    pdf_pages: HashMap<PathBuf, u32>,
    picture_errors: HashMap<PictureKey, String>,
    pdf_revision: u64,
    thumb_tx: crate::preview_queue::Pool<PictureRequest>,
    thumb_rx: mpsc::Receiver<Thumb>,
    textures: HashMap<PictureKey, egui::TextureHandle>,
    requested: HashSet<PictureKey>,
    failed_pictures: HashSet<PictureKey>,
    settings_backend: String,
    prepare_workers: usize,
    smoke_stage: u8,
    smoke_deadline: Instant,
    screenshot_at: Option<Instant>,
    gui: GuiSettings,
    loaded_gui: GuiSettings,
    gui_save_at: Option<Instant>,
    appearance_drag: bool,
    search_tx: mpsc::Sender<SearchTask>,
    search_cancel: Arc<AtomicBool>,
    searching: bool,
    index_status: String,
    index_progress: Option<IndexProgress>,
    index_details: Option<Res<Stats>>,
    cleanup_running: bool,
    last_cleanup: Option<Res<Cleanup>>,
    last_preview_rect: Option<egui::Rect>,
    diagnostic_key: Option<egui::Key>,
    diagnostic_drop: Option<PathBuf>,
    diagnostic_evidence: serde_json::Value,
    diagnostic_catalog_lock: Option<std::fs::File>,
    layout_checks: HashMap<String, serde_json::Value>,
}
impl App {
    fn new(cc: &eframe::CreationContext<'_>, o: Options, opening: Option<crate::opening::Opening>) -> Self {
        let server_enabled=o.server;
        let graphics = if let Some(state) = &cc.wgpu_render_state {
            let info = state.adapter.get_info();
            serde_json::json!({"api":format!("{:?}",info.backend),"adapter":info.name,"device_type":format!("{:?}",info.device_type)})
        } else {
            serde_json::json!({"api":"OpenGL"})
        };
        let _ = save_json(&o.home.join("data/last-ui-renderer.json"), &graphics);
        let gui = GuiSettings::load(&o.home.join("data/settings.json"));
        if let Some(remote)=&o.remote{remote.client.content_level.store(gui.content_level() as u8,Ordering::Relaxed);}
        gui.apply(&cc.egui_ctx);
        let kinds=crate::preferences::index_kinds(&o.home.join("data/settings.json"));
        let (tx, crx) = mpsc::channel();
        let (etx, rx) = mpsc::channel();
        let (search_tx, search_rx) = mpsc::channel();
        let search_cancel = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let closing = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let cl = closing.clone();
        let opts = o.clone();
        let sc = search_cancel.clone();
        let commands=tx.clone();
        let choose_connection=o.choose_connection;
        let handle = if choose_connection {None}else{Some(thread::spawn(move || worker(opts, crx, etx, c, cl, search_rx, sc,commands)))};
        if choose_connection {crate::debug_event!("connection_choice_ready",serde_json::json!({"local_model_started":false}));}
        let (itx, irx) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        let repaint=ctx.clone();
        let picture_remote=Arc::new(std::sync::Mutex::new(o.remote.clone()));
        let preview_cache=o.home.join("data/previews");
        let preview_cancel = closing.clone();
        let ttx=crate::preview_queue::Pool::start(crate::preview_queue::workers(),move||{
            let mut pdf_renderer=crate::pdf::PreviewRenderer::default();let itx=itx.clone();let ctx=ctx.clone();let cache=preview_cache.clone();
            let cancel = preview_cancel.clone();
            move|request:PictureRequest|{
                let key=request.key;let(path,page,kind)=&key;
                let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
                    if let PictureKind::VideoScene { ms, size, modified } = *kind {
                        if let Some(remote) = request.remote {
                            return remote.client.video_thumbnail(path, ms);
                        }
                        let source = crate::media::Item { path: path.clone(), size, modified, kind: "video".into() };
                        let _file = crate::media::open(&source)?;
                        let jpeg = crate::public_upload::video_preview(path, ms, &cancel)?;
                        return image::load_from_memory(&jpeg).map(|frame| (frame, None)).map_err(err);
                    }
                    if let Some(remote)=request.remote {remote.decode(path,*page,*kind==PictureKind::Viewer,*kind==PictureKind::Strip)}
                    else if let Some(page)=page {crate::previews::load_with_renderer(path,Some(*page),kind.side(),&cache,&mut pdf_renderer).map(|i|(i,pdf_renderer.cached_pages(path)))}
                    else{crate::previews::load(path,None,kind.side(),&cache).map(|i|(i,None))}
                })).unwrap_or_else(|_|Err("Image decoder could not complete this preview".into()));
                let error=result.as_ref().err().cloned();let pdf_pages=result.as_ref().ok().and_then(|(_,pages)|*pages);
                let image=result.ok().map(|(i,_)|{let side=kind.side();let i=if i.width()>side||i.height()>side{i.resize(side,side,image::imageops::FilterType::Lanczos3)}else{i};let rgba=i.to_rgba8();egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize,rgba.height() as usize],&rgba)});
                let _=itx.send(Thumb{key,image,pdf_pages,error,pdf_revision:request.pdf_revision});ctx.request_repaint();
            }
        });
        Self {
            server:server_ui::State::new(&o.home,o.server),
            names:approved_map::Names::default(),
            folder_map:folder_analysis_ui::State::default(),catalog_generation:0,result_scope:None,pending_scope:None,
            pdf_picker: approved_map::PdfPicker::default(), preview_skips: Vec::new(), reveal_skip: None,
            media:Default::default(),
            composition:crate::search::Composition::default(),want_draft:String::new(),remove_draft:String::new(),reference_at:[0,0],gallery_classic:false,active_preview:None,
            pixel_mascot:None,
            chat_ad:None,chat_ad_dismissed:false,
            gallery_layout:None,picture_dimensions:HashMap::new(),texture_used:HashMap::new(),
            chat:{let mut chat=crate::chat::Chat::new(&o.home);if std::env::args().any(|a|a=="--chat-gui-check"){chat.screenshot_fixture();}chat},
            paste_cache:crate::paste::Cache::new(&o.home).ok().map(Arc::new),paste_result:None,repaint,
            selected_result:None,
            library_path:display_path(o.readonly_source.as_deref().unwrap_or(&o.data)),
            remote_owner:o.remote.is_none(),
            useless_report: useless_ui::State::default(),
            downloading:false,download_result:Arc::new(std::sync::Mutex::new(None)),
            remote_url:o.remote.as_ref().map(|r|r.client.base.clone()).unwrap_or_default(),
            remote_auth_pending:None,remote_entry:None,remote_entry_name:String::new(),remote_register:false,remote_invite:String::new(),remote_confirm:String::new(),remote_user:String::new(),remote_password:String::new(),pending_options:None,picture_remote,
            last_cleanup: read_json(&o.data.join("last-cleanup.json")).ok(),
            settings_dimension: o.dimension,
            dimension_locked: false,
            settings_backend: o.backend.clone(),
            prepare_workers: o.prepare_workers,
            o,
            tx,
            rx,
            cancel,
            closing,
            thread: handle,
            ready: false,
            stopped: choose_connection,
            busy: !choose_connection,
            status: if choose_connection {"Connect to a server or choose this PC's library"}else{"Starting…"}.into(),
            backend: if choose_connection {"Choose a connection"}else{"Starting…"}.into(),
            assets: None,
            tab: if server_enabled {4}else if choose_connection {2}else{0},
            q: Query::default(),
            wants: vec![],
            opened_at: opening.as_ref().map(|s| s.since).unwrap_or_else(Instant::now),
            opening,
            roots: vec![],
            scope: HashSet::new(),
            excluded_scope: HashSet::new(),
            folder_tree: FolderTree::default(),
            map_labels:Default::default(),
            map_label_editor: Default::default(),
            spicy_warning:crate::spicy_warning::DEFAULT.into(),
            pending_spicy_warning:None,
            expanded_folders: HashSet::new(),
            hits: vec![],
            page: 0,
            error: None,
            index_path: String::new(), index_label: None,
            index_schedule_ui: Default::default(),
            index_schedule_pending: HashSet::new(),
            scheduled_indexing: false,
            kinds,
            preview: None,
            preview_position: None,
            gif_preview: Default::default(),
            pdf_preview: None,
            pdf_pages: HashMap::new(),
            picture_errors: HashMap::new(),
            pdf_revision: 0,
            thumb_tx: ttx,
            thumb_rx: irx,
            textures: HashMap::new(),
            requested: HashSet::new(),
            failed_pictures: HashSet::new(),
            smoke_stage: 0,
            smoke_deadline: Instant::now() + Duration::from_secs(600),
            screenshot_at: None,
            loaded_gui: gui.clone(),
            gui,
            gui_save_at: None,appearance_drag:false,
            search_tx,
            search_cancel,
            searching: false,
            index_status: String::new(),
            index_progress: None,
            index_details: None,
            cleanup_running: false,
            last_preview_rect: None,
            diagnostic_key: None,
            diagnostic_drop: None,
            diagnostic_evidence: serde_json::json!({}),
            diagnostic_catalog_lock: None,
            layout_checks: HashMap::new(),
        }
    }
    fn send(&mut self, c: Command) {
        crate::debug_event!("gui_command", serde_json::json!({"command":format!("{c:?}"),"busy":self.busy}));
        let cleanup = matches!(&c, Command::CleanupSnapshots);
        let indexing = matches!(&c, Command::Index(..) | Command::IndexWithLabels(..) | Command::Verify(..));
        if indexing {
            self.index_progress = Some(IndexProgress {
                phase: "Scanning".into(),
                ..Default::default()
            });
            self.index_status = if matches!(&c, Command::Verify(..)) {"Preparing full file-content verification…"}
                else {"Checking files against the saved index…"}.into();
        }
        self.error = None;
        self.busy = true;
        if indexing && !self.scheduled_indexing {
            self.cancel.store(false, Ordering::Relaxed);
        }
        if self.tx.send(c).is_err() {
            crate::debug_event!("command_channel_closed", serde_json::json!({}));
            self.busy = false;
            self.error = Some("The model worker is not running. Restart the application.".into());
        } else if cleanup {
            self.cleanup_running = true;
        }
    }
    fn paste_reference(&mut self){self.prepare_paste(crate::paste::clipboard_image);}
    fn prepare_paste(&mut self,read:impl FnOnce()->Res<image::DynamicImage>+Send+'static){
        if self.paste_result.is_some(){return;}
        let Some(cache)=self.paste_cache.clone()else{self.error=Some("Temporary photo cache is unavailable".into());return;};
        let(tx,rx)=mpsc::channel();self.paste_result=Some(rx);self.status="Reading pasted reference…".into();let ctx=self.repaint.clone();
        thread::spawn(move||{let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||read().and_then(|image|cache.save(&image)))).unwrap_or_else(|_|Err("Could not prepare the pasted image".into()));let _=tx.send(result);ctx.request_repaint();});
    }
    fn attach_chat_source(&mut self,path:&std::path::Path,page:Option<u32>){
        let result=(||->Res<crate::chat::Attachment>{
            if let Some(remote)=&self.o.remote {if remote.is_known(path){return crate::chat::Attachment::remote(remote,path,page);}}
            let path=path.to_path_buf();
            let session=self.paste_cache.as_ref().filter(|c|path.to_string_lossy().contains(&c.session)).map(|c|c.session.clone());
            crate::chat::Attachment::source(&path,page,session)
        })();match result{Ok(attachment)=>self.chat.attach(attachment),Err(error)=>{self.chat.open=true;self.chat.error=Some(error);}}
    }
    fn chat_attachments(&mut self){
        use crate::chat::AttachAction;
        let Some(action)=self.chat.attach_action.take()else{return;};
        match action {
            AttachAction::Reference=>{if let Some(path)=self.composition.positive.get(self.reference_at[0]).and_then(|c|c.path.clone()).or_else(||self.q.image.clone()){self.attach_chat_source(&path,None);}else{self.chat.error=Some("Choose a reference image first".into());}},
            AttachAction::Selected=>{
                if let Some(preview)=self.pdf_preview.clone(){self.attach_chat_source(&preview.path,Some(preview.page));}
                else if let Some(hit)=self.selected_result.clone(){self.attach_chat_source(&hit.path,hit.pdf.as_ref().map(|p|p.page));}
                else{self.chat.error=Some("Select a result or use Chat about this page in the PDF preview.".into());}
            },
            AttachAction::File=>{if let Some(path)=platform::choose(false){self.attach_chat_source(&path,None);}},
            AttachAction::Paste=>{let result=(||->Res<PathBuf>{self.paste_cache.as_ref().ok_or("Temporary photo cache unavailable")?.save(&crate::paste::clipboard_image()?)})();
                match result {Ok(path)=>self.attach_chat_source(&path,None),Err(error)=>self.chat.error=Some(error)}}
        }
    }
    fn open_original(&mut self,path:&PathBuf,select:bool){
        let Some(remote)=self.o.remote.clone()else{platform::reveal(path,select);return;};
        if self.downloading{self.status="A selected original is already downloading…".into();return;}
        let Some(folder)=platform::choose(true)else{return;};
        let Some(name)=path.file_name()else{return;};let destination=folder.join(name);let source=path.clone();
        self.downloading=true;self.status="Downloading the selected original…".into();let result=self.download_result.clone();
        thread::spawn(move||{let response=remote.save_original(&source,&destination);if let Ok(mut slot)=result.lock(){*slot=Some(response);}});
    }
    fn change_connection(&mut self,mut options:Options)->Res<()> {
        if self.o.readonly_source.is_some() { return Err("Restart DEV to change the library connection in read-only mode.".into()); }
        self.server.stop();
        options.choose_connection=false;
        crate::preferences::merge(&options.home.join("data/settings.json"),"library_path",serde_json::json!(display_path(&options.data)))?;
        crate::preferences::merge(&options.home.join("data/settings.json"),"library_mode",serde_json::json!(if options.remote.is_some(){"remote"}else{"local"}))?;
        crate::preferences::merge(&options.home.join("data/settings.json"),"remote_url",serde_json::json!(options.remote.as_ref().map(|r|r.client.base.clone()).unwrap_or_default()))?;
        crate::preferences::merge(&options.home.join("data/settings.json"),"shared_api",serde_json::json!(options.shared_api))?;
        if options.remote.is_some(){options.shared_api=false;}
        self.index_label = None;
        self.pending_options=Some(options);self.cancel.store(true,Ordering::Relaxed);self.search_cancel.store(true,Ordering::Relaxed);
        let _=self.tx.send(Command::Shutdown);self.status="Switching library connection…".into();self.busy=true;self.ready=false;
        Ok(())
    }
    fn load_index_details(&self) -> Res<Stats> {
        let path = self.o.home.join("data/last-index.json");
        if !path.is_file() {
            return Err("No indexing report yet. Add or update a folder to create one.".into());
        }
        read_json(&path).map_err(|e| format!("Could not read the indexing report. {e}"))
    }
    fn toggle_index_details(&mut self) {
        self.index_details = if self.index_details.is_some() { None } else { Some(self.load_index_details()) };
    }
    fn has_folder_filters(&self) -> bool {
        self.q.only_folder.is_some() || !self.scope.is_empty() || !self.excluded_scope.is_empty() || !self.q.included_pdfs.is_empty() || !self.q.excluded_pdfs.is_empty()
    }
    fn clear_folder_filters(&mut self) {
        self.q.only_folder = None;
        self.scope.clear();
        self.excluded_scope.clear();
        self.q.included_pdfs.clear();
        self.q.excluded_pdfs.clear();
        self.preview_skips.clear();
        self.reveal_skip = None;
    }
    fn has_search_input(&self) -> bool {
        (!self.remove_draft.trim().is_empty()||!self.composition.removes.is_empty())&&self.composition.negative_text_strength>0. || self.q.image.is_some() || !self.composition.positive.is_empty() || !self.q.text.trim().is_empty() || !self.composition.wants.is_empty() || self.wants.iter().any(|s| !s.trim().is_empty())
    }
    fn search_all_folders(&mut self) {
        self.clear_folder_filters();
        if self.has_search_input() {
            self.do_search();
        }
    }
    fn search_picture_folder(&mut self, folder: PathBuf) {
        self.clear_folder_filters();
        self.q.only_folder = Some(folder);
        self.preview = None;
        if self.has_search_input() {
            self.do_search();
        }
    }
    fn do_search(&mut self) {
        if self.paste_result.is_some(){self.status="Preparing pasted reference…".into();return;}
        self.sync_composer();
        if !self.want_draft.trim().is_empty(){self.error=Some("Add the Want draft with +, or clear it, before searching.".into());return;}
        if !self.ready || self.searching || self.folder_map.busy {
            return;
        }
        if self.q.kinds.is_empty() {
            self.status = "Select at least one search file type.".into();
            return;
        }
        self.names.active=false;
        // Keep selected rules even if a live index update removes a folder.
        // Dropping the last Include rule would silently broaden the search.
        self.q.roots = self.scope.iter().map(PathBuf::from).collect();
        self.q.excluded_roots = self.excluded_scope.iter().map(PathBuf::from).collect();
        self.page = 0;
        self.error = None;
        self.searching = true;
        self.search_cancel.store(false, Ordering::Relaxed);
        self.status = "Searching the latest saved library snapshot…".into();
        self.q.set_content_level(self.gui.content_level());
        let mut query = self.q.clone();
        query.ignore_useless_pages = self.gui.ignore_useless_pages;
        query.composition=Some(self.composition.clone());
        query.negative=self.remove_draft.trim().into();query.negative_weight=self.composition.negative_text_strength;
        if self.o.gui_smoke {
            self.diagnostic_evidence["submitted_prompts"] = serde_json::json!(query.text.lines().map(str::trim).filter(|s| !s.is_empty()).chain(self.composition.wants.iter().map(|c|c.text.as_str())).collect::<Vec<_>>());
        }
        self.pending_scope=Some(self.folder_selection());
        if self.search_tx.send(SearchTask::Images(query)).is_err() {
            self.searching = false;
            self.error = Some("Search worker is unavailable".into());
        }
    }
    #[track_caller]
    fn stop(&mut self) {
        self.server.stop();
        let caller = std::panic::Location::caller();
        crate::debug_event!("stop_requested", serde_json::json!({"caller":caller.to_string(),
            "busy":self.busy,"searching":self.searching,"worker_stopped":self.stopped,
            "already_closing":self.closing.load(Ordering::Relaxed)}));
        if !self.closing.swap(true, Ordering::Relaxed) {
            self.cancel.store(true, Ordering::Relaxed);
            self.search_cancel.store(true, Ordering::Relaxed);
            let _ = self.tx.send(Command::Shutdown);
            self.status = "Finishing the current operation and stopping the private model…".into();
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        self.poll_useless_report();
        if let Some(result)=self.paste_result.as_ref().and_then(|rx|match rx.try_recv(){Ok(value)=>Some(value),Err(mpsc::TryRecvError::Empty)=>None,Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Clipboard worker stopped unexpectedly".into()))}){
            self.paste_result=None;match result{Ok(path)=>{self.q.image=Some(path);self.status="Pasted reference ready. Press Search when ready.".into();},Err(error)=>self.error=Some(error)}
        }
        let downloaded=self.download_result.lock().ok().and_then(|mut r|r.take());
        if let Some(result)=downloaded{self.downloading=false;match result{Ok(s)=>self.status=s,Err(e)=>self.error=Some(e)}}
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::RemoteAccess { owner, can_mark_useless_pages } => {
                    self.remote_owner = owner;
                    self.useless_report.remote_admin = can_mark_useless_pages;
                }
                Event::Status(s) => self.status = s,
                Event::ServerSource(source) => self.server.source=Some(source),
                Event::Ready(b, a) => {
                    crate::debug_event!("gui_ready",serde_json::json!({"elapsed_ms":self.opened_at.elapsed().as_millis()}));
                    self.backend = b;
                    self.assets = Some(a);
                    self.ready = true;
                    self.busy = false;
                    self.status = "Ready".into();
                }
                Event::Roots(r) => {
                    self.roots = r;self.folder_map.report=None;
                    self.pdf_revision = self.pdf_revision.wrapping_add(1);
                    self.textures.retain(|(_,page,_),_|page.is_none());
                    self.requested.clear();self.thumb_tx.clear();
                    self.failed_pictures.retain(|(_,page,_)|page.is_none());
                    self.picture_errors.retain(|(_,page,_),_|page.is_none());
                    self.pdf_pages.clear();
                    if self.o.remote.is_some(){self.textures.clear();self.requested.clear();self.failed_pictures.clear();self.picture_errors.clear();}
                },
                Event::FolderLabels(labels)=>self.map_labels=labels,
                Event::PdfPicker(id, result) => self.pdf_picker.complete(id, result),
                Event::SpicyWarning(text)=>self.spicy_warning=text,
                Event::Folders(f) => self.folder_tree = FolderTree::new(f),
                Event::Dimension(d, locked) => {
                    self.settings_dimension = d;
                    self.dimension_locked = locked;
                    let path = self.o.home.join("data/settings.json");
                    let saved: serde_json::Value = read_json(&path).unwrap_or_default();
                    if self.o.remote.is_none() && saved["index_dimension"].as_u64() != Some(d as u64) {
                        if let Err(e) = crate::preferences::merge(&path, "index_dimension", serde_json::json!(d)) {
                            self.error = Some(e);
                        }
                    }
                },
                Event::VisibilityChanged => self.invalidate_content_views(),
                Event::MapLabelSaveFinished => self.map_label_editor.saving = false,
                Event::LibraryLabelSaveFinished => self.busy = false,
                Event::Catalog(g)=>{if self.catalog_generation!=g{self.catalog_generation=g;self.folder_map.report=None;self.pdf_picker.invalidate();}},
                Event::FolderMapStatus(id,status)=>{if id==self.folder_map.task_id{self.folder_map.status=status;}},
                Event::FolderMap(id,result)=>{if id==self.folder_map.task_id{
                    self.folder_map.busy=false;self.folder_map.status.clear();
                    if self.folder_map.cancelled{self.folder_map.error=Some("Folder analysis cancelled".into());}
                    else{let current=self.folder_request(ctx).signature();match result{
                        Ok(report) if report.generation==self.catalog_generation.to_string()&&self.folder_map.pending_signature.as_deref()==Some(current.as_str())=>{self.folder_map.result_signature=Some(current);self.folder_map.report=Some(report);self.folder_map.pivot=0;self.folder_map.error=None;},
                        Ok(_)=>{self.folder_map.error=Some("Search controls, location or index changed while analyzing. Analyze again.".into());},
                        Err(error)=>self.folder_map.error=Some(error),
                    }}
                }},
                Event::Hits(h) => {
                    if self.discard_useless_search() { continue; }
                    if self.search_cancel.load(Ordering::Relaxed) && self.pending_scope.is_none() && !self.names.pending {
                        self.searching = false;
                        continue;
                    }
                    self.preview_position = None;
                    if self.names.pending{self.names.pending=false;self.searching=false;if !self.names.discard{self.names.collapsed.clear();self.names.applied=self.names.submitted.clone();self.names.scope=self.names.submitted_scope.take();self.names.visible.clear();for hit in &h{for parent in hit.path.ancestors().skip(1){self.names.visible.insert(key(parent));}}self.names.hits=h;self.names.page=0;self.names.layout=None;self.names.active=true;self.status="Name lookup complete".into();}continue;}
                    self.result_scope=self.pending_scope.take();
                    self.gallery_layout=None;
                    self.hits = h;
                    self.page = 0;
                    self.searching = false;
                    self.status = "Search complete".into();
                }
                Event::Done(s) => {
                    self.status = s;
                    self.busy = false;
                    if self.index_details.is_some() {
                        self.index_details = Some(self.load_index_details());
                    }
                }
                Event::CleanupFinished(result) => {
                    self.status = if result.is_ok() { "Snapshot cleanup finished" } else { "Snapshot cleanup failed" }.into();
                    self.last_cleanup = Some(result);
                    self.cleanup_running = false;
                    self.busy = false;
                }
                Event::Error(e) => {
                    crate::debug_event!("gui_error", serde_json::json!({"error":e}));
                    if let Some(p) = self.index_progress.as_mut() {
                        if matches!(p.phase.as_str(), "Scanning" | "Indexing") {
                            p.phase = "Failed".into();
                            p.eta_seconds = None;
                        }
                    }
                    self.error = Some(e.clone());
                    self.status = e;
                    self.busy = false;
                    if self.index_details.is_some() { self.index_details = Some(self.load_index_details()); }
                }
                Event::Stopped => {
                    crate::debug_event!("gui_worker_stopped", serde_json::json!({"closing":self.closing.load(Ordering::Relaxed)}));
                    self.server.source=None;
                    self.stopped = true;
                    self.busy = false;
                    self.scheduled_indexing = false;
                    self.cleanup_running = false;
                    self.ready = false;
                    self.searching = false;
                }
                Event::IndexStatus(s) => self.index_status = s,
                Event::IndexProgress(p) => self.index_progress = Some(p),
                Event::IndexSchedules(schedules) => self.index_schedule_ui.schedules = schedules,
                Event::IndexScheduleNotice(message) => self.error = Some(message),
                Event::IndexScheduleEditFinished(path) => { self.index_schedule_pending.remove(&key(&path)); }
                Event::ScheduledIndexStarted(folder) => {
                    self.scheduled_indexing = true;
                    self.index_progress = Some(IndexProgress { phase: "Scanning".into(), ..Default::default() });
                    self.index_status = format!("Scheduled update · {folder}");
                    self.status = self.index_status.clone();
                }
                Event::ScheduledIndexFinished(result) => {
                    self.scheduled_indexing = false;
                    match result {
                        Ok(summary) => self.status = format!("Scheduled update · {summary}"),
                        Err(error) => {
                            self.status = format!("Scheduled update could not finish · {error}");
                            self.error = Some(self.status.clone());
                            if let Some(progress) = self.index_progress.as_mut() {
                                progress.phase = "Failed".into();
                                progress.eta_seconds = None;
                            }
                        }
                    }
                    if self.index_details.is_some() {
                        self.index_details = Some(self.load_index_details());
                    }
                }
                Event::SearchStatus(s) => {
                    if !self.useless_report.discard_search { self.status = s; }
                },
                Event::SearchError(s) => {
                    if self.discard_useless_search() { continue; }
                    self.names.pending=false;
                    self.error = Some(s.clone());
                    self.status = s;
                    self.searching = false;
                }
            }
        }
        if self.stopped {if let Some(options)=self.pending_options.take(){
            if let Some(handle)=self.thread.take(){let _=handle.join();}
            let (commands,command_rx)=mpsc::channel();let (events,event_rx)=mpsc::channel();let (search,search_rx)=mpsc::channel();
            self.cancel=Arc::new(AtomicBool::new(false));self.search_cancel=Arc::new(AtomicBool::new(false));
            let opts=options.clone();let cancel=self.cancel.clone();let closing=self.closing.clone();let sc=self.search_cancel.clone();let command_copy=commands.clone();
            *self.picture_remote.lock().unwrap()=options.remote.clone();self.o=options;self.o.remote_credentials=None;
            self.useless_report = useless_ui::State::default();
            self.index_schedule_ui = Default::default();
            self.index_schedule_pending.clear();
            self.scheduled_indexing = false;
            self.remote_password.clear();self.tx=commands;self.rx=event_rx;self.search_tx=search;
            self.thread=Some(thread::spawn(move||worker(opts,command_rx,events,cancel,closing,search_rx,sc,command_copy)));
            self.pdf_revision=self.pdf_revision.wrapping_add(1);self.thumb_tx.clear();self.names=approved_map::Names::default();self.roots.clear();self.folder_tree=FolderTree::default();self.hits.clear();self.textures.clear();self.requested.clear();self.failed_pictures.clear();self.gallery_layout=None;self.picture_dimensions.clear();self.texture_used.clear();self.result_scope=None;self.pending_scope=None;self.folder_map.report=None;self.folder_map.busy=false;self.folder_map.task_id=self.folder_map.task_id.wrapping_add(1);self.catalog_generation=0;
            self.q=Query::default();self.wants.clear();self.clear_folder_filters();self.preview=None;self.pdf_preview=None;self.error=None;self.stopped=false;self.busy=true;
        }}
        let upload_started=Instant::now();
        for _ in 0..4 {
            let Ok(t)=self.thumb_rx.try_recv()else{break;};
            let key = t.key;
            if t.pdf_revision!=self.pdf_revision { continue; }
            self.requested.remove(&key);
            if let Some(pages) = t.pdf_pages { self.pdf_pages.insert(key.0.clone(), pages); }
            if self.textures.contains_key(&key){continue;}
            if let Some(i) = t.image {
                self.failed_pictures.remove(&key);
                self.picture_errors.remove(&key);
                // At 500px visited pages can stay in the bounded LRU. Dropping
                // every previous page made Back/Next repeatedly blank and reload.
                if matches!(key.2, PictureKind::Thumb | PictureKind::Viewer) {self.picture_dimensions.insert((key.0.clone(),key.1),egui::vec2(i.size[0] as f32,i.size[1] as f32));}
                let incoming=i.size[0]*i.size[1]*4;
                let mut bytes=self.textures.values().map(|t|t.size()[0]*t.size()[1]*4).sum::<usize>();
                while self.textures.len()>=192 || bytes+incoming>64*1024*1024 {
                    if let Some(old)=self.textures.keys().min_by_key(|k|self.texture_used.get(*k).copied().unwrap_or(0)).cloned(){if let Some(t)=self.textures.remove(&old){bytes=bytes.saturating_sub(t.size()[0]*t.size()[1]*4);}self.texture_used.remove(&old);}else{break;}
                }
                let handle =
                    ctx.load_texture(format!("{key:?}"), i, egui::TextureOptions::LINEAR);
                if let Some(peer)=key.2.peer(){self.textures.insert((key.0.clone(),key.1,peer),handle.clone());}
                self.textures.insert(key, handle);
                self.texture_used.retain(|key,_|self.textures.contains_key(key));
                if self.picture_dimensions.len()>4096{let keep=self.textures.keys().map(|(p,page,_)|(p.clone(),*page)).chain(self.hits.iter().skip(self.page*self.gui.results_per_page).take(self.gui.results_per_page).map(|h|(h.path.clone(),h.pdf.as_ref().map(|p|p.page)))).collect::<HashSet<_>>();self.picture_dimensions.retain(|key,_|keep.contains(key));}
            } else {
                if let Some(error) = t.error { self.picture_errors.insert(key.clone(),error); }
                self.failed_pictures.insert(key);
            }
            ctx.request_repaint();if upload_started.elapsed()>Duration::from_millis(4){break;}
        }
    }
    fn request_picture(&mut self, path: &PathBuf, large: bool) {
        self.request_page_picture(path, None, large);
    }
    fn request_page_picture(&mut self, path: &PathBuf, page: Option<u32>, large: bool) {
        self.request_page_picture_kind(path,page,large.into());
    }
    fn request_page_picture_kind(&mut self,path:&PathBuf,page:Option<u32>,kind:PictureKind){
        let large=kind==PictureKind::Viewer;
        let key = (path.clone(), page, kind);
        if large&&self.active_preview.as_ref()!=Some(&key){
            self.active_preview=Some(key.clone());
            // Cancel only queued viewer work. Valid in-flight results are keyed
            // by source/page and remain reusable; navigation must not invalidate
            // gallery or matching-page thumbnails that are still loading.
            for request in self.thumb_tx.clear_urgent(){self.requested.remove(&request.key);}
        }
        if self.textures.contains_key(&key){return;}
        if let Some(texture)=kind.peer().and_then(|peer|self.textures.get(&(path.clone(),page,peer))).cloned(){self.textures.insert(key,texture);return;}
        if self.requested.len()>=24||(!large&&self.requested.iter().filter(|k|k.2!=PictureKind::Viewer).count()>=22){return;}
        if self.failed_pictures.contains(&key) || !self.requested.insert(key.clone()) {
            return;
        }
        let urgent=large||self.composition.positive.iter().chain(self.composition.negative.iter()).any(|cue|cue.path.as_ref()==Some(path));
        let remote=self.picture_remote.lock().ok().and_then(|r|r.clone());
        if !self.thumb_tx.push(PictureRequest{key:key.clone(),pdf_revision:self.pdf_revision,remote},urgent){self.requested.remove(&key);}
    }
    fn picture(
        &mut self,
        ui: &mut egui::Ui,
        path: &PathBuf,
        size: Vec2,
        large: bool,
    ) -> egui::Response {
        self.page_picture(ui,path,None,size,large)
    }
    fn contained_picture(&mut self,ui:&mut egui::Ui,path:&PathBuf,size:Vec2,large:bool)->egui::Response{self.page_picture_mode(ui,path,None,size,large,true)}
    fn page_picture(&mut self,ui:&mut egui::Ui,path:&PathBuf,page:Option<u32>,size:Vec2,large:bool)->egui::Response{self.page_picture_mode(ui,path,page,size,large,large||self.gallery_classic)}
    fn page_picture_mode(&mut self, ui: &mut egui::Ui, path: &PathBuf, page: Option<u32>, size: Vec2, large: bool,contain:bool) -> egui::Response {
        self.page_picture_kind(ui,path,page,size,large.into(),contain)
    }
    fn page_picture_kind(&mut self,ui:&mut egui::Ui,path:&PathBuf,page:Option<u32>,size:Vec2,kind:PictureKind,contain:bool)->egui::Response{
        let large=kind==PictureKind::Viewer;
        let k = (path.clone(), page, kind);
        if let Some(t) = self.textures.get(&k) {
            let fit = t.size_vec2()/ui.ctx().pixels_per_point();
            let factor = if large {(size.x / fit.x).min(size.y / fit.y).min(1.)}else if contain{(size.x/fit.x).min(size.y/fit.y)}else{size.x / fit.x};
            let response=ui.add(egui::Image::new((t.id(), fit * factor)).tint(Color32::TRANSPARENT).sense(egui::Sense::click()));
            let radius = if self.gui.gelatin() && !large { 6 } else { 0 };
            crate::crt::preserve_rounded_image(ui,response.rect,t.id(),radius);
            if ui.is_rect_visible(response.rect){self.texture_used.insert(k.clone(),ui.ctx().cumulative_frame_nr());}response
        } else {
            let size=if !large&&!contain{self.picture_dimensions.get(&(path.clone(),page)).map(|d|egui::vec2(size.x,size.x*d.y/d.x.max(1.))).unwrap_or(size)}else{size};
            let failed = self.failed_pictures.contains(&k);
            if ui.is_rect_visible(egui::Rect::from_min_size(ui.next_widget_position(),size)) {
                self.request_page_picture_kind(path, page, kind);
            }
            let response = ui.add_sized(
                size,
                egui::Label::new(RichText::new(if failed { "Preview unavailable · Click to retry" }
                    else { "Loading preview…" }).weak()).sense(egui::Sense::click()),
            ).on_hover_text(self.picture_errors.get(&k).cloned().unwrap_or_default());
            if failed && response.clicked() {
                self.failed_pictures.remove(&k);
                self.picture_errors.remove(&k);
                self.request_page_picture_kind(path, page, kind);
            }
            response
        }
    }
    fn video_result_thumbnail(&mut self, ui: &mut egui::Ui, hit: &Hit, video: &serde_json::Value) -> egui::Response {
        let width = ui.available_width();
        let size = egui::vec2(width, (width * 9. / 16.).min(self.gui.thumbnail_height));
        if let Some(kind) = PictureKind::video_scene(video) {
            let key = (hit.path.clone(), None, kind);
            if let Some(texture) = self.textures.get(&key) {
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                let source = texture.size_vec2();
                let scale = (rect.width() / source.x).min(rect.height() / source.y);
                let frame = egui::Rect::from_center_size(rect.center(), source * scale);
                let radius = if self.gui.gelatin() { 6 } else { 0 };
                ui.painter().rect_filled(rect, radius, crate::approved_ui::face(ui));
                crate::crt::preserve_rounded_image(ui, frame, texture.id(), radius);
                if ui.is_rect_visible(rect) {
                    self.texture_used.insert(key, ui.ctx().cumulative_frame_nr());
                }
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Open matched video scene"));
                return response.on_hover_text("Open matched video scene");
            }
            let rect = egui::Rect::from_min_size(ui.next_widget_position(), size);
            if ui.is_rect_visible(rect) { self.request_page_picture_kind(&hit.path, None, kind); }
        }
        ui.add_sized(size, egui::Button::new("Open video")).on_hover_text("Open matched video scene")
    }
    fn reference(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().min(255.));
                if ui.small_button("Paste reference photo").clicked(){self.paste_reference();}
                ui.label(
                    RichText::new("REFERENCE IMAGE")
                        .small()
                        .strong()
                        .color(ui.visuals().hyperlink_color),
                );
                if let Some(p) = self.q.image.clone() {
                    self.picture(
                        ui,
                        &p,
                        Vec2::new(ui.available_width().min(240.), 150.),
                        false,
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(p.file_name().unwrap_or_default().to_string_lossy())
                                .small(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(display_path(&p));
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Change…").clicked() {
                            if let Some(p) = platform::choose(false) {
                                self.q.image = Some(p);
                            }
                        }
                        if ui.small_button("Clear").clicked() {
                            self.q.image = None;
                        }
                    });
                } else {
                    ui.add_space(20.);
                    ui.label("Match a whole image by subject, style, pose and more.");
                    ui.add_space(12.);
                    if ui.button("Choose an image…").clicked() {
                        if let Some(p) = platform::choose(false) {
                            self.q.image = Some(p);
                        }
                    }
                    ui.small("You can also drop an image here.");
                    ui.add_space(20.);
                }
            });
        });
    }
    fn wants_ui(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::TextEdit::multiline(&mut self.q.text)
                .desired_rows(2)
                .desired_width(ui.available_width())
                .hint_text("Describe what you want to find"),
        );
        let mut remove = None;
        for (i, want) in self.wants.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Want {}", i + 2));
                    if ui.small_button("Remove").clicked() { remove = Some(i); }
                });
                ui.add(
                    egui::TextEdit::multiline(want)
                        .desired_rows(1)
                        .desired_width(ui.available_width())
                        .hint_text("Another thing to search for…"),
                );
            });
        }
        if let Some(i) = remove { self.wants.remove(i); }
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.wants.len() < 19, egui::Button::new("+ Want")).clicked() {
                self.wants.push(String::new());
            }
        });
        if !self.wants.is_empty() || self.q.text.lines().filter(|s| !s.trim().is_empty()).count() > 1 {
            if self.q.image.is_none() {
                egui::ComboBox::from_id_salt("combine-wants")
                    .width(ui.available_width().min(280.))
                    .truncate()
                    .selected_text(if self.q.combine_max { "Match any" } else { "Match all" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.q.combine_max, false, "Match all");
                        ui.selectable_value(&mut self.q.combine_max, true, "Match any");
                    });
                ui.small(if self.q.combine_max {
                    "Match the strongest individual prompt."
                } else {
                    "Combine the prompts into one search."
                });
            } else {
                ui.small("With a reference image, all text prompts are combined before blending with the image.");
            }
        }
    }
    fn search_ui(&mut self, ui: &mut egui::Ui) {
        if self.media.active&&self.media.course.is_none(){self.media_collection_ui(ui);return;}
        if self.gui.sidebar_layout() {
            self.sidebar_search_ui(ui);
            return;
        }
        self.composer_ui(ui);
        self.chat_banner(ui);
        self.results_ui(ui);
    }
    pub(super) fn results_ui(&mut self,ui:&mut egui::Ui){
        if (self.gallery_classic||(self.smoke_stage.saturating_sub(1)%9==8))&&std::env::args().any(|a|a=="--cobalt-ui-check"){ui.scroll_to_cursor(Some(egui::Align::Min));}
        let hits = self
            .hits
            .iter()
            .skip(self.page * self.gui.results_per_page)
            .take(self.gui.results_per_page)
            .cloned()
            .collect::<Vec<_>>();
        if hits.is_empty() {
            ui.add_space(25.);
            ui.label(
                RichText::new(if self.roots.is_empty() {
                    "Add a folder in Library & indexing to start."
                } else {
                    "Choose a reference or enter text, then search."
                })
                .weak(),
            );
            return;
        }
        let columns = ((ui.available_width() / self.gui.card_width).floor() as usize).max(1);
        let card_width = (ui.available_width() - (columns - 1) as f32 * 13.6) / columns as f32;
        let gelatin = self.gui.gelatin();
        let sidebar = self.gui.sidebar_layout();
        let boxed = self.gallery_classic && !gelatin;
        let inset=if boxed{22.}else{0.};
        let layout_key=(self.page,columns,(card_width*2.).round() as u32,self.gallery_classic);
        if !self.gallery_layout.as_ref().is_some_and(|c|(c.0,c.1,c.2,c.3)==layout_key){
            let mut groups=vec![Vec::<usize>::new();columns];let mut heights=vec![0f32;columns];
            for(index,hit)in hits.iter().enumerate(){
                let column=if self.gallery_classic{index%columns}else{heights.iter().enumerate().min_by(|a,b|a.1.total_cmp(b.1)).map(|(i,_)|i).unwrap_or(0)};
                let page=hit.pdf.as_ref().map(|p|p.page).or_else(||crate::pdf::is_pdf(&hit.path).then_some(1));
                let height=self.textures.get(&(hit.path.clone(),page,false.into())).map(|t|card_width*t.size_vec2().y/t.size_vec2().x).or_else(||self.picture_dimensions.get(&(hit.path.clone(),page)).map(|d|card_width*d.y/d.x.max(1.))).unwrap_or(self.gui.thumbnail_height);
                heights[column]+=height+self.gui.text_size*3.+24.;groups[column].push(index);
            }
            self.gallery_layout=Some((layout_key.0,layout_key.1,layout_key.2,layout_key.3,groups));
        }
        let groups=self.gallery_layout.as_ref().unwrap().4.clone();
        ui.scope(|ui| {
            ui.columns(columns, |panels| {
                for (column, ui) in panels.iter_mut().enumerate() {
                    for index in &groups[column] {let h=&hits[*index];
                        let card=egui::Frame::new()
                            .stroke(if boxed{egui::Stroke::new(1.,crate::approved_ui::EDGE)}else{egui::Stroke::NONE})
                            .inner_margin(if boxed{10.}else{0.})
                            .fill(crate::approved_ui::paper(ui))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y=5.;
                                    ui.set_width((card_width - inset).max(100.));

                                    if h.kind == "image" {
                                        if self
                                            .picture(
                                                ui,
                                                &h.path,
                                                Vec2::new(
                                                    (card_width - inset).max(100.),
                                                    self.gui.thumbnail_height,
                                                ),
                                                false,
                                            )
                                            .clicked()
                                        {
                                            self.preview = Some(h.path.clone());
                                        }
                                    } else if crate::pdf::is_pdf(&h.path) {
                                        let number = h.pdf.as_ref().map(|p|p.page).unwrap_or(1);
                                        if self.page_picture(ui,&h.path,Some(number),
                                            Vec2::new((card_width-inset).max(100.),self.gui.thumbnail_height),false).clicked() {
                                            self.open_pdf(h);
                                        }
                                        if let Some(page) = &h.pdf {
                                            ui.label(RichText::new(format!("PDF · Page {} / {}",page.page,page.pages)).strong());
                                        } else {
                                            ui.small("PDF · Update folder for page results");
                                        }

                                    } else if let Some(video) = &h.video {
                                        if self.video_result_thumbnail(ui, h, video).clicked() {
                                            self.play_video_hit(h, video.clone());
                                        }
                                        ui.small(&h.snippet);
                                    } else {
                                        ui.add_space(20.);
                                        ui.label(
                                            RichText::new(crate::preferences::kind_label(&h.kind).to_uppercase()).size(24.).weak(),
                                        );
                                        ui.label(h.snippet.chars().take(95).collect::<String>());
                                        ui.add_space(15.);
                                    }
                                    let title =
                                        h.path.file_name().unwrap_or_default().to_string_lossy();
                                    if self.gui.show_names||self.gui.show_scores||self.gui.show_paths{ui.add_space(7.);}
                                    let show_score = self.gui.show_scores && !self.names.rendering;
                                    let pdf = crate::pdf::is_pdf(&h.path);
                                    let can_skip = h.kind == "image" || pdf;
                                    if sidebar {
                                        ui.horizontal(|ui| {
                                            if show_score || can_skip {
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if can_skip {
                                                        ui.push_id(*index, |ui| self.result_skip_ui(ui, h));
                                                    }
                                                    if show_score {
                                                        ui.label(RichText::new(format!("{:.1}%", h.score * 100.)).monospace().small().weak());
                                                    }
                                                    if self.gui.show_names {
                                                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                            ui.add(egui::Label::new(title).truncate()).on_hover_text(display_path(&h.path));
                                                        });
                                                    }
                                                });
                                            } else if self.gui.show_names {
                                                ui.add(egui::Label::new(title).truncate()).on_hover_text(display_path(&h.path));
                                            }
                                        });
                                        ui.label(RichText::new(crate::preferences::kind_label(&h.kind)).monospace().small().weak());
                                    } else {
                                        if self.gui.show_names{ui.add(egui::Label::new(title).truncate()).on_hover_text(display_path(&h.path));}
                                        if show_score || can_skip {
                                            ui.horizontal_wrapped(|ui| {
                                                if show_score {
                                                    ui.small(format!("Score {:.1}%", h.score * 100.));
                                                }
                                                if can_skip {
                                                    ui.push_id(*index, |ui| self.result_skip_ui(ui, h));
                                                }
                                            });
                                        }
                                    }
                                    if self.gui.show_paths {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(display_path(&h.path))
                                                    .small()
                                                    .weak(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(display_path(&h.path));
                                    }
                                    if self.gui.show_scores && !self.names.rendering && h.penalty.abs() > 0.00001 {
                                        ui.small(format!(
                                            "Match {:.1}% · penalty {:.1}%",
                                            h.positive * 100.,
                                            h.penalty * 100.
                                        ));
                                    }
                                });
                            });
                        card.response.context_menu(|ui|{ui.style_mut().override_font_id=Some(egui::FontId::proportional(self.gui.text_size*0.75));
                                        if ui.button("Chat about this").clicked(){self.selected_result=Some(h.clone());self.attach_chat_source(&h.path,h.pdf.as_ref().map(|p|p.page));ui.close();}
                                        if crate::pdf::is_pdf(&h.path) && ui.button("View PDF").clicked() {
                                            self.open_pdf(h);
                                        }
                                        if h.kind == "image"
                                            && ui
                                                .button("Use image")
                                                .on_hover_text("Use as reference and search again")
                                                .clicked()
                                        {
                                            self.q.image = Some(h.path.clone());
                                            self.do_search();
                                        }
                                        if ui.button(if self.o.remote.is_some(){"Save original…"}else{"Show file"}).clicked() {
                                            self.open_original(&h.path, true);
                                        }
                                                            });
                        ui.add_space(13.6);
                    }
                }
            });
        });
        ui.add_space(16.);
        if sidebar {
            use crate::approved_ui::{centered_row, page_button, page_button_width};
            ui.vertical_centered(|ui| { ui.small(format!("Results · page {}", self.page + 1)); });
            let gap = ui.spacing().item_spacing.x;
            let width = page_button_width(ui, "Previous page") + page_button_width(ui, "Next page") + gap;
            let center = ui.available_rect_before_wrap().center().x;
            let previous = self.page > 0;
            let next = (self.page + 1) * self.gui.results_per_page < self.hits.len();
            let row = centered_row(ui, width, |ui| {
                if page_button(ui, "Previous page", false, previous).clicked() { self.page -= 1; }
                if page_button(ui, "Next page", true, next).clicked() { self.page += 1; }
            });
            if self.o.gui_smoke {
                self.diagnostic_evidence["result_pager_center_delta"] = serde_json::json!(row.response.rect.center().x - center);
            }
            return;
        }
        let wide=ui.available_width()>700.&&self.gui.text_size<20.;
        if wide{ui.horizontal(|ui|{crate::approved_ui::text(ui,&format!("Results · page {}",self.page+1),0.75);ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{if crate::approved_ui::page_button(ui,"Next page",true,(self.page+1)*self.gui.results_per_page<self.hits.len()).clicked(){self.page+=1;}if crate::approved_ui::page_button(ui,"Previous page",false,self.page>0).clicked(){self.page-=1;}});});}
        else{crate::approved_ui::text(ui,&format!("Results · page {}",self.page+1),0.75);ui.add_space(8.);ui.horizontal_wrapped(|ui|{if crate::approved_ui::page_button(ui,"Previous page",false,self.page>0).clicked(){self.page-=1;}if crate::approved_ui::page_button(ui,"Next page",true,(self.page+1)*self.gui.results_per_page<self.hits.len()).clicked(){self.page+=1;}});}

    }
    fn folder_scope_ui(&mut self,ui:&mut egui::Ui,height:f32){
        self.pdf_scope_ui(ui);
        self.folder_table_ui(ui,height.min(ui.available_height()));
    }
    fn negative_image_ui(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Negative image · optional").strong());
            ui.small(
                "Reduce matches that resemble this image. This works with text or image searches.",
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if self.q.ignore_image.is_some() {
                        "Change negative image…"
                    } else {
                        "Choose negative image…"
                    })
                    .clicked()
                {
                    if let Some(p) = platform::choose(false) {
                        self.q.ignore_image = Some(p);
                    }
                }
                if self.q.ignore_image.is_some() && ui.button("Clear negative image").clicked() {
                    self.q.ignore_image = None;
                }
            });
            if let Some(p) = self.q.ignore_image.clone() {
                self.picture(
                    ui,
                    &p,
                    Vec2::new(ui.available_width().min(160.), 100.),
                    false,
                );
                ui.add(
                    egui::Label::new(p.file_name().unwrap_or_default().to_string_lossy())
                        .truncate(),
                )
                .on_hover_text(display_path(&p));
                ui.label("Negative image weight");
                crate::approved_ui::numeric_slider(ui,&mut self.q.ignore_weight,0.,2.,0.01,100.,"%","Negative strength");
            }
        });
    }
    fn index_meter(&self, ui: &mut egui::Ui) {
        if let Some(p) = &self.index_progress {
            ui.label(format!("Embedding backend: {} · {}-dimension index", self.backend, self.settings_dimension));
            ui.small("Folder scanning and image preparation use the CPU; embeddings use the backend shown above.");
            let duration = |s: f64| {
                let n = s.max(0.) as u64;
                format!("{}:{:02}", n / 60, n % 60)
            };
            ui.label(
                RichText::new(format!("{} · {} / {}", p.phase, p.processed, counted(p.total, "file")))
                    .strong(),
            );
            if p.phase == "Scanning" {
                ui.spinner();
                ui.label(format!(
                    "{} checked · {} unchanged · elapsed {}",
                    counted(p.total, "file"),
                    p.metadata_skipped,
                    duration(p.elapsed_seconds)
                ));
            } else {
                if p.metadata_skipped > 0 {
                    ui.small(format!("Reused {} from the saved index without reading file contents.", counted(p.metadata_skipped, "unchanged file")));
                }
                ui.add(
                    egui::ProgressBar::new(if p.total > 0 {
                        p.processed as f32 / p.total as f32
                    } else {
                        0.
                    })
                    .show_percentage(),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{:.2} files/s processed", p.files_per_second));
                    ui.label(format!("{:.2} new files/s", p.new_files_per_second));
                    ui.label(format!(
                        "{} embedded · {} cached · {} skipped",
                        p.embedded, p.reused, p.failed
                    ));
                    ui.label(format!("Elapsed {}", duration(p.elapsed_seconds)));
                    if let Some(eta) = p.eta_seconds {
                        ui.label(format!("ETA {}", duration(eta)));
                    }
                });
            }
            ui.add(egui::Label::new(RichText::new(&self.index_status).small()).truncate())
                .on_hover_text(&self.index_status);
            if self.busy {
                ui.small("Search remains available using completed snapshots. Newly indexed files appear at checkpoints.");
                if p.phase == "Indexing" && p.total > 0 {
                    let (search, cache) = vector_storage(p.total, self.settings_dimension);
                    ui.small(format!("Estimated vector storage for {1} is {0}, assuming one vector per file. Metadata is extra.",
                        storage_size(search.saturating_add(cache)), counted(p.total, "file")));
                }
            }
        }
    }
    fn preview_position(&mut self, path: &Path) -> &PreviewPosition {
        let names = self.names.rendering;
        if !self.preview_position.as_ref().is_some_and(|p| p.path == path && p.names == names) {
            let mut at = None;
            let mut count = 0;
            let mut previous = None;
            let mut next = None;
            for (row, hit) in self.hits.iter().enumerate().filter(|(_, hit)| hit.kind == "image") {
                count += 1;
                if at.is_some() {
                    next.get_or_insert(row);
                } else if hit.path == path {
                    at = Some(count);
                } else {
                    previous = Some(row);
                }
            }
            if at.is_none() {
                count = 1;
                previous = None;
            }
            self.preview_position = Some(PreviewPosition {
                path: path.into(), names, at: at.unwrap_or(1), count, previous, next,
            });
        }
        self.preview_position.as_ref().unwrap()
    }

    fn move_preview(&mut self, delta: isize) {
        let Some(path) = self.preview.clone() else { return; };
        let position = self.preview_position(&path);
        let row = if delta < 0 { position.previous } else { position.next };
        if let Some((row, hit)) = row.and_then(|row| self.hits.get(row).map(|hit| (row, hit))) {
            self.preview = Some(hit.path.clone());
            self.page = row / self.gui.results_per_page;
        }
    }
    fn preview_ui(&mut self, ctx: &egui::Context) {
        use crate::approved_ui::{button_width, centered_row};
        let Some(path) = self.preview.clone() else {
            self.preview_position = None;
            self.gif_preview.clear();
            return;
        };
        let animated = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gif"));
        if animated {
            self.gif_preview.show(&path, self.o.remote.clone(), ctx);
        } else {
            self.gif_preview.clear();
        }
        let key = (path.clone(), None, PictureKind::Viewer);
        if self.gif_preview.texture.is_none() && !self.textures.contains_key(&key) {
            self.request_picture(&path, true);
        }
        let still = if self.textures.contains_key(&key) { key.clone() }
            else { (path.clone(), None, PictureKind::Thumb) };
        let texture = self.gif_preview.texture.clone().or_else(|| {
            let texture = self.textures.get(&still)?.clone();
            self.texture_used.insert(still, ctx.cumulative_frame_nr());
            Some(texture)
        });
        let natural = texture.as_ref().map(egui::TextureHandle::size_vec2);
        let area = ctx.content_rect().shrink(8.);
        let size = Vec2::new((area.width() - 28.).clamp(40., 940.), (area.height() - 28.).clamp(40., 760.));
        let position = self.preview_position(&path);
        let count = format!("{} / {}", position.at, position.count);
        let (has_previous, has_next) = (position.previous.is_some(), position.next.is_some());
        let original = if self.o.remote.is_some() { "Save original…" } else { "Open original" };
        let failed = self.gif_preview.failed || (!animated && self.failed_pictures.contains(&key));
        let mut open = true;
        let shown = egui::Window::new("Image preview")
            .id(egui::Id::new("stable-image-preview"))
            .title_bar(false)
            .fixed_size(size)
            .constrain_to(area)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_width(size.x);
                if size.x < 520. || size.y < 355. {
                    let font = egui::FontId::proportional(self.gui.text_size * 0.72);
                    let style = ui.style_mut();
                    style.text_styles.insert(egui::TextStyle::Body, font.clone());
                    style.text_styles.insert(egui::TextStyle::Button, font);
                    style.spacing.interact_size.y = self.gui.text_size * 1.25;
                    style.spacing.button_padding.y = 3.;
                    style.spacing.item_spacing.y = 4.;
                }
                ui.horizontal(|ui| {
                    let title_width = (ui.available_width() - button_width(ui, "Close") - ui.spacing().item_spacing.x).max(1.);
                    let title = format!("Image preview · {}", path.file_name().unwrap_or_default().to_string_lossy());
                    ui.add_sized([title_width, ui.spacing().interact_size.y], egui::Label::new(RichText::new(title).strong()).truncate())
                        .on_hover_text(display_path(&path));
                    if ui.button("Close").clicked() {
                        open = false;
                    }
                });
                ui.separator();
                let footer = egui::Panel::bottom("image-preview-actions").resizable(false)
                    .default_size((ui.spacing().interact_size.y + ui.spacing().item_spacing.y) * 4.)
                    .frame(egui::Frame::NONE).show_inside(ui, |ui| {
                    let gap = ui.spacing().item_spacing.x;
                    let glyph = ui.text_style_height(&egui::TextStyle::Button);
                    let body = egui::TextStyle::Body.resolve(ui.style());
                    let count_width = ui.painter().layout_no_wrap(count.clone(), body, ui.visuals().text_color()).size().x;
                    let navigation_width = button_width(ui, "Previous") + button_width(ui, "Next")
                        + count_width + 2. * (glyph + ui.spacing().icon_spacing + gap);
                    let row = centered_row(ui, navigation_width, |ui| {
                        let previous = navigation_button(ui, "Previous", false, has_previous);
                        let number = ui.label(count);
                        let next = navigation_button(ui, "Next", true, has_next);
                        if previous.clicked() { self.move_preview(-1); }
                        if next.clicked() { self.move_preview(1); }
                        previous.rect.union(number.rect).union(next.rect)
                    });
                    if self.o.gui_smoke {
                        self.diagnostic_evidence["image_pager_delta"] = (row.inner.center().x - ui.max_rect().center().x).into();
                    }
                    ui.vertical_centered(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            self.preview_score_ui(ui, &path, None);
                            self.preview_skip_ui(ui, &path, false);
                            self.useless_report_button(ui, &path, None);
                        });
                        if failed {
                            if self.gif_preview.failed { ui.small("GIF animation unavailable"); }
                            if ui.button("Retry image").clicked() {
                                self.gif_preview.clear();
                                self.failed_pictures.remove(&key);
                            }
                        }
                    });
                    let labels = ["Chat about this", "Use reference", "Use negative", "Search this folder only", original];
                    let actions_width = labels.iter().map(|label| button_width(ui, label)).sum::<f32>() + 4. * gap;
                    centered_row(ui, actions_width, |ui| {
                        if ui.add(egui::Button::new("Chat about this").wrap_mode(egui::TextWrapMode::Extend)).clicked(){self.attach_chat_source(&path,None);self.preview=None;self.gif_preview.clear();}
                        if ui
                            .add_enabled(!self.searching, egui::Button::new("Use reference").wrap_mode(egui::TextWrapMode::Extend))
                            .clicked()
                        {
                            self.q.image = Some(path.clone());
                            self.preview = None;
                            self.do_search();
                        }
                        if ui.add(egui::Button::new("Use negative").wrap_mode(egui::TextWrapMode::Extend)).clicked() {
                            self.q.ignore_image = Some(path.clone());
                            self.preview = None;
                        }
                        if let Some(folder) = path.parent() {
                            if ui.add_enabled(self.ready && !self.searching, egui::Button::new("Search this folder only").wrap_mode(egui::TextWrapMode::Extend))
                                .on_hover_text(format!("Run the current search in {} without subfolders", display_path(folder)))
                                .clicked()
                            {
                                self.search_picture_folder(folder.to_path_buf());
                            }
                        }
                        if ui.add(egui::Button::new(original).wrap_mode(egui::TextWrapMode::Extend)).clicked() {
                            self.open_original(&path, false);
                        }
                    });
                });
                if self.o.gui_smoke {
                    self.diagnostic_evidence["image_preview_actions"] = serde_json::json!({
                        "top": footer.response.rect.top(), "bottom": footer.response.rect.bottom(),
                        "window_bottom": area.bottom(),
                    });
                }
                let available = ui.available_size().max(Vec2::splat(1.));
                let (canvas, _) = ui.allocate_exact_size(available, egui::Sense::hover());
                if let (Some(texture), Some(natural)) = (&texture, natural) {
                    let scale = (canvas.width() / natural.x).min(canvas.height() / natural.y);
                    let target = egui::Rect::from_center_size(canvas.center(), natural * scale);
                    crate::pixel_ui::preserve_image(ui, target, texture.id());
                    if self.o.gui_smoke {
                        self.diagnostic_evidence["image_stage"] =
                            serde_json::json!({"width":target.width(),"height":target.height(),"center":target.center().x,
                                "zoomed":target.width()*ctx.pixels_per_point()>natural.x+1.});
                    }
                } else {
                    ui.painter().text(
                        canvas.center(),
                        egui::Align2::CENTER_CENTER,
                        if failed { "Preview unavailable" } else if animated { "Loading GIF…" } else { "Loading image…" },
                        egui::FontId::proportional(self.gui.text_size),
                        ui.visuals().text_color(),
                    );
                }
            });
        if let Some(r) = shown {
            self.last_preview_rect = Some(r.response.rect);
        }
        if !open {
            self.preview = None;
            self.gif_preview.clear();
        }
    }
    fn open_pdf(&mut self, hit: &Hit) {
        let page = hit.pdf.as_ref().map(|p|p.page).unwrap_or(1);
        let pages = hit.pdf.as_ref().map(|p|p.pages)
            .or_else(||self.pdf_pages.get(&hit.path).copied()).unwrap_or(page);
        self.preview = None;
        self.pdf_preview = Some(PdfPreview { path: hit.path.clone(),page,pages,zoom:1. });
    }
    fn pdf_preview_ui(&mut self, ctx: &egui::Context) {
        let Some(mut preview) = self.pdf_preview.clone() else { return };
        if let Some(pages) = self.pdf_pages.get(&preview.path) { preview.pages = *pages; }
        preview.page = preview.page.clamp(1,preview.pages.max(1));
        let mut matching = self.hits.iter().filter(|h|h.path==preview.path)
            .filter_map(|h|h.pdf.as_ref().map(|p|p.page)).collect::<Vec<_>>();
        matching.sort_unstable(); matching.dedup();
        let area = ctx.content_rect().shrink(24.);
        let size = Vec2::new(area.width().min(1100.),area.height().min(1000.));
        let mut open = true;
        let mut open_chat = false;
        let shown=egui::Window::new("PDF preview")
            .id(egui::Id::new("stable-pdf-preview"))
            .open(&mut open).collapsible(false).vscroll(true)
            .fixed_rect(egui::Rect::from_center_size(area.center(),size))
            .order(egui::Order::Foreground).show(ctx,|ui| {
                let content_top = ui.cursor().top();
                ui.add(egui::Label::new(RichText::new(preview.path.file_name().unwrap_or_default().to_string_lossy()).strong()).truncate())
                    .on_hover_text(display_path(&preview.path));
                ui.horizontal_wrapped(|ui| {
                    if navigation_button(ui,"Previous",false,preview.page>1).clicked() { preview.page-=1; }
                    ui.add(egui::DragValue::new(&mut preview.page).prefix("Page ").range(1..=preview.pages.max(1)).speed(0.1));
                    ui.label(format!("/ {}",preview.pages));
                    if navigation_button(ui,"Next",true,preview.page<preview.pages).clicked() { preview.page+=1; }
                });
                ui.horizontal_wrapped(|ui| {
                    if !matching.is_empty() {
                        egui::ComboBox::from_id_salt("pdf-matching-pages").width(190.).selected_text("Matching pages").show_ui(ui,|ui| {
                            for page in &matching { ui.selectable_value(&mut preview.page,*page,format!("Page {page}")); }
                        });
                    }
                    egui::ComboBox::from_id_salt("pdf-zoom").width(100.)
                        .selected_text(format!("{:.0}%",preview.zoom*100.)).show_ui(ui,|ui| {
                            if ui.button("Fit page").clicked() { preview.zoom=1.; ui.close(); }
                            for zoom in [0.5,1.,1.5,2.,3.,4.] {
                                ui.selectable_value(&mut preview.zoom,zoom,format!("{:.0}%",zoom*100.));
                            }
                        }).response.on_hover_text("PDF page zoom");
                    ui.menu_button("File",|ui| {
                        if ui.button("Chat about this page").clicked(){self.attach_chat_source(&preview.path,Some(preview.page));open_chat=true;ui.close();}
                        if ui.button(if self.o.remote.is_some(){"Save original…"}else{"Open original"}).clicked() { self.open_original(&preview.path,false); ui.close(); }
                        if self.o.remote.is_none()&&ui.button("Show file").clicked() { platform::reveal(&preview.path,true); ui.close(); }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    self.pdf_toggle_ui(ui, &preview.path, "Look only in this PDF");
                    self.preview_score_ui(ui, &preview.path, Some(preview.page));
                    self.preview_skip_ui(ui, &preview.path, true);
                    self.useless_report_button(ui, &preview.path, Some(preview.page));
                });
                let gap=ui.spacing().item_spacing.x;
                let cell_width=ui.painter().layout_no_wrap(format!("Page {}",preview.pages),egui::TextStyle::Small.resolve(ui.style()),ui.visuals().text_color()).size().x.max(60.)+gap;
                let strip_height=80.+ui.text_style_height(&egui::TextStyle::Small)+ui.spacing().item_spacing.y;
                egui::ScrollArea::horizontal().id_salt(("all-pdf-pages",&preview.path)).max_height(120.).show_viewport(ui,|ui,viewport|{
                    ui.set_min_size(Vec2::new(cell_width*preview.pages as f32,strip_height));
                    let origin=ui.min_rect().min;
                    let first=(viewport.min.x/cell_width).floor().max(0.) as u32;
                    let end=((viewport.max.x/cell_width).ceil() as u32).min(preview.pages);
                    for index in first..end {
                        let page=index+1;
                        let rect=egui::Rect::from_min_size(origin+Vec2::new(index as f32*cell_width,0.),Vec2::new(cell_width-gap,strip_height));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)),|ui|{
                            if self.page_picture_kind(ui,&preview.path,Some(page),Vec2::new(60.,80.),PictureKind::Strip,true).clicked(){preview.page=page;}
                            ui.small(format!("Page {page}"));
                        });
                    }
                    if self.o.gui_smoke{self.layout_checks.insert("pdf-pages".into(),serde_json::json!({"all_pages":true,"total":preview.pages,"search_matches":matching.len(),"rendered":end.saturating_sub(first)}));}
                });
                let key = (preview.path.clone(),Some(preview.page),true.into());
                self.request_page_picture(&preview.path,Some(preview.page),true);
                let display_key=if self.textures.contains_key(&key){key.clone()}else{(preview.path.clone(),Some(preview.page),false.into())};
                let used = ui.cursor().top()-content_top;
                let height = (size.y-used-ui.text_style_height(&egui::TextStyle::Body)*2.5-62.).max(100.);
                let width = ui.available_width();
                egui::Frame::new().fill(Color32::from_gray(42)).inner_margin(10.).show(ui,|ui| {
                    ui.set_min_width((width-20.).max(50.));
                    egui::ScrollArea::both().id_salt(("pdf-page-scroll",&preview.path,preview.page))
                        .max_height(height).show(ui,|ui| {
                            ui.set_min_size(Vec2::new((width-24.).max(50.),height));
                            if let Some(texture) = self.textures.get(&display_key) {
                                self.texture_used.insert(display_key.clone(),ctx.cumulative_frame_nr());
                                let original = texture.size_vec2()/ctx.pixels_per_point();
                                let fit = ((width-24.).max(50.)/original.x).min(height/original.y);
                                let page_size = original*fit*preview.zoom;
                                ui.horizontal(|ui| {
                                    ui.add_space(((width-24.-page_size.x)/2.).max(0.));
                                    let response=ui.add(egui::Image::new((texture.id(),page_size)).tint(Color32::TRANSPARENT));crate::pixel_ui::preserve_image(ui,response.rect,texture.id());
                                });
                            } else {
                                self.request_page_picture(&preview.path,Some(preview.page),true);
                                ui.set_min_size(Vec2::new((width-24.).max(50.),height));
                                if let Some(error) = self.picture_errors.get(&key).cloned() {
                                    ui.label(format!("Cannot render this PDF page: {error}"));
                                    if ui.button("Retry page").clicked() {
                                        self.failed_pictures.remove(&key);
                                        self.picture_errors.remove(&key);
                                        self.request_page_picture(&preview.path,Some(preview.page),true);
                                    }
                                } else { ui.spinner(); ui.label("Rendering PDF page…"); }
                            }
                        });
                });
                if display_key!=key&&self.textures.contains_key(&display_key){
                    if self.failed_pictures.contains(&key){ui.horizontal(|ui|{ui.small("Full preview unavailable; showing thumbnail.");if ui.button("Retry full preview").clicked(){self.failed_pictures.remove(&key);self.picture_errors.remove(&key);self.request_page_picture(&preview.path,Some(preview.page),true);}});}else{ui.small("Loading full preview; showing thumbnail.");}
                }
                if matching.is_empty() { ui.small("Update this folder to find individual PDF pages in search."); }
                ui.small("Left / right: previous / next page · Scroll to read · Esc: close");
            });
        self.pdf_preview = if open && !open_chat {Some(preview)} else {None};
    }
    fn library_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Library & indexing");
        if let Some(source) = &self.o.readonly_source {
            ui.label(format!("Read-only index · {}", display_path(source)));
            ui.label("Search uses the published library. LIVE manages indexing and folder labels.");
            return;
        }
        if self.o.remote.is_some() {ui.label("Your shared folders are available in Search. Library updates are managed by the host's administrator.");return;}
        let busy = self.busy || self.scheduled_indexing;
        let timer_was_open = self.index_schedule_ui.is_open();
        let mut capture = (self.o.gui_smoke && self.smoke_stage > 0 && std::env::args().any(|arg| arg == "--index-schedule-ui-check"))
            .then(|| {
                if std::env::args().any(|arg| arg == "--index-schedule-audit") {
                    !matches!(self.smoke_stage.saturating_sub(1) % 10, 0 | 8)
                } else {
                    self.smoke_stage % 2 == 0
                }
            });
        ui.label(RichText::new("Each folder has its own index and vectors. Unchanged images reuse their embeddings.").weak());
        ui.label("PDF pages are searchable by text and appearance. Update an existing PDF folder once to enable page results.");
        ui.add_space(12.);
        let folder_editor = ui.scope(|ui| {
            ui.label("Folder");
            let selected = self.index_path.trim();
            egui::ComboBox::from_id_salt("label-folder")
                .selected_text(if selected.is_empty() { "Choose an indexed folder or subsection" } else { selected })
                .width(ui.available_width().min(600.))
                .truncate()
                .show_ui(ui, |ui| {
                    for folder in &self.folder_tree.folders {
                        let path = display_path(&folder.path);
                        if ui.selectable_label(self.index_path == path, &path).clicked() {
                            self.index_path = path;
                            self.index_label = None;
                        }
                    }
                });
            crate::approved_ui::input(ui, &mut self.index_path, "Folder path", false);
            let can_edit = self.ready && !busy && !timer_was_open;
            if ui.add_enabled(!timer_was_open, egui::Button::new("Browse…")).clicked()
                && let Some(path) = platform::choose(true)
            {
                self.index_path = display_path(&path);
                self.index_label = None;
            }
            let input = self.index_path.trim().trim_matches('"');
            let path = (!input.is_empty()).then(|| canonical(Path::new(input)).ok()).flatten()
                .filter(|path| path.is_dir() && !under(path, &self.o.private_data));
            let labels = crate::folder_labels::load(&self.o.data);
            self.index_label = match (&path, &labels) {
                (Some(path), Ok(labels)) => {
                    let saved = labels.get(path);
                    match self.index_label.take() {
                        Some(edit) if edit.path == *path && edit.draft != edit.saved && edit.draft != saved => Some(edit),
                        _ => Some(FolderLabelEdit { path: path.clone(), saved, draft: saved }),
                    }
                }
                _ => None,
            };
            use crate::folder_labels::ContentLevel;
            let mut save = false;
            let mut index = false;
            ui.add_enabled_ui(can_edit, |ui| {
                if let Some(edit) = &mut self.index_label {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Content level");
                        let mut level = edit.draft.content_level();
                        let before = level;
                        egui::ComboBox::from_id_salt("folder-content-level")
                            .selected_text(format!("{level:?}"))
                            .show_ui(ui, |ui| {
                                for choice in [ContentLevel::Standard, ContentLevel::Spicy, ContentLevel::Degenerate] {
                                    ui.selectable_value(&mut level, choice, format!("{choice:?}"));
                                }
                            });
                        if level != before {
                            edit.draft.spicy = level == ContentLevel::Spicy;
                            edit.draft.degenerate = level == ContentLevel::Degenerate;
                        }
                        ui.checkbox(&mut edit.draft.course, "Course");
                    });
                    ui.small("Folder labels apply to descendants. Course includes every file in the folder.");
                }
                ui.horizontal_wrapped(|ui| {
                    let changed = self.index_label.as_ref().is_some_and(|edit| edit.saved != edit.draft);
                    save = ui.add_enabled(changed, egui::Button::new("Save labels")).clicked();
                    index = ui.add_enabled(path.is_some() && labels.is_ok() && !self.kinds.is_empty(),
                        egui::Button::new("Add & index")).clicked();
                });
            });
            if let Err(error) = labels {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if save && let Some(edit) = self.index_label.clone() {
                self.send(Command::Labels { path: edit.path, label: edit.draft, expected: edit.saved, library_editor: true });
            }
            if index && let Some(path) = path {
                let kinds = self.kinds.clone();
                if let Some(edit) = self.index_label.clone().filter(|edit| edit.saved != edit.draft) {
                    self.send(Command::IndexWithLabels(edit, kinds));
                } else {
                    self.send(Command::Index(vec![path], kinds));
                }
            }
        }).response.rect;
        let before_kinds=self.kinds.clone();
        ui.horizontal_wrapped(|ui| {
            for k in crate::preferences::INDEX_KINDS {
                let mut on = self.kinds.contains(k);
                if ui.checkbox(&mut on, crate::preferences::kind_label(k)).changed() && !timer_was_open {
                    if on {
                        self.kinds.insert(k.into());
                    } else {
                        self.kinds.remove(k);
                    }
                }
            }
            ui.small("Videos are discovered automatically; audio indexing remains experimental.");
        });
        if self.kinds!=before_kinds {
            if let Err(e)=crate::preferences::save_index_kinds(&self.o.home.join("data/settings.json"),&self.kinds){self.error=Some(e);}
        }
        if self.kinds.is_empty(){ui.small("Select at least one file type to index.");}
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.ready && !busy && !self.roots.is_empty() && !self.kinds.is_empty(),
                    egui::Button::new("Update all folders"),
                )
                .clicked()
                && !timer_was_open
            {
                self.send(Command::Index(
                    self.roots.iter().map(|r| r.path.clone()).collect(),
                    self.kinds.clone(),
                ));
            }
            if busy && !self.cleanup_running {
                ui.spinner();
                ui.label("Complete files are checkpointed.");
                if self.ready && ui.button("Cancel indexing").clicked() && !timer_was_open {
                    crate::debug_event!("cancel_indexing_clicked", serde_json::json!({}));
                    self.cancel.store(true, Ordering::Relaxed);
                    if let Some(remote)=self.o.remote.clone(){thread::spawn(move||{let _=remote.client.request("/refseek/v1/cancel",&serde_json::json!({}));});}
                }
            }
        });
        self.index_meter(ui);
        ui.separator();
        self.library_reports(ui);
        ui.separator();
        let roots = self.roots.clone();
        ui.scope(|ui| {
            for r in roots {
                let capture = capture.take();
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width() - 20.);
                    let path_key = key(&r.path);
                    let timer_ready = self.ready && !self.index_schedule_pending.contains(&path_key);
                    if let Some(command) = self.index_schedule_ui.folder_header(ui, &r.path, timer_ready, capture) {
                        if self.tx.send(command).is_err() {
                            self.error = Some("The library worker is unavailable. Restart Refseek.".into());
                        } else {
                            self.index_schedule_pending.insert(path_key);
                        }
                    }
                    if let Ok(labels) = crate::folder_labels::load(&self.o.data) {
                        let level = labels.content_level(&r.path);
                        if level != crate::folder_labels::ContentLevel::Standard {
                            ui.colored_label(Color32::from_rgb(222, 90, 0), format!("{level:?} folder"));
                        }
                        if ui.add_enabled(!timer_was_open, egui::Button::new("Edit labels")).clicked() {
                            self.index_path = display_path(&r.path);
                            ui.scroll_to_rect(folder_editor, Some(egui::Align::Min));
                        }
                    }
                    ui.label(format!(
                        "{} · {} · independent snapshot",
                        counted(r.files, "file"), counted(r.vectors, "vector")
                    ));
                    ui.label(format!("Saved index: {} · Indexed originals: {}",
                        storage_size(r.index_bytes), storage_size(r.source_bytes)))
                        .on_hover_text("Saved index includes metadata, search vectors and any style cache for the active snapshot. Indexed originals are measured at the last scan; earlier snapshots and model files are separate.");
                    let actions = ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                self.ready && !busy && !self.kinds.is_empty(),
                                egui::Button::new("Update this folder"),
                            )
                            .on_hover_text("Fast update compares saved file size and modified date. Use Verify file contents to detect edits that preserve both.")
                            .clicked()
                            && !timer_was_open
                        {
                            self.send(Command::Index(vec![r.path.clone()], self.kinds.clone()));
                        }
                        if ui.add_enabled(self.ready && !busy && !self.kinds.is_empty(), egui::Button::new("Verify file contents"))
                            .on_hover_text("Reads and hashes every file, then indexes any changed content. Use when files were edited while preserving their size and modified date.")
                            .clicked() && !timer_was_open {
                            self.send(Command::Verify(vec![r.path.clone()], self.kinds.clone()));
                        }
                        if ui.small_button("Open folder").clicked() && !timer_was_open {
                            if self.o.remote.is_none(){platform::reveal(&r.path, false);}
                        }
                        if ui
                            .add_enabled(
                                self.ready && !busy,
                                egui::Button::new("Remove from library"),
                            )
                            .clicked()
                            && !timer_was_open
                        {
                            self.send(Command::Remove(r.path.clone()));
                        }
                    });
                    if capture.is_some() {
                        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("index-schedule-actions"), actions.response.rect));
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(display_path(&self.o.data.join(&r.snapshot)))
                                .small(),
                        )
                        .truncate(),
                    );
                });
            }
            if self.roots.is_empty() {
                ui.label("No folders indexed yet. Add a folder above.");
            }
        });
    }
    fn library_reports(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.ready && !self.busy && !self.scheduled_indexing && self.o.data.join("catalog.json").is_file(),
                egui::Button::new("Clean up old snapshots")).clicked() && !self.index_schedule_ui.is_open() {
                self.send(Command::CleanupSnapshots);
            }
            let label = if self.index_details.is_some() { "Hide indexing details" } else { "Indexing details" };
            if ui.button(label).clicked() && !self.index_schedule_ui.is_open() {
                self.toggle_index_details();
            }
        });
        if self.cleanup_running {
            ui.label("Checking the active and recovery indexes, then removing old snapshots…");
        } else if let Some(result) = &self.last_cleanup {
            match result {
                Ok(r) if r.candidates == 0 => {
                    ui.label("Last cleanup: no old snapshots to remove. The active index and any recovery copy are already kept.");
                }
                Ok(r) => {
                    ui.label(format!("Last cleanup removed {} and freed {}.", counted(r.removed, "old snapshot"), storage_size(r.freed_bytes)));
                    if r.failed != 0 {
                        ui.label(format!("Could not fully remove {}. Try cleanup again.", counted(r.failed, "snapshot")));
                    }
                }
                Err(e) => { ui.colored_label(ui.visuals().error_fg_color, format!("Cleanup failed: {e}")); }
            }
        } else {
            ui.small("Refseek keeps the active index and one recovery copy. It removes older snapshots after each changed index is saved.");
        }
        if let Some(details) = &self.index_details {
            match details {
                Err(e) => { ui.label(e); }
                Ok(stats) => {
                    ui.label(format!("Last scan {} · {} of {} processed in {:.1} seconds",
                        if stats.error.is_some() { "failed" } else if stats.cancelled { "cancelled" } else { "finished" }, stats.processed, counted(stats.discovered, "file"), stats.elapsed_seconds));
                    if let Some(error) = &stats.error { ui.label(error); }
                    ui.label(format!("{} embedded · {} reused · {} skipped · {} removed from index",
                        stats.embedded, stats.reused, stats.failed, stats.removed));
                    if stats.index_dimension != 0 {
                        ui.small(format!("{} dimensions · {:.1} s embedding · {:.1} s saving snapshots",
                            stats.index_dimension, stats.embedding_seconds, stats.snapshot_seconds));
                    }
                    if stats.preparation_workers>0 {
                        ui.small(format!("{} · {:.1} s waiting for prepared files",counted(stats.preparation_workers, "CPU preparation worker"),stats.preparation_wait_seconds));
                    }
                    if !stats.warnings.is_empty() {
                        egui::CollapsingHeader::new(format!("Warnings ({})", stats.warnings.len())).show(ui, |ui| {
                            for warning in &stats.warnings {
                                ui.label(warning);
                            }
                        });
                    }
                }
            }
        }
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        if self.o.choose_connection {
            ui.heading("Choose your library");
            ui.label("Connect to the Browser host for remote search, or choose this PC for local indexing.");
            ui.label("Local models and CUDA start only if you choose this PC's library.");
        }
        ui.label(RichText::new("Library connection").strong());
        ui.label("Paste the LAN address shown by Browser, or your configured Cloudflare HTTPS address.");
        crate::approved_ui::input(ui,&mut self.remote_url,"http://192.0.2.1:8100 or https://your-host",false);
        if let Some(result)=self.remote_auth_pending.as_ref().and_then(|rx|rx.try_recv().ok()) {
            self.remote_auth_pending=None;
            match result {Ok((remote,state)) if state["stage"]=="entry"=>{self.remote_entry_name=state["username"].as_str().unwrap_or("Shared entry").into();self.remote_entry=Some(remote);self.remote_user.clear();self.remote_password.clear();},Ok((remote,_))=>{self.remote_entry=None;let mut options=self.o.clone();options.remote=Some(remote);options.remote_credentials=None;if let Err(e)=self.change_connection(options){self.error=Some(e);}},Err(e)=>self.error=Some(e)}
        }
        if self.remote_auth_pending.is_some(){ui.spinner();ui.label("Signing in securely…");ui.ctx().request_repaint_after(Duration::from_millis(50));}
        if self.remote_entry.is_some(){
            ui.label(format!("{} lets you create your own account. Choose a new username and password, or sign in to the account you already created.",self.remote_entry_name));
            ui.horizontal_wrapped(|ui|{ui.selectable_value(&mut self.remote_register,true,"Create my account");ui.selectable_value(&mut self.remote_register,false,"Sign in to my account");});
        }
        if self.remote_entry.is_none(){ui.checkbox(&mut self.remote_register,"Create an account with an invite key");if self.remote_register{ui.label("Invite key");crate::approved_ui::input(ui,&mut self.remote_invite,"One-time key from the host",true);}}
        ui.label(if self.remote_entry.is_some(){"Your personal username"}else{"Username"});crate::approved_ui::input(ui,&mut self.remote_user,"Username",false);
        ui.label(if self.remote_register&&self.remote_entry.is_some(){"Your new password — 15–128 characters"}else{"Password"});crate::approved_ui::input(ui,&mut self.remote_password,"Kept only for this connection",true);
        if self.remote_register{ui.label("Repeat your new password");crate::approved_ui::input(ui,&mut self.remote_confirm,"Repeat password",true);}
        egui::CollapsingHeader::new("Forgot password?").show(ui,|ui|{ui.label("Forgot your password? DM me on Discord for help.");});
        ui.horizontal_wrapped(|ui|{
            if ui.add_enabled(self.remote_auth_pending.is_none(),egui::Button::new(if self.remote_entry.is_none(){"Connect to server"}else if self.remote_register{"Create my account"}else{"Sign in to my account"})).clicked(){
                if self.remote_register&&self.remote_password!=self.remote_confirm{self.error=Some("The passwords do not match".into());}
                else {
                    let remote=self.remote_entry.clone().map(Ok).unwrap_or_else(||crate::network::Remote::new(&self.remote_url));
                    match remote {Err(e)=>self.error=Some(e),Ok(remote)=>{let name=self.remote_user.trim().to_string();let password=std::mem::take(&mut self.remote_password);self.remote_confirm.clear();let invite=self.remote_invite.trim().to_string();let member=self.remote_entry.is_some();let register=self.remote_register;let(tx,rx)=mpsc::channel();self.remote_auth_pending=Some(rx);thread::spawn(move||{let result=if member{remote.client.member_auth(&name,&password,register)}else if register{remote.client.invite_auth(&invite,&name,&password)}else if name.is_empty(){Ok(serde_json::json!({"stage":"authenticated"}))}else{remote.client.login_stage(&name,&password)};let _=tx.send(result.map(|state|(remote,state)));});}}
                }
            }
            if self.remote_entry.is_some()&&ui.button("Use a different entry").clicked(){if let Some(remote)=self.remote_entry.take(){thread::spawn(move||{let _=remote.client.request("/api/logout",&serde_json::json!({}));});}self.remote_user.clear();self.remote_password.clear();}
            if ui.add_enabled(self.remote_auth_pending.is_none(),egui::Button::new("Use this PC's library")).clicked(){let mut options=self.o.clone();options.remote=None;options.remote_credentials=None;self.remote_url.clear();self.remote_entry=None;if let Err(e)=self.change_connection(options){self.error=Some(e);}}
        });
        if self.o.remote.is_none() {
            ui.label("Native library folder (existing catalogs keep their dimension and vectors)");
            crate::approved_ui::input(ui,&mut self.library_path,"Library folder",false);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Choose library folder…").clicked(){if let Some(path)=platform::choose(true){self.library_path=display_path(&path);}}
                if ui.add_enabled(!self.busy,egui::Button::new("Load this library")).clicked(){
                    let result=(||->Res<Options>{let path=canonical(&PathBuf::from(self.library_path.trim()))?;
                        let dimension=Library::dimension_on_disk(&path)?.ok_or("Select an existing native library folder containing catalog.json")?;
                        let mut options=self.o.clone();options.data=path;options.dimension=dimension;Ok(options)})();
                    match result {Ok(options)=>if let Err(error)=self.change_connection(options){self.error=Some(error)},Err(error)=>self.error=Some(error)}
                }
            });
        }
        if self.o.choose_connection {return;}
        if self.o.remote.is_none(){
            let mut shared=self.o.shared_api;
            if ui.checkbox(&mut shared,"Enable optional shared-library API for Browser and remote Desktop").changed(){
                let mut options=self.o.clone();options.shared_api=shared;if let Err(e)=self.change_connection(options){self.error=Some(e);}
            }
            if self.o.shared_api {ui.small("Browser connects to this native library. Enable LAN access in the Browser launcher and copy its displayed address.");}
        } else {ui.small("The connected host owns indexing and originals. Previews load on demand; the image collection is not copied to this PC.");}
        ui.separator();
        ui.label("Appearance changes apply immediately and are saved on this PC.");
        self.appearance_ui(ui);
        self.content_visibility_ui(ui);
        self.useless_filter_ui(ui);
        if self.o.remote.is_some()&&!self.remote_owner{return;}
        ui.add_space(12.);
        ui.separator();
        let model_heading = ui.heading("Local model");
        if self.o.gui_smoke && ((self.smoke_stage == 6 && std::env::args().any(|s| s == "--feature-gui-check"))
            || (self.smoke_stage == 14 && std::env::args().any(|s|s=="--interaction-smoke"))) {
            model_heading.scroll_to_me(Some(egui::Align::Min));
        }
        ui.add_space(12.);
        ui.label(RichText::new(&self.backend).strong().size(20.));
        ui.label("EmbeddingGemma 2 Q8 · native output 768 dimensions · llama.cpp CUDA b11770 · CPU/Vulkan b11741");
        ui.add_space(12.);
        ui.label(RichText::new("Image preparation workers").strong());
        let before_workers=self.prepare_workers;
        ui.add_enabled_ui(self.ready && !self.busy,|ui|{
            ui.horizontal_wrapped(|ui|{
                let mut automatic=self.prepare_workers==0;
                if ui.checkbox(&mut automatic,"Auto").changed(){
                    self.prepare_workers=if automatic {0}else{crate::image_pipeline::worker_count(crate::image_pipeline::DEFAULT_WORKERS)};
                }
                let mut custom=self.prepare_workers.max(1);
                if ui.add_enabled(!automatic,egui::DragValue::new(&mut custom)
                    .range(1..=crate::image_pipeline::maximum_workers()).speed(1.)
                    .update_while_editing(false).suffix(" CPU workers")).changed(){self.prepare_workers=custom;}
                if automatic {ui.label(counted(crate::image_pipeline::worker_count(0), "worker"));}
            });
        });
        ui.small(format!("Default: 2 CPU workers. Enter any count from 1 to {}. Changes apply to the next indexing job and are remembered.",crate::image_pipeline::maximum_workers()));
        ui.small("Prepares full images on the CPU while the GPU embeds earlier images. A bounded queue limits memory use.");
        if before_workers!=self.prepare_workers {
            match crate::preferences::merge(&self.o.home.join("data/settings.json"),"prepare_workers",serde_json::json!(self.prepare_workers)) {
                Ok(())=>self.send(Command::PreparationWorkers(self.prepare_workers)),Err(e)=>self.error=Some(e),
            }
        }
        ui.add_space(12.);
        ui.label(RichText::new("Index dimensions").strong());
        let before_dimension = self.settings_dimension;
        ui.add_enabled_ui(self.ready && !self.busy && !self.searching && !self.dimension_locked && self.o.readonly_source.is_none(), |ui| {
            egui::ComboBox::from_id_salt("index-dimension")
                .selected_text(format!("{} dimensions", self.settings_dimension))
                .show_ui(ui, |ui| {
                    for d in [768, 512, 256, 128] {
                        ui.selectable_value(&mut self.settings_dimension, d,
                            format!("{d}{}", if d == DEFAULT_INDEX_DIMENSION {" · default"} else {""}));
                    }
                });
        });
        if before_dimension != self.settings_dimension { self.send(Command::Dimension(self.settings_dimension)); }
        if self.dimension_locked {
            ui.small(format!("Detected existing {}-dimension library. Its dimension is kept; use a new library folder for a different size.", self.settings_dimension));
        } else { ui.small("Choose before indexing. New libraries default to 768; all folders in a library use the same dimension."); }
        ui.label(RichText::new("Estimated vector storage for 10,000 files").strong());
        for dimension in INDEX_DIMENSIONS {
            let (search, cache) = vector_storage(10_000, dimension);
            let label = if cache == 0 {
                format!("{dimension}: {} total (no separate style cache)", storage_size(search))
            } else {
                format!("{dimension}: {} total ({} search + {} style)",
                    storage_size(search.saturating_add(cache)), storage_size(search), storage_size(cache))
            };
            ui.small(label);
        }
        ui.small("Assumes one vector per file, as with images. Books can use more. Metadata and the recovery copy are extra. Smaller dimensions keep a separate 768-dimension cache for trained Style; at 768, search and Style share the same vectors.");
        if self.settings_dimension == 128 { ui.colored_label(Color32::YELLOW, "128 dimensions reduces image retrieval quality; prefer 768 for artwork."); }
        ui.add_space(15.);
        ui.label("Backend for the next launch");
        let before = self.settings_backend.clone();
        egui::ComboBox::from_id_salt("backend")
            .selected_text(&self.settings_backend)
            .show_ui(ui, |ui| {
                for (k, l) in [
                    ("auto", "Auto (CUDA, Vulkan, CPU)"),
                    ("cuda", "CUDA"),
                    ("vulkan", "Vulkan"),
                    ("cpu", "CPU"),
                ] {
                    ui.selectable_value(&mut self.settings_backend, k.into(), l);
                }
            });
        if before != self.settings_backend {
            if let Err(e) = crate::preferences::merge(
                &self.o.home.join("data/settings.json"),
                "backend",
                serde_json::json!(self.settings_backend),
            ) {
                self.error = Some(e);
            }
        }
        ui.small(
            "Auto tries real text and image inference before accepting a device. Restart to apply.",
        );
        ui.add_space(18.);
        ui.label(RichText::new("Search defaults").strong());
        ui.label("Style: Contrastive style adapter, with its saved 50% blend.");
        ui.label("Subject, pose and other aspects: existing aspect projections.");
        ui.label("Similarity: original model embeddings.");
        ui.add_space(12.);
        ui.label("Style adapters retain the original 84-artist / 12,940-image full-data fit. Q8 probes and scoring parity do not establish retrieval quality on new images. Pose remains an experimental embedding projection.");
        ui.add_space(18.);
        ui.label(RichText::new("Everything stays beside the application").strong());
        ui.monospace(display_path(&self.o.home));
        ui.label(format!("Native library: {}", display_path(&self.o.data)));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Show native data").clicked() {
                platform::reveal(&self.o.home.join("data"), false);
            }
            if ui.button("Show model logs").clicked() {
                platform::reveal(&self.o.home.join("data/logs"), false);
            }
        });
        ui.add_space(10.);
        ui.label("Rust / egui window. A private model process uses loopback. No browser or GUI web server. The native library is separate from earlier editions.");
    }
    fn appearance_ui(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.);
        ui.label(RichText::new("Display").strong());
        ui.label(format!("UI scale: {:.0}% · relative to Windows display scaling", self.gui.scale * 100.));
        ui.horizontal_wrapped(|ui| {
            crate::approved_ui::numeric_slider_f32(ui,&mut self.gui.scale,0.75,2.,0.05,100.,"%","UI scale");
            if ui.small_button("100%").clicked() {
                self.gui.scale = 1.;
            }
        });
        ui.small("Ctrl + / Ctrl − to zoom · Ctrl 0 resets scaling");
        ui.label("Interface theme");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.gui.interface,"pixel-sidebar".into(),"Pixel Side");
            ui.selectable_value(&mut self.gui.interface,"cobalt-gelatin".into(),"Modern Side");
        });
        if ui.checkbox(&mut self.gui.show_chat_ad,"Show Photo Chat banner").changed() {
            self.chat_ad_dismissed = false;
        }
        ui.label("Theme");
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [
                ("dark", "Dark"),
                ("light", "Light"),
                ("system", "Follow Windows"),
            ] {
                ui.selectable_value(&mut self.gui.theme, key.into(), label);
            }
        });
        ui.label(format!("Text size: {:.0} pt", self.gui.text_size));
        crate::approved_ui::numeric_slider_f32(ui,&mut self.gui.text_size,12.,22.,1.,1.," pt","text size");
        ui.checkbox(&mut self.gui.compact, "Compact spacing and buttons");
        ui.add_space(12.);
        ui.label(RichText::new("Search result layout").strong());
        ui.label(format!("Preferred card width: {:.0} pt", self.gui.card_width));
        crate::approved_ui::numeric_slider_f32(ui,&mut self.gui.card_width,200.,400.,10.,1.," pt","card width");
        ui.label(format!("Thumbnail height: {:.0} pt", self.gui.thumbnail_height));
        crate::approved_ui::numeric_slider_f32(ui,&mut self.gui.thumbnail_height,100.,280.,10.,1.," pt","thumbnail height");
        ui.small("Images keep their full frame and aspect ratio.");
        ui.label("Results per page");
        egui::ComboBox::from_id_salt("page-size")
            .selected_text(self.gui.results_per_page.to_string())
            .show_ui(ui, |ui| {
                for n in [12, 24, 48, 96] {
                    ui.selectable_value(&mut self.gui.results_per_page, n, n.to_string());
                }
            });
        ui.checkbox(
            &mut self.gui.show_scores,
            "Show similarity scores and penalties",
        );
        ui.checkbox(&mut self.gui.show_names,"Show file names on result cards");
        ui.checkbox(
            &mut self.gui.show_paths,
            "Show full file paths on result cards",
        );
        ui.add_space(8.);
        if ui.button("Reset appearance & layout").clicked() {
            self.gui = GuiSettings::default();
        }
        if self.gui_save_at.is_some() {
            ui.small("Saving preferences…");
        } else {
            ui.small("Preferences saved automatically.");
        }
    }
    fn flush_gui(&mut self) {
        if self.gui_save_at.is_some() {
            match self.gui.save(&self.o.home.join("data/settings.json")) {
                Ok(()) => self.gui_save_at = None,
                Err(e) => {
                    self.error = Some(format!("Could not save GUI preferences: {e}"));
                    self.gui_save_at = None;
                }
            }
        }
    }
    fn image_retry_check(&mut self) -> Res<()> {
        if self.closing.load(Ordering::Relaxed) {
            return Ok(());
        }
        if Instant::now() > self.smoke_deadline {
            return Err("Image retry verification timed out".into());
        }
        if !self.ready || self.busy {
            return Ok(());
        }
        let path = self.o.home.join("verification/retry-image.png");
        let small = (path.clone(), None, false.into());
        let large = (path.clone(), None, true.into());
        match self.smoke_stage {
            0 => {
                std::fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
                if path.exists() { std::fs::remove_file(&path).map_err(err)?; }
                self.request_picture(&path, false);
                self.request_picture(&path, true);
                self.smoke_stage = 1;
            }
            1 if self.failed_pictures.contains(&small) && self.failed_pictures.contains(&large) => {
                if self.requested.contains(&small) || self.requested.contains(&large) {
                    return Err("Failed image requests remained pending".into());
                }
                crate::rpc::decoded(&self.assets.as_ref().unwrap().join("validation/b01-001.jpg"))?
                    .save(&path).map_err(err)?;
                self.failed_pictures.remove(&small);
                self.failed_pictures.remove(&large);
                self.request_picture(&path, false);
                self.request_picture(&path, true);
                self.smoke_stage = 2;
            }
            2 if self.textures.contains_key(&small) && self.textures.contains_key(&large) => {
                if self.requested.contains(&small) || self.requested.contains(&large)
                    || self.failed_pictures.contains(&small) || self.failed_pictures.contains(&large)
                {
                    return Err("Recovered images retained failed or pending state".into());
                }
                save_json(&self.o.report, &serde_json::json!({"small_recovered":true,"large_recovered":true,
                    "failed_requests_cleared":true,"backend":self.backend}))?;
                self.smoke_stage = 3;
                self.stop();
            }
            _ => {}
        }
        Ok(())
    }
    fn worker_failure_check(&mut self, ctx: &egui::Context) {
        if self.smoke_stage==0 && self.ready && !self.busy {
            self.send(Command::PreparationWorkers(self.prepare_workers));
            self.smoke_stage=1;
        }
        if self.smoke_stage==1 && self.stopped {
            let stayed_open=!self.closing.load(Ordering::Relaxed);
            self.diagnostic_evidence=serde_json::json!({"passed":stayed_open && self.error.is_some(),
                "worker_stopped":self.stopped,"window_close_requested":!stayed_open,"error":self.error});
            let _=save_json(&self.o.report,&self.diagnostic_evidence);
            self.smoke_stage=2;
            self.screenshot_at=Some(Instant::now()+Duration::from_secs(2));
        }
        if self.screenshot_at.is_some_and(|t|Instant::now()>t) {
            self.screenshot_at=None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        for event in ctx.input(|i|i.events.clone()) {
            if let egui::Event::Screenshot{image,..}=event {
                let raw=image.pixels.iter().flat_map(|p|p.to_array()).collect::<Vec<_>>();
                let path=self.o.home.join("verification/native-worker-error.png");
                let _=std::fs::create_dir_all(path.parent().unwrap());
                let saved=image::save_buffer(&path,&raw,image.size[0] as u32,image.size[1] as u32,image::ColorType::Rgba8).map_err(err);
                self.diagnostic_evidence["screenshot"]=serde_json::json!(path);
                self.diagnostic_evidence["screenshot_saved"]=serde_json::json!(saved.is_ok());
                let _=save_json(&self.o.report,&self.diagnostic_evidence);
                self.smoke_stage=3;
                self.stop();
            }
        }
        if Instant::now()>self.smoke_deadline && self.smoke_stage<3 {
            let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":"Worker failure diagnostic timed out"}));
            self.stop();
        }
    }
    fn smoke(&mut self, ctx: &egui::Context) {
        let report_check = std::env::args().any(|s| s == "--library-report-check");
        if !self.o.gui_smoke {
            return;
        }
        if std::env::args().any(|a| a == "--image-preview-check") {
            if let Err(error) = self.image_preview_check(ctx) {
                let _ = save_json(&self.o.report, &serde_json::json!({"passed":false,"error":error,"stage":self.smoke_stage}));
                self.stop();
            }
            return;
        }
        if std::env::args().any(|a| a == "--video-result-check") {
            if let Err(error) = self.video_result_check(ctx) {
                let _ = save_json(&self.o.report, &serde_json::json!({"passed": false, "error": error, "stage": self.smoke_stage}));
                self.stop();
            }
            return;
        }
        if std::env::args().any(|a|a=="--media-gui-check"||a=="--account-popup-check"||a=="--spicy-warning-check"){if let Err(e)=self.media_gui_check(ctx){let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e,"stage":self.smoke_stage}));self.stop();}return;}
        if std::env::args().any(|a|a=="--cobalt-ui-check"){self.cobalt_ui_check(ctx);return;}
        if std::env::args().any(|a|a=="--connection-choice-check") {
            let local_check=std::env::args().any(|a|a=="--connection-choice-local-check");
            if self.error.is_some()||Instant::now()>self.smoke_deadline {
                let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":self.error,"stage":self.smoke_stage}));self.stop();return;
            }
            if self.smoke_stage==0 {
                self.diagnostic_evidence=serde_json::json!({"choice_before_model":self.o.choose_connection&&self.thread.is_none()&&!self.busy&&self.stopped,
                    "local_model_started":false,"runtime_directory_created":self.o.home.join("data/runtime").exists(),
                    "backend_started":self.o.home.join("data/last-backend.json").exists(),"local_library_locked":self.o.data.join(".library.lock").exists()});
                if std::env::args().any(|a|a=="--large-connection-choice-check"){self.gui.scale=2.;self.gui.text_size=22.;self.gui.apply(ctx);}
                self.smoke_stage=1;self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));
            }
            if self.screenshot_at.is_some_and(|t|Instant::now()>t){self.screenshot_at=None;ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));}
            for event in ctx.input(|i|i.events.clone()){if let egui::Event::Screenshot{image,..}=event {
                let raw=image.pixels.iter().flat_map(|p|p.to_array()).collect::<Vec<_>>();
                let toggle_check=std::env::args().any(|a|a=="--interface-toggle-check");
                let path=self.o.home.join("verification").join(if toggle_check{if self.smoke_stage==1{"interface-pixel.png"}else{"interface-current.png"}}else{"connection-choice.png"});
                let saved=image::save_buffer(&path,&raw,image.size[0] as u32,image.size[1] as u32,image::ColorType::Rgba8).is_ok();
                self.diagnostic_evidence["screenshot_saved"]=serde_json::json!(saved);
                self.diagnostic_evidence["layout"]=serde_json::json!(self.layout_checks);
                self.diagnostic_evidence["passed"]=serde_json::json!(saved&&self.diagnostic_evidence["choice_before_model"]==true
                    &&self.diagnostic_evidence["runtime_directory_created"]==false&&self.diagnostic_evidence["backend_started"]==false
                    &&self.diagnostic_evidence["local_library_locked"]==false
                    &&self.layout_checks.values().all(|v|v["horizontal_overflow"]!=true));
                if toggle_check&&self.smoke_stage==1 {
                    self.diagnostic_evidence["pixel_layout"]=serde_json::json!(self.layout_checks);
                    self.diagnostic_evidence["pixel_layout_passed"]=self.diagnostic_evidence["passed"].clone();
                    self.gui.interface="cobalt-gelatin".into();self.gui.apply(ctx);self.gui_save_at=Some(Instant::now());self.flush_gui();self.smoke_stage=4;self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));
                }else if toggle_check {
                    self.diagnostic_evidence["interface_toggle_without_worker_restart"]=serde_json::json!(self.gui.interface=="cobalt-gelatin"&&self.thread.is_none());
                    let settings:serde_json::Value=read_json(&self.o.home.join("data/settings.json")).unwrap_or_default();
                    self.diagnostic_evidence["interface_saved"]=serde_json::json!(settings["gui"]["interface"]=="cobalt-gelatin");
                    self.diagnostic_evidence["passed"]=serde_json::json!(self.diagnostic_evidence["passed"]==true&&self.diagnostic_evidence["pixel_layout_passed"]==true&&self.diagnostic_evidence["interface_toggle_without_worker_restart"]==true&&self.diagnostic_evidence["interface_saved"]==true);
                    let _=save_json(&self.o.report,&self.diagnostic_evidence);self.smoke_stage=3;self.stop();
                }else if local_check {let options=self.o.clone();if let Err(error)=self.change_connection(options){self.error=Some(error);}self.smoke_stage=2;}
                else{let _=save_json(&self.o.report,&self.diagnostic_evidence);self.smoke_stage=3;self.stop();}
            }}
            if self.smoke_stage==2&&self.ready&&!self.busy {
                let settings:serde_json::Value=read_json(&self.o.home.join("data/settings.json")).unwrap_or_default();
                self.diagnostic_evidence["explicit_local_started"]=serde_json::json!(self.o.home.join("data/last-backend.json").exists());
                self.diagnostic_evidence["local_choice_saved"]=serde_json::json!(settings["library_mode"]=="local");
                self.diagnostic_evidence["passed"]=serde_json::json!(self.diagnostic_evidence["passed"]==true&&self.diagnostic_evidence["explicit_local_started"]==true&&settings["library_mode"]=="local");
                let _=save_json(&self.o.report,&self.diagnostic_evidence);self.smoke_stage=3;self.stop();
            }
            return;
        }
        if std::env::args().any(|a|a=="--remote-gui-check") {
            if self.error.is_some()||Instant::now()>self.smoke_deadline {
                let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":self.error,"stage":self.smoke_stage}));self.stop();return;
            }
            if self.smoke_stage==0&&self.ready&&!self.busy {self.q.text="a drawing of an animal".into();self.do_search();self.smoke_stage=1;}
            if self.smoke_stage==1&&!self.searching&&!self.hits.is_empty()&&!self.textures.is_empty(){
                let original=self.o.home.join("verification").join(self.hits[0].path.file_name().unwrap());
                if let Some(remote)=self.o.remote.as_ref(){if let Err(error)=remote.save_original(&self.hits[0].path,&original){self.error=Some(error);return;}}
                self.diagnostic_evidence["saved_original"]=serde_json::json!(original);
                self.smoke_stage=2;self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));}
            if self.screenshot_at.is_some_and(|t|Instant::now()>t){self.screenshot_at=None;ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));}
            for event in ctx.input(|i|i.events.clone()){if let egui::Event::Screenshot{image,..}=event {
                let raw=image.pixels.iter().flat_map(|p|p.to_array()).collect::<Vec<_>>();
                let path=self.o.home.join("verification").join(if self.smoke_stage==2{"remote-search.png"}else{"remote-connection-settings.png"});
                let saved=image::save_buffer(&path,&raw,image.size[0] as u32,image.size[1] as u32,image::ColorType::Rgba8).is_ok();
                if self.smoke_stage==2 {let original=self.diagnostic_evidence["saved_original"].clone();self.diagnostic_evidence=serde_json::json!({"passed":saved,"saved_original":original,"hits":self.hits,"roots":self.roots,"remote":self.remote_url,"previews":self.textures.len(),"local_model_started":false});
                    self.tab=2;self.smoke_stage=3;self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));}
                else{self.diagnostic_evidence["settings_screenshot_saved"]=serde_json::json!(saved);let _=save_json(&self.o.report,&self.diagnostic_evidence);self.smoke_stage=4;self.stop();}
            }}return;
        }
        if std::env::args().any(|s|s=="--pdf-pages-gui-check") {
            if let Err(error) = self.pdf_gui_check(ctx) {
                let _ = save_json(&self.o.report,&serde_json::json!({"passed":false,"error":error,"stage":self.smoke_stage}));
                self.stop();
            }
            return;
        }
        if std::env::args().any(|s|s=="--worker-failure-check") {
            self.worker_failure_check(ctx);
            return;
        }
        if std::env::args().any(|s| s == "--image-retry-check") {
            if let Err(error) = self.image_retry_check() {
                let _ = save_json(&self.o.report, &serde_json::json!({"error":error}));
                self.stop();
            }
            return;
        }
        if std::env::args().any(|s| s == "--feature-gui-check") {
            self.feature_gui_check(ctx);
            return;
        }
        if std::env::args().any(|s| s == "--interaction-smoke") {
            self.interaction_smoke(ctx);
            return;
        }
        if Instant::now() > self.smoke_deadline || self.error.is_some() {
            let _ = save_json(
                &self.o.report,
                &serde_json::json!({"error":self.error,"stage":self.smoke_stage,"status":self.status}),
            );
            self.stop();
            return;
        }
        if self.ready && !self.busy && !self.searching {
            match self.smoke_stage {
                0 => {
                    if report_check {
                        self.diagnostic_evidence["existing_index_report"] = serde_json::to_value(self.load_index_details()).unwrap_or_default();
                    }
                    self.smoke_stage = 1;
                    let p = self.assets.as_ref().unwrap().join("validation");
                    self.send(Command::Index(
                        vec![p],
                        ["image"].into_iter().map(String::from).collect(),
                    ));
                }
                1 => {
                    self.smoke_stage = 2;
                    self.q.image =
                        Some(self.assets.as_ref().unwrap().join("validation/b01-001.jpg"));
                    self.q.aspect = "style".into();
                    self.do_search();
                }
                2 => {
                    if report_check {
                        self.smoke_stage = 6;
                        self.toggle_index_details();
                        self.send(Command::CleanupSnapshots);
                        return;
                    }
                    if std::env::args().any(|a| a == "--exercise-gui-preferences") {
                        self.gui = GuiSettings {show_spicy:false,show_degenerate:false,show_chat_ad:true,ignore_useless_pages:true,
                            design_version:1,
                            crt: true,
                            gelatin_crt: false,
                            pixel_sidebar_crt: false,
                            scale: 1.25,
                            theme: "light".into(),
                            interface: "pixel".into(),
                            text_size: 16.,
                            compact: true,
                            card_width: 280.,
                            thumbnail_height: 180.,
                            results_per_page: 48,
                            show_scores: false,
                            show_names: true,
                            show_paths: true,
                        };
                        self.gui.apply(ctx);
                        self.gui_save_at = Some(Instant::now());
                        self.flush_gui();
                        // Exercise saving backend selection without losing GUI or unknown settings.
                        if let Err(e) = crate::preferences::merge(
                            &self.o.home.join("data/settings.json"),
                            "backend",
                            serde_json::json!("auto"),
                        ) {
                            self.error = Some(e);
                        }
                    }
                    self.smoke_stage = 3;
                    self.screenshot_at = Some(Instant::now() + Duration::from_secs(2));
                }
                6 if report_check => {
                    self.diagnostic_evidence["displayed_index_report"] = serde_json::to_value(&self.index_details).unwrap_or_default();
                    self.diagnostic_evidence["displayed_cleanup"] = serde_json::to_value(&self.last_cleanup).unwrap_or_default();
                    self.diagnostic_evidence["saved_cleanup"] = read_json(&self.o.data.join("last-cleanup.json")).unwrap_or_default();
                    self.smoke_stage = 4;
                    self.tab = 1;
                    self.screenshot_at = Some(Instant::now() + Duration::from_secs(1));
                }
                _ => {}
            }
        }
        if self.screenshot_at.is_some_and(|t| Instant::now() > t) {
            self.screenshot_at = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        for e in ctx.input(|i| i.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = e {
                let raw = image
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_array())
                    .collect::<Vec<_>>();
                let filename = match self.smoke_stage {
                    4 => "native-library.png",
                    5 => "native-settings.png",
                    _ => "native-ui.png",
                };
                let path = self.o.home.join("verification").join(filename);
                if let Some(p) = path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let saved = image::save_buffer(
                    &path,
                    &raw,
                    image.size[0] as u32,
                    image.size[1] as u32,
                    image::ColorType::Rgba8,
                )
                .map_err(err);
                let _ = save_json(
                    &self.o.report,
                    &serde_json::json!({"native_ui":saved,"screenshot":path,"backend":self.backend,"hits":self.hits,"browser_required":false,"library":self.roots,"gui":self.gui,"gui_loaded_on_start":self.loaded_gui,"gui_saved_matches":GuiSettings::load(&self.o.home.join("data/settings.json"))==self.gui,"settings_file":read_json::<serde_json::Value>(&self.o.home.join("data/settings.json")).ok(),"library_reports":self.diagnostic_evidence}),
                );
                match self.smoke_stage {
                    3 => {
                        self.smoke_stage = 4;
                        self.tab = 1;
                        self.screenshot_at = Some(Instant::now() + Duration::from_secs(1));
                    }
                    4 => {
                        self.smoke_stage = 5;
                        self.tab = 2;
                        self.screenshot_at = Some(Instant::now() + Duration::from_secs(1));
                    }
                    _ => self.stop(),
                }
            }
        }
    }
    fn pdf_gui_check(&mut self, ctx: &egui::Context) -> Res<()> {
        if self.closing.load(Ordering::Relaxed) { return Ok(()); }
        if Instant::now()>self.smoke_deadline { return Err("PDF GUI diagnostic timed out".into()); }
        if let Some(error) = &self.error { return Err(error.clone()); }
        if !self.ready || self.busy || self.searching { return Ok(()); }
        if self.smoke_stage>=8 {
            let preview=self.pdf_preview.as_mut().ok_or("Missing PDF navigation stress viewer")?;
            let key=(preview.path.clone(),Some(preview.page),true.into());
            if self.failed_pictures.contains(&key){return Err("PDF navigation stress page failed".into());}
            if let Some(texture)=self.textures.get(&key){
                if texture.size().into_iter().max().unwrap_or(0)>500{return Err("PDF viewer exceeds 500px".into());}
                let id=format!("{:?}",texture.id());let page=format!("texture_page_{}",preview.page);
                if self.diagnostic_evidence.get(&page).is_some_and(|old|old.as_str()!=Some(&id)){return Err("Visited PDF page was reuploaded during navigation".into());}
                self.diagnostic_evidence[page]=serde_json::json!(id);
                if self.smoke_stage==37 {
                    self.diagnostic_evidence["passed"]=serde_json::json!(true);
                    self.diagnostic_evidence["cached_page_transitions"]=serde_json::json!(30);
                    self.diagnostic_evidence["preview_max_side"]=serde_json::json!(500);
                    self.diagnostic_evidence["crt"]=serde_json::json!(self.gui.crt);
                    save_json(&self.o.report,&self.diagnostic_evidence)?;self.stop();
                }else{preview.page=preview.page%3+1;self.smoke_stage+=1;}
            }
            return Ok(());
        }
        match self.smoke_stage {
            0 => {
                let pdf = crate::diagnostics::pdf_fixture(&self.o.home,self.assets.as_ref().unwrap())?;
                self.diagnostic_evidence["pdf"] = serde_json::json!(pdf);
                self.smoke_stage=1;
                self.send(Command::Index(vec![pdf.parent().unwrap().into()],["document".into()].into_iter().collect()));
            }
            1 => {
                self.q.text="human hand wrist palm fingers".into();
                self.q.image=None; self.q.aspect="similarity".into();
                self.smoke_stage=2; self.do_search();
            }
            2 => {
                if self.hits.len()!=3 || self.hits.first().and_then(|h|h.pdf.as_ref()).map(|p|p.page)!=Some(1) {
                    return Err("PDF GUI did not show distinct matching page results".into());
                }
                if self.hits.iter().all(|h|self.textures.contains_key(&(h.path.clone(),h.pdf.as_ref().map(|p|p.page),false.into()))) {
                    self.smoke_stage=3; self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));
                }
            }
            4 | 6 => {
                let preview = self.pdf_preview.as_ref().ok_or("PDF preview unexpectedly closed")?;
                if self.textures.contains_key(&(preview.path.clone(),Some(preview.page),true.into())) {
                    self.smoke_stage+=1; self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));
                } else if self.failed_pictures.contains(&(preview.path.clone(),Some(preview.page),true.into())) {
                    return Err("PDF GUI page render failed".into());
                }
            }
            _ => {}
        }
        if self.screenshot_at.is_some_and(|t|Instant::now()>t) {
            self.screenshot_at=None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        for event in ctx.input(|i|i.events.clone()) {
            if let egui::Event::Screenshot {image,..}=event {
                let name=match self.smoke_stage {3=>"pdf-results.png",5=>"pdf-preview.png",_=>"pdf-preview-200-percent.png"};
                let path=self.o.home.join("verification").join(name);
                let raw=image.pixels.iter().flat_map(|p|p.to_array()).collect::<Vec<_>>();
                image::save_buffer(&path,&raw,image.size[0] as u32,image.size[1] as u32,image::ColorType::Rgba8).map_err(err)?;
                self.diagnostic_evidence[name]=serde_json::json!(path);
                match self.smoke_stage {
                    3 => { let hit=self.hits[0].clone(); self.open_pdf(&hit); self.smoke_stage=4; }
                    5 => {
                        self.gui.scale=2.; self.gui.text_size=22.; self.gui.apply(ctx);
                        if let Some(preview)=self.pdf_preview.as_mut() { preview.zoom=4.; }
                        self.diagnostic_key=Some(egui::Key::ArrowRight); self.smoke_stage=6;
                    }
                    7 => {
                        let preview=self.pdf_preview.as_ref().ok_or("Missing final PDF preview")?;
                        if preview.page!=2 { return Err("PDF viewer keyboard page navigation failed".into()); }
                        self.diagnostic_evidence["hits"]=serde_json::to_value(&self.hits).map_err(err)?;
                        self.diagnostic_evidence["page_navigation"]=serde_json::json!(preview.page);
                        self.diagnostic_evidence["scale"]=serde_json::json!(self.gui.scale);
                        self.diagnostic_evidence["text_size"]=serde_json::json!(self.gui.text_size);
                        self.diagnostic_evidence["pdf_zoom"]=serde_json::json!(preview.zoom);
                        self.smoke_stage=8;
                    }
                    _=>{}
                }
            }
        }
        Ok(())
    }
    fn feature_gui_check(&mut self, ctx: &egui::Context) {
        // Exercise a collection kept beside the application as well as the
        // normal external-collection setup. Never index Refseek's own data.
        let fixture_source = if std::env::args().any(|s| s == "--inside-app-source") {
            self.o.home.join("Pictures")
        } else {
            self.o.home.parent().unwrap().join(format!("{}-source",
                self.o.home.file_name().unwrap_or_default().to_string_lossy()))
        };
        let other_root = fixture_source.with_extension("other");
        let branch = fixture_source.join("skip");
        let nested_root = branch.join("keep");
        if self.error.is_some() || Instant::now() > self.smoke_deadline {
            let _ = save_json(&self.o.report,&serde_json::json!({"error":self.error,"stage":self.smoke_stage}));
            self.stop(); return;
        }
        if self.ready && !self.busy && !self.searching {
            match self.smoke_stage {
                0 => {
                    self.diagnostic_evidence["new_default_dimension"] = serde_json::json!(self.settings_dimension);
                    self.smoke_stage = 1; self.send(Command::Dimension(256));
                },
                1 => {
                    self.diagnostic_evidence["empty_library_dimension_change"] = serde_json::json!(self.settings_dimension == 256);
                    self.smoke_stage = 2; self.send(Command::Dimension(512));
                },
                2 => {
                    let root = fixture_source.clone();
                    let result = (|| -> Res<()> {
                        for (name, image) in [("one.jpg","b01-001.jpg"),("skip/two.jpg","b01-014.jpg"),
                            ("skip/keep/three.jpg","b01-021.jpg")] {
                            let path = root.join(name);
                            std::fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
                            std::fs::copy(self.assets.as_ref().unwrap().join("validation").join(image),path).map_err(err)?;
                        }
                        std::fs::create_dir_all(&other_root).map_err(err)?;
                        std::fs::copy(self.assets.as_ref().unwrap().join("validation/b01-001.jpg"), other_root.join("four.jpg")).map_err(err)?;
                        Ok(())
                    })();
                    if let Err(e) = result {self.error = Some(e); return;}
                    self.smoke_stage = 3;
                    self.send(Command::Index(vec![root, nested_root.clone(), other_root.clone()],["image".into()].into_iter().collect()));
                },
                3 => {
                    let root = fixture_source.clone();
                    self.scope = [key(&root),key(&root.join("skip/keep"))].into_iter().collect();
                    self.excluded_scope = [key(&root.join("skip"))].into_iter().collect();
                    self.q.text = "animal".into(); self.do_search(); self.smoke_stage = 4;
                },
                4 => {
                    if self.hits.len() != 2 || self.hits.iter().any(|h| h.path.ends_with("two.jpg")) {
                        self.error = Some("GUI subfolder query did not preserve the selected rules".into()); return;
                    }
                    let visible = |expanded: &HashSet<String>| self.folder_tree.visible_rows(expanded).into_iter()
                        .map(|(i, depth)| (self.folder_tree.keys[i].clone(), depth)).collect::<Vec<_>>();
                    let collapsed = visible(&self.expanded_folders);
                    let opened = visible(&[key(&fixture_source)].into_iter().collect());
                    let fully_opened = visible(&[key(&fixture_source), key(&branch)].into_iter().collect());
                    if collapsed.len() != 2 || !collapsed.contains(&(key(&fixture_source), 0)) || !collapsed.contains(&(key(&other_root), 0))
                        || opened.len() != 3 || !opened.contains(&(key(&branch), 1))
                        || fully_opened.len() != 4 || !fully_opened.contains(&(key(&nested_root), 2)) {
                        self.error = Some("Folder tree did not group the nested index beneath its parent".into()); return;
                    }
                    self.diagnostic_evidence["folder_tree"] = serde_json::json!({"collapsed":collapsed,"root_opened":opened,"branch_opened":fully_opened});
                    self.diagnostic_evidence["gui_scope_query"] = serde_json::json!({"included":self.q.roots,
                        "excluded":self.q.excluded_roots,"hits":self.hits,"folders":self.folder_tree.folders});
                    self.diagnostic_evidence["folder_storage"] = serde_json::json!(self.roots.iter()
                        .map(|r| serde_json::json!({"snapshot": r.snapshot, "index_bytes": r.index_bytes, "source_bytes": r.source_bytes}))
                        .collect::<Vec<_>>());
                    self.diagnostic_evidence["vector_storage_per_10000"] = serde_json::json!(INDEX_DIMENSIONS.map(|d| (d, vector_storage(10_000, d))));
                    self.smoke_stage = 5; self.tab = 0;
                    self.screenshot_at = Some(Instant::now()+Duration::from_secs(1));
                },
                7 => {
                    if !self.hits.is_empty() {self.error = Some("A missing selected subfolder broadened the GUI search".into());return;}
                    self.diagnostic_evidence["missing_subfolder_does_not_broaden"] = serde_json::json!(true);
                    self.search_picture_folder(branch.clone());
                    self.smoke_stage = 9;
                },
                9 => {
                    if self.hits.len() != 1 || !self.hits[0].path.ends_with("two.jpg")
                        || !self.has_folder_filters() || !self.scope.is_empty() || !self.excluded_scope.is_empty() {
                        self.error = Some("Folder-only search did not restrict results to the picture's immediate folder".into());return;
                    }
                    self.diagnostic_evidence["folder_only_hits"] = serde_json::json!(self.hits);
                    self.smoke_stage = 10;
                    self.screenshot_at = Some(Instant::now() + Duration::from_secs(1));
                },
                11 => {
                    // The second root contains a copy of one.jpg; search deduplicates by content.
                    if self.hits.len() != 3 || !self.hits.iter().any(|h| h.path.ends_with("three.jpg")) || self.has_folder_filters() {
                        self.error = Some("Search all folders did not restore the full library".into());return;
                    }
                    self.diagnostic_evidence["all_folders_hit_count"] = serde_json::json!(self.hits.len());
                    let _ = save_json(&self.o.report,&self.diagnostic_evidence);
                    self.stop(); return;
                },
                _ => {},
            }
        }
        if self.screenshot_at.is_some_and(|t| Instant::now()>t) {
            self.screenshot_at = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        for event in ctx.input(|i| i.events.clone()) {
            if let egui::Event::Screenshot {image,..} = event {
                let filename = match self.smoke_stage {
                    5 => "folder-scope-collapsed.png",
                    8 => "folder-scope.png",
                    10 => "folder-only-search.png",
                    _ => "index-settings.png",
                };
                let raw = image.pixels.iter().flat_map(|p|p.to_array()).collect::<Vec<_>>();
                if let Err(e) = image::save_buffer(self.o.home.join("verification").join(filename),&raw,
                    image.size[0] as u32,image.size[1] as u32,image::ColorType::Rgba8) {
                    self.error = Some(e.to_string()); return;
                }
                if self.smoke_stage == 5 {
                    self.expanded_folders = [key(&fixture_source), key(&branch)].into_iter().collect();
                    self.smoke_stage = 8;
                    self.screenshot_at = Some(Instant::now()+Duration::from_secs(1));
                } else if self.smoke_stage == 8 {
                    self.smoke_stage = 6; self.tab = 2;
                    self.screenshot_at = Some(Instant::now()+Duration::from_secs(1));
                } else if self.smoke_stage == 10 {
                    self.search_all_folders();
                    self.smoke_stage = 11;
                } else {
                    self.diagnostic_evidence["dimension"] = serde_json::json!(self.settings_dimension);
                    self.diagnostic_evidence["dimension_locked_after_indexing"] = serde_json::json!(self.dimension_locked);
                    self.diagnostic_evidence["layout"] = serde_json::json!(self.layout_checks);
                    self.diagnostic_evidence["backend"] = serde_json::json!(self.backend);
                    self.diagnostic_evidence["settings"] = read_json(&self.o.home.join("data/settings.json")).unwrap_or_default();
                    self.scope = [key(&fixture_source.join("not-indexed"))].into_iter().collect();
                    self.excluded_scope.clear();
                    self.tab = 0;
                    self.do_search(); self.smoke_stage = 7;
                }
            }
        }
    }
    fn image_preview_check(&mut self, ctx: &egui::Context) -> Res<()> {
        if self.smoke_stage == 8 { return Ok(()); }
        if let Some(error) = &self.error { return Err(error.clone()); }
        if Instant::now() > self.smoke_deadline { return Err("Image preview diagnostic timed out".into()); }
        let samples = self.o.home.join("verification/gif-samples");
        let still = samples.join("Preview still.png");
        let gif = samples.join("Preview animation.gif");
        match self.smoke_stage {
            0 if self.ready && !self.busy => {
                self.gui.interface = "cobalt-gelatin".into();
                self.gui.crt = false;
                self.gui.gelatin_crt = false;
                self.gui.apply(ctx);
                if !gif.is_file() || !still.is_file() { return Err("Missing isolated image preview fixtures".into()); }
                self.send(Command::Index(vec![samples], ["image".into()].into_iter().collect()));
                self.smoke_stage = 1;
            }
            1 if !self.busy => {
                self.q.text = "bright geometric shapes".into();
                self.q.kinds = ["still".into(), "gif".into()].into_iter().collect();
                self.do_search();
                self.smoke_stage = 2;
            }
            2 if !self.searching => {
                if self.hits.len() != 2 || !self.hits.iter().any(|hit| hit.path == gif)
                    || !self.hits.iter().any(|hit| hit.path == still) {
                    return Err("Search did not return both isolated preview fixtures".into());
                }
                self.preview = Some(still);
                self.screenshot_at = Some(Instant::now() + Duration::from_millis(250));
                self.smoke_stage = 3;
            }
            3 if self.diagnostic_evidence["image_stage"].is_object()
                && self.screenshot_at.is_some_and(|at| Instant::now() >= at) => {
                self.screenshot_at = None;
                self.diagnostic_evidence["still_stage"] = self.diagnostic_evidence["image_stage"].clone();
                self.diagnostic_evidence["still_pager_delta"] = self.diagnostic_evidence["image_pager_delta"].clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.smoke_stage = 4;
            }
            5 if self.gif_preview.displayed >= 1 => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.smoke_stage = 6;
            }
            _ => {}
        }
        let screenshot = ctx.input(|input| input.events.iter().find_map(|event| {
            if let egui::Event::Screenshot { image, .. } = event { Some(image.clone()) } else { None }
        }));
        if let Some(screenshot) = screenshot {
            let extension = match self.smoke_stage {
                4 => "still.png",
                6 => "gif-first.png",
                7 if self.gif_preview.displayed >= 2 => "gif-next.png",
                _ => return Ok(()),
            };
            let pixels = screenshot.pixels.iter().flat_map(|pixel| pixel.to_array()).collect::<Vec<_>>();
            image::save_buffer(self.o.report.with_extension(extension), &pixels, screenshot.size[0] as u32,
                screenshot.size[1] as u32, image::ColorType::Rgba8).map_err(err)?;
            match self.smoke_stage {
                4 => {
                    let key = if self.hits[0].path == gif { egui::Key::ArrowLeft } else { egui::Key::ArrowRight };
                    self.diagnostic_key = Some(key);
                    self.smoke_stage = 5;
                }
                6 => {
                    self.smoke_stage = 7;
                    self.screenshot_at = Some(Instant::now() + Duration::from_millis(100));
                }
                7 => {
                    self.diagnostic_evidence["gif_frames_displayed"] = self.gif_preview.displayed.into();
                    self.diagnostic_evidence["gif_pager_delta"] = self.diagnostic_evidence["image_pager_delta"].clone();
                    self.diagnostic_evidence["crt_off"] = (!self.gui.crt_enabled()).into();
                    self.diagnostic_evidence["version"] = env!("CARGO_PKG_VERSION").into();
                    self.diagnostic_evidence["passed"] = true.into();
                    self.preview = None;
                    self.gif_preview.clear();
                    save_json(&self.o.report, &self.diagnostic_evidence)?;
                    self.smoke_stage = 8;
                    if !std::env::args().any(|a| a == "--keep-image-preview-open") { self.stop(); }
                }
                _ => {}
            }
        }
        if self.smoke_stage == 7 && self.gif_preview.displayed >= 2 && self.screenshot_at.is_some() {
            self.screenshot_at = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        Ok(())
    }

    fn interaction_smoke(&mut self, ctx: &egui::Context) {
        let expected_save_error = matches!(self.smoke_stage, 17 | 18)
            && std::env::args().any(|a|a=="--index-error-check");
        if (self.error.is_some() && !expected_save_error) || Instant::now() > self.smoke_deadline {
            let _ = save_json(
                &self.o.report,
                &serde_json::json!({"error":self.error,"stage":self.smoke_stage,"evidence":self.diagnostic_evidence}),
            );
            self.stop();
            return;
        }
        match self.smoke_stage {
            0 if self.ready && !self.busy => {
                self.diagnostic_evidence["index_kinds_on_start"]=serde_json::json!(crate::preferences::INDEX_KINDS.into_iter().filter(|k|self.kinds.contains(*k)).collect::<Vec<_>>());
                self.diagnostic_evidence["preparation_workers_on_start"]=serde_json::json!(self.prepare_workers);
                self.smoke_stage = 1;
                self.send(Command::Index(
                    vec![self.assets.as_ref().unwrap().join("validation")],
                    ["image"].into_iter().map(String::from).collect(),
                ));
            }
            1 if !self.busy => {
                let dir = self.o.home.join("verification/concurrent-source");
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    self.error = Some(e.to_string());
                    return;
                }
                for n in 0..40u32 {
                    let image =
                        image::RgbImage::from_fn(64 + n % 3 * 24, 96 - n % 3 * 16, |x, y| {
                            image::Rgb([
                                ((x * 3 + n * 13) % 256) as u8,
                                ((y * 5 + n * 7) % 256) as u8,
                                ((x + y + n * 31) % 256) as u8,
                            ])
                        });
                    if let Err(e) = image.save(dir.join(format!("generated-{n:02}.png"))) {
                        self.error = Some(e.to_string());
                        return;
                    }
                }
                self.send(Command::Index(
                    vec![dir],
                    ["image"].into_iter().map(String::from).collect(),
                ));
                self.q.image = Some(self.assets.as_ref().unwrap().join("validation/b01-001.jpg"));
                self.q.ignore_image =
                    Some(self.assets.as_ref().unwrap().join("validation/b01-014.jpg"));
                if std::env::args().any(|s| s == "--image-input-check") {
                    match crate::diagnostics::image_inputs(&self.o.home, self.assets.as_ref().unwrap()) {
                        Ok(files) => {
                            self.q.image = Some(files[0].clone());
                            self.q.ignore_image = Some(files[1].clone());
                            self.diagnostic_drop = Some(files[0].clone());
                        }
                        Err(e) => { self.error = Some(e); return; }
                    }
                }
                self.q.aspect = "style".into();
                // Force a fresh text inference request alongside the indexer's
                // image requests, rather than only exercising cached scoring.
                self.q.text = "a painted scene".into();
                self.wants = vec!["an animal outdoors".into(), "natural colors".into()];
                self.smoke_stage = 2;
            }
            2 if self.busy
                && self
                    .index_progress
                    .as_ref()
                    .is_some_and(|p| p.processed > 0) =>
            {
                self.do_search();
                self.smoke_stage = 3;
            }
            3 if !self.searching => {
                self.diagnostic_evidence["search_completed_while_indexing"] =
                    serde_json::json!(self.busy && !self.hits.is_empty());
                self.diagnostic_evidence["hits_during_indexing"] =
                    serde_json::json!(self.hits.len());
                self.diagnostic_evidence["live_speed"] =
                    serde_json::to_value(&self.index_progress).unwrap_or_default();
                self.cancel.store(true, Ordering::Relaxed);
                self.smoke_stage = 4;
            }
            4 if !self.busy => {
                self.gui.text_size = 22.;
                self.gui.apply(ctx);
                self.preview = self
                    .hits
                    .iter()
                    .find(|h| h.kind == "image")
                    .map(|h| h.path.clone());
                self.smoke_stage = 10;
                self.screenshot_at = Some(Instant::now() + Duration::from_secs(2));
            }
            17 if !self.busy && self.error.is_some() => {
                self.diagnostic_evidence["save_error_progress"] = serde_json::to_value(&self.index_progress).unwrap_or_default();
                let details = self.load_index_details();
                self.diagnostic_evidence["save_error_details"] = serde_json::to_value(&details).unwrap_or_default();
                self.diagnostic_evidence["save_error_terminal"] = serde_json::json!(
                    self.index_progress.as_ref().is_some_and(|p|p.phase=="Failed")
                    && details.as_ref().is_ok_and(|s|s.error.is_some() && s.processed>0));
                self.index_details = Some(details);
                self.diagnostic_catalog_lock = None;
                self.tab = 1;
                self.smoke_stage = 18;
                self.screenshot_at = Some(Instant::now() + Duration::from_secs(1));
            }
            _ => {}
        }
        if self.screenshot_at.is_some_and(|at| Instant::now() > at) && !self.searching {
            self.screenshot_at = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        for event in ctx.input(|i| i.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = event {
                let name = format!("interaction-{}.png", self.smoke_stage);
                let path = self.o.home.join("verification").join(name);
                let rgba = image
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_array())
                    .collect::<Vec<_>>();
                let _ = image::save_buffer(
                    path,
                    &rgba,
                    image.size[0] as u32,
                    image.size[1] as u32,
                    image::ColorType::Rgba8,
                );
                let rect =
                    |r: Option<egui::Rect>| r.map(|r| [r.min.x, r.min.y, r.width(), r.height()]);
                if self.smoke_stage == 18 {
                    let _ = save_json(&self.o.report, &self.diagnostic_evidence);
                    self.stop();
                    return;
                } else if self.smoke_stage == 10 {
                    self.diagnostic_evidence["viewer_before"] =
                        serde_json::json!(rect(self.last_preview_rect));
                    self.diagnostic_evidence["host_before"] =
                        serde_json::json!(rect(ctx.input(|i| i.viewport().outer_rect)));
                    self.diagnostic_evidence["image_before"] = serde_json::json!(self.preview);
                    self.diagnostic_key = Some(egui::Key::ArrowRight);
                    self.smoke_stage = 11;
                } else if self.smoke_stage == 11 {
                    self.diagnostic_evidence["viewer_after"] =
                        serde_json::json!(rect(self.last_preview_rect));
                    self.diagnostic_evidence["host_after"] =
                        serde_json::json!(rect(ctx.input(|i| i.viewport().outer_rect)));
                    self.diagnostic_evidence["image_after"] = serde_json::json!(self.preview);
                    self.diagnostic_evidence["viewer_stable"] = serde_json::json!(
                        self.diagnostic_evidence["viewer_before"]
                            == self.diagnostic_evidence["viewer_after"]
                    );
                    self.diagnostic_evidence["host_stable"] = serde_json::json!(
                        self.diagnostic_evidence["host_before"]
                            == self.diagnostic_evidence["host_after"]
                    );
                    self.diagnostic_evidence["arrow_changed_image"] = serde_json::json!(
                        self.diagnostic_evidence["image_before"]
                            != self.diagnostic_evidence["image_after"]
                    );
                    self.preview = None;
                    self.tab = 0;
                    self.smoke_stage = 12;
                } else if self.smoke_stage == 12 {
                    self.tab = 1;
                    self.smoke_stage = 13;
                } else if self.smoke_stage == 13 {
                    self.tab = 2;
                    self.smoke_stage = 14;
                } else if self.smoke_stage == 14 {
                    self.tab = 0;
                    self.q.image = None;
                    self.q.combine_max = false;
                    self.do_search();
                    self.smoke_stage = 15;
                } else if self.smoke_stage == 15 {
                    self.diagnostic_evidence["match_all"] = serde_json::json!(self.hits);
                    self.q.combine_max = true;
                    self.do_search();
                    self.smoke_stage = 16;
                } else {
                    self.diagnostic_evidence["match_any"] = serde_json::json!(self.hits);
                    self.diagnostic_evidence["layout"] =
                        serde_json::to_value(&self.layout_checks).unwrap_or_default();
                    self.diagnostic_evidence["negative_image_set"] =
                        serde_json::json!(self.q.ignore_image.is_some());
                    self.diagnostic_evidence["final_index_progress"] =
                        serde_json::to_value(&self.index_progress).unwrap_or_default();
                    if std::env::args().any(|a|a=="--index-error-check") {
                        let setup = (|| -> Res<PathBuf> {
                            use std::os::windows::fs::OpenOptionsExt;
                            self.diagnostic_catalog_lock = Some(std::fs::OpenOptions::new().read(true).share_mode(3)
                                .open(self.o.data.join("catalog.json")).map_err(err)?);
                            let source = self.o.home.join("verification/concurrent-source");
                            std::fs::copy(source.join("generated-00.png"), source.join("000-save-failure.png")).map_err(err)?;
                            Ok(source)
                        })();
                        match setup {
                            Ok(source) => {
                                self.tab = 1;
                                self.index_details = Some(self.load_index_details());
                                self.send(Command::Index(vec![source], ["image".into()].into_iter().collect()));
                                self.smoke_stage = 17;
                            },
                            Err(e) => {self.diagnostic_evidence["save_error_setup_error"]=serde_json::json!(e);
                                let _=save_json(&self.o.report,&self.diagnostic_evidence); self.stop();},
                        }
                        return;
                    }
                    let _ = save_json(&self.o.report, &self.diagnostic_evidence);
                    self.stop();
                    return;
                }
                self.screenshot_at = Some(Instant::now() + Duration::from_secs(1));
            }
        }
    }
}
impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if let Some(path) = self.diagnostic_drop.take() {
            input.dropped_files.push(egui::DroppedFile { path: Some(path), ..Default::default() });
        }
        // Diagnostic uses the same egui keyboard path as real input, without OS automation.
        if let Some(key) = self.diagnostic_key.take() {
            for pressed in [true, false] {
                input.events.push(egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        use raw_window_handle::HasWindowHandle as _;
        if let Ok(handle)=_frame.window_handle(){if let raw_window_handle::RawWindowHandle::Win32(handle)=handle.as_raw(){self.media.hwnd=handle.hwnd.get() as usize;}}
        self.media.visible=false;self.media_poll();
        let ctx = ui.ctx().clone();
        self.server.poll(&ctx);
        crate::pixel_ui::begin_frame(&ctx);
        if let Some(opening) = self.opening.take() {
            if self.o.gui_smoke {
                let evidence = serde_json::json!({"native_indicator_shown":opening.shown,"indicator_error":opening.error,"first_frame_seconds":opening.since.elapsed().as_secs_f64()});
                self.diagnostic_evidence["opening"] = evidence.clone();
                let _ = save_json(&self.o.home.join("verification/opening.json"), &evidence);
            }
            drop(opening);
        }
        if self.preview.is_some() {
            let step = if self.useless_report.confirming() { 0 } else { ctx.input_mut(|i| {
                let next = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
                    | i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                let prev = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                    | i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                    self.preview = None;
                }
                if next {
                    1
                } else if prev {
                    -1
                } else {
                    0
                }
            }) };
            if step != 0 {
                if self.names.active && self.tab == 3 {
                    self.with_name_results(|app| app.move_preview(step));
                } else {
                    self.move_preview(step);
                }
            }
            if self.preview.is_some() {
                ui.disable();
            }
        }
        if let Some(preview) = self.pdf_preview.as_mut() {
            let mut close = false;
            if !self.useless_report.confirming() {
                ctx.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE,egui::Key::ArrowRight) { preview.page = (preview.page+1).min(preview.pages); }
                    if i.consume_key(egui::Modifiers::NONE,egui::Key::ArrowLeft) { preview.page = preview.page.saturating_sub(1).max(1); }
                    close = i.consume_key(egui::Modifiers::NONE,egui::Key::Escape);
                });
            }
            if close { self.pdf_preview = None; } else { ui.disable(); }
        }
        let before_gui = self.gui.clone();
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::CTRL, egui::Key::Plus)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::Equals)
            {
                self.gui.scale += 0.05;
            }
            if i.consume_key(egui::Modifiers::CTRL, egui::Key::Minus) {
                self.gui.scale -= 0.05;
            }
            if i.consume_key(egui::Modifiers::CTRL, egui::Key::Num0) {
                self.gui.scale = 1.;
            }
        });
        self.poll(&ctx);
        if self.media.fullscreen{self.media_fullscreen_ui(ui);self.media_end_frame(&ctx);return;}
        if ctx.input(|i| i.viewport().close_requested()) {
            crate::debug_event!("window_close_requested", serde_json::json!({"busy":self.busy,"worker_stopped":self.stopped}));
            self.stop();
            if !self.stopped {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        if self.stopped && self.closing.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for d in dropped {
            if let Some(p) = d.path {
                if p.is_dir() {
                    if self.o.remote.is_some(){self.error=Some("This is a folder on this PC. Enter a path from the connected host in Library instead.".into());}
                    else{self.index_path = display_path(&p);self.tab = 1;}
                } else if crate::extract::kind(&p) == Some("image") {
                    if self.o.gui_smoke {
                        self.diagnostic_evidence["dropped_image"] = serde_json::json!(display_path(&p));
                    }
                    self.q.image = Some(p);
                    self.tab = 0;
                }
            }
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
            && self.ready
            && !self.searching
            && self.preview.is_none()
            && self.pdf_preview.is_none()
        {
            self.do_search();
        }
        let compact_header = crate::approved_ui::compact_window(&ctx);
        egui::Panel::bottom("status").frame(egui::Frame::new().fill(crate::approved_ui::soft(ui)).stroke(egui::Stroke::new(1.,crate::approved_ui::EDGE)).inner_margin(egui::Margin::symmetric(5,3))).show_inside(ui, |ui| {
            let text_size = self.gui.text_size * if compact_header { 0.43 } else { 0.75 };
            let height = text_size * 1.45;
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(text_size));
            if compact_header {
                ui.spacing_mut().interact_size.y = height;
            }
            ui.horizontal(|ui| {
                if self.busy {
                    ui.add(egui::Spinner::new().size(height));
                } else {
                    let color = if self.ready { Color32::from_rgb(110, 205, 166) }
                        else { Color32::from_rgb(232, 165, 109) };
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(height), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.5, color);
                }
                let wide=ui.available_width()>600.;let width=(ui.available_width()-if wide{150.}else{0.}).max(20.);
                ui.add_sized([width,height],egui::Label::new(&self.status).truncate())
                    .on_hover_text(&self.status);
                if wide{ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.label(if self.o.remote.is_some(){"Connected Desktop"}else{"Local Desktop"});});}
            });
            if self.busy && self.ready {
                if let Some(p) = &self.index_progress {
                    ui.add(
                        egui::Label::new(format!(
                            "Index: {} · {}/{} · {:.2} files/s · {:.2} new files/s",
                            p.phase,
                            p.processed,
                            p.total,
                            p.files_per_second,
                            p.new_files_per_second
                        ))
                        .truncate(),
                    );
                }
            }
        });
        let header_margin = if compact_header { 3. } else { 5. };
        egui::Panel::top("approved-window-chrome").frame(egui::Frame::new().fill(crate::approved_ui::paper(ui)).inner_margin(header_margin)).show_inside(ui,|ui|{
            ui.spacing_mut().item_spacing=egui::vec2(8.,0.);
            if !compact_header {
                crate::approved_ui::header(ui,&format!("Desktop {} · {}",env!("CARGO_PKG_VERSION"),if self.o.remote.is_some(){"Connected library"}else{"Local library"}));
            }
            let nav_margin = if compact_header { 4 } else { 8 };
            egui::Frame::new().fill(crate::approved_ui::paper(ui)).inner_margin(egui::Margin::symmetric(4,nav_margin)).show(ui,|ui|{
                ui.set_min_width((ui.available_width()-2.).max(20.));
                ui.horizontal_wrapped(|ui|{
                    ui.spacing_mut().item_spacing=egui::vec2(8.,6.);
                    if compact_header {
                        let style = ui.style_mut();
                        style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(self.gui.text_size * 0.61));
                        style.spacing.interact_size.y = self.gui.text_size;
                    }
                    for (index,label) in [(0,"Search"),(3,"Map"),(1,"Library"),(2,"Settings"),(4,"Server")] {
                        if index==4 && (!self.o.server || self.o.remote.is_some()) {continue;}
                        if crate::approved_ui::button(ui,label,self.tab==index&&(!self.chat.open||self.chat.popped),true,false).clicked(){
                            self.tab=index;if !self.chat.popped {self.chat.open=false;}
                        }
                    }
                    if crate::approved_ui::button(ui,"Photo chat",self.chat.open,true,false).clicked(){self.chat.open=true;self.chat.popped=false;}
                    crate::approved_ui::crt_switch(ui,self.gui.crt_setting());
                });

            });
            let r=ui.min_rect();ui.painter().hline(r.x_range(),r.bottom(),egui::Stroke::new(1.,crate::approved_ui::EDGE));
        });
        self.chat.connection=self.o.remote.clone();
        self.chat.poll();
        if self.chat.open && self.chat.popped {
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("photo-chat-window"),egui::ViewportBuilder::default().with_title("Refseek · Photo chat").with_inner_size([1100.,880.]).with_min_inner_size([720.,600.]),|ctx,_|{
                crate::pixel_ui::begin_frame(ctx);
                if ctx.input(|i|i.viewport().close_requested()){self.chat.popped=false;self.chat.open=false;return;}
                egui::CentralPanel::default().show(ctx,|ui|{egui::ScrollArea::vertical().show(ui,|ui|{
                    if let Some(text)=self.chat.ui(ui,self.paste_cache.as_deref()){self.wants.push(text);self.tab=0;}
                });});
                crate::pixel_ui::crt(ctx,self.gui.crt_enabled());
            });
        }
        self.chat_attachments();
        if !ctx.egui_wants_keyboard_input() && ctx.input(|i|i.modifiers.ctrl&&i.key_pressed(egui::Key::V)){self.paste_reference();}
        egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::approved_ui::paper(ui))).show_inside(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(21,16)).show(ui, |ui| {

                if self.closing.load(Ordering::Relaxed) {
                    ui.heading("Closing safely…");
                    ui.label(&self.status);
                    ui.spinner();
                    return;
                }
                if self.chat.open&&!self.chat.popped{
                    egui::ScrollArea::vertical().id_salt("chat-full-page").show(ui,|ui|{
                        let max=ui.max_rect().max.x;
                        if let Some(text)=self.chat.ui(ui,self.paste_cache.as_deref()){self.wants.push(text);self.tab=0;self.chat.open=false;}
                        self.layout_checks.insert("chat".into(),serde_json::json!({"allowed_right":max,"content_right":ui.min_rect().max.x,"horizontal_overflow":ui.min_rect().max.x>max+1.}));
                    });return;
                }
                if let Some(e) = self.error.clone() {
                    egui::Frame::group(ui.style())
                        .fill(if ui.visuals().dark_mode {
                            Color32::from_rgb(69, 35, 38)
                        } else {
                            Color32::from_rgb(255, 230, 230)
                        })
                        .show(ui, |ui| {
                            ui.label(&e);
                            if ui.small_button("Dismiss").clicked() {
                                self.error = None;
                            }
                        });
                }
                if !self.ready && !self.stopped && !self.closing.load(Ordering::Relaxed) && !(self.o.server&&self.tab==4) {
                    egui::ScrollArea::vertical().id_salt("opening-page").show(ui, |ui| {
                        ui.add_space(20.);
                        ui.heading("Opening Refseek…");
                        ui.add_space(12.);
                        ui.spinner();
                        ui.label(&self.status);
                        ui.small(format!("Elapsed {:.0}s", self.opened_at.elapsed().as_secs_f64()));
                        ui.label(if self.o.remote.is_some(){"Connecting to the Browser host. Local models are not loaded."}else{"The window is open. Your library and local model are being prepared."});
                    });
                    return;
                }
                if self.tab != 1 && self.index_schedule_ui.is_open() {
                    self.index_schedule_ui.dismiss(ui.ctx());
                }
                match self.tab {
                    0 => {
                        let page = if self.media.active && self.media.course.is_none() {
                            if self.media.player_open() { "video-player-page" } else { "media-page" }
                        } else { "search-page" };
                        let mut search_area = egui::ScrollArea::vertical().id_salt(page)
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
                        if self.o.gui_smoke && std::env::args().any(|arg| arg == "--cobalt-short-ui-check") {
                            search_area = search_area.vertical_scroll_offset(0.);
                        }
                        let scroll=search_area.show(ui, |ui| {let max=ui.max_rect().max.x;self.search_ui(ui);self.layout_checks.insert("search".into(),serde_json::json!({"allowed_right":max,"content_right":ui.min_rect().max.x,"horizontal_overflow":ui.min_rect().max.x>max+1.}));});crate::approved_ui::scroll_chrome(ui,&scroll);
                    }
                    1 => {
                        let scroll=egui::ScrollArea::vertical()
                            .id_salt("library-page").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .show(ui, |ui| {let max=ui.max_rect().max.x;self.library_ui(ui);self.layout_checks.insert("library".into(),serde_json::json!({"allowed_right":max,"content_right":ui.min_rect().max.x,"horizontal_overflow":ui.min_rect().max.x>max+1.}));});crate::approved_ui::scroll_chrome(ui,&scroll);
                    }
                    4 if self.o.server => {egui::ScrollArea::vertical().id_salt("server-tab").show(ui,|ui|{let max=ui.max_rect().max.x;self.server_ui(ui);self.layout_checks.insert("server".into(),serde_json::json!({"allowed_right":max,"content_right":ui.min_rect().max.x,"horizontal_overflow":ui.min_rect().max.x>max+1.}));});}
                    3 => {let max=ui.max_rect().max.x;self.location_map_ui(ui);self.layout_checks.insert("map".into(),serde_json::json!({"horizontal_overflow":ui.min_rect().max.x>max+1.,"content_right":ui.min_rect().max.x,"allowed_right":max}));}
                    _ => {
                        let scroll=egui::ScrollArea::vertical()
                            .id_salt("settings-scroll").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .show(ui, |ui| {let max=ui.max_rect().max.x;self.settings_ui(ui);self.layout_checks.insert("settings".into(),serde_json::json!({"allowed_right":max,"content_right":ui.min_rect().max.x,"horizontal_overflow":ui.min_rect().max.x>max+1.}));});crate::approved_ui::scroll_chrome(ui,&scroll);
                    }
                }
            });
        });
        self.media_end_frame(&ctx);
        self.accounts_window(&ctx);
        self.spicy_warning_window(&ctx);
        if self.names.active&&self.tab==3{self.with_name_results(|app|{app.preview_ui(&ctx);app.pdf_preview_ui(&ctx);});}else{self.preview_ui(&ctx);self.pdf_preview_ui(&ctx);}
        self.useless_report_window(&ctx);
        crate::pixel_ui::crt(&ctx,self.gui.crt_enabled());
        if self.gui != before_gui || (self.appearance_drag&&!ctx.input(|i|i.pointer.any_down())) {
            self.gui.sanitize();
            if self.gui.results_per_page != before_gui.results_per_page {
                self.page = 0;
            }
            if (self.gui.scale!=before_gui.scale||self.gui.text_size!=before_gui.text_size)&&ctx.input(|i|i.pointer.any_down()){self.appearance_drag=true;}
            if !self.appearance_drag||!ctx.input(|i|i.pointer.any_down()){self.gui.apply(&ctx);self.appearance_drag=false;}
            self.gui_save_at = Some(Instant::now() + Duration::from_millis(400));
        }
        if !self.appearance_drag&&self.gui_save_at.is_some_and(|at| Instant::now() >= at) {
            self.flush_gui();
        }
        self.smoke(&ctx);
        ctx.request_repaint_after(Duration::from_millis(
            if self.busy || self.searching || self.chat.busy || self.o.gui_smoke {
                100
            } else {
                300
            },
        ));
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        crate::debug_event!("gui_on_exit", serde_json::json!({"busy":self.busy,"worker_stopped":self.stopped,
            "closing":self.closing.load(Ordering::Relaxed)}));
        self.flush_gui();
        self.chat.stop();self.chat.save();
        self.stop();
        if let Some(t) = self.thread.take() {
            let result = t.join();
            crate::debug_event!("gui_worker_joined", serde_json::json!({"panicked":result.is_err()}));
        }
    }
}
pub fn serve(o:Options)->Res<()> {
    let (commands,rx)=mpsc::channel();let (events,ev)=mpsc::channel();let (_search,searches)=mpsc::channel();
    let cancel=Arc::new(AtomicBool::new(false));let closing=Arc::new(AtomicBool::new(false));let search_cancel=Arc::new(AtomicBool::new(false));
    let stop=closing.clone();let stop_cancel=cancel.clone();let stop_commands=commands.clone();
    thread::spawn(move||{let mut line=String::new();while std::io::stdin().read_line(&mut line).is_ok_and(|n|n>0){if line.trim()=="stop"{stop.store(true,Ordering::Relaxed);stop_cancel.store(true,Ordering::Relaxed);let _=stop_commands.send(Command::Shutdown);break;}line.clear();}});
    worker(o,rx,events,cancel,closing,searches,search_cancel,commands);
    let mut error=None;for event in ev.try_iter(){if let Event::Error(e)=event{error=Some(e);}}
    error.map_or(Ok(()),Err)
}
pub fn run(o: Options, opening: Option<crate::opening::Opening>) -> Res<()> {
    let _gui_stage = crate::debug_log::stage("gui_run", ||serde_json::json!({"gui_smoke":o.gui_smoke}));
    // Direct3D's software adapter keeps the window usable without a physical GPU.
    // This is separate from the inference backend selected in Settings.
    let software = std::env::args().any(|s| s == "--software-ui");
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
    setup
        .instance_descriptor
        .backend_options
        .dx12
        .shader_compiler = eframe::wgpu::Dx12Compiler::Fxc;
    if software {
        setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
            adapters
                .iter()
                .find(|a| {
                    a.get_info().device_type == eframe::wgpu::DeviceType::Cpu
                        && surface.is_none_or(|s| a.is_surface_supported(s))
                })
                .cloned()
                .ok_or("No Direct3D software adapter is available".into())
        }));
    }
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280., 900.])
        .with_min_inner_size([900., 650.]);
    #[cfg(feature = "desktop-debug")]
    let viewport = {
        let icon = image::load_from_memory_with_format(
            include_bytes!("../resources/RefseekDebug.ico"),
            image::ImageFormat::Ico,
        )
        .map_err(err)?
        .into_rgba8();
        let (width, height) = icon.dimensions();
        viewport.with_icon(egui::IconData {
            rgba: icon.into_raw(),
            width,
            height,
        })
    };
    let opts = eframe::NativeOptions {
        renderer: if std::env::args().any(|s| s == "--ui-gl") {
            eframe::Renderer::Glow
        } else {
            eframe::Renderer::Wgpu
        },
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        viewport,
        ..Default::default()
    };
    let development = std::env::current_exe().ok().and_then(|p| p.file_name().map(|s| s.to_string_lossy().starts_with("Refseek-Dev-"))).unwrap_or(false);
    let title = if development {concat!("Refseek Dev ",env!("CARGO_PKG_VERSION"))}
        else if cfg!(feature="desktop-debug") {concat!("Refseek Desktop ",env!("CARGO_PKG_VERSION")," Debug")} else {"Refseek Desktop"};
    eframe::run_native(
        title,
        opts,
        Box::new(move |cc| Ok(Box::new(App::new(cc, o, opening)))),
    )
    .map_err(err)
}
