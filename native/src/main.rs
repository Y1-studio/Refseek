#![cfg_attr(all(not(debug_assertions), not(feature = "desktop-debug")), windows_subsystem = "windows")]
mod dev_browser;
mod tutorials;
mod dev_index;
mod app;
mod public_upload;
mod server_accounts;
mod folder_labels;
mod useless_pages;
mod spicy_warning;
mod media;
mod native_media;
mod media_checks;
mod video_index;
mod server_config;
mod server_tls;
mod search_pages;
mod server_web;
mod server_checks;
mod server_paths;
mod server_requests;
mod debug_log;
mod diagnostics;
mod dimension_checks;
mod extract;
mod pdf;
mod pdf_text;
mod opening;
mod platform;
mod preferences;
mod rpc;
mod runtime;
mod search;
mod store;
mod style;
mod util;
mod sha256;
mod update_checks;
mod indexing_checks;
mod index_schedule;
mod index_schedule_clock;
mod image_pipeline;
mod fast_resize;
mod preparation_checks;
mod network;
mod library_api;
mod chat;
mod chat_format;
mod chat_config;
mod server_chat;
mod paste;
mod previews;
mod gif_preview;
mod preview_queue;
mod preview_checks;
mod pixel_ui;
mod crt;
mod approved_ui;
mod folder_map;
mod folder_map_checks;
mod recovery_checks;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use util::*;
#[derive(Clone)]
pub struct Options {
    pub home: PathBuf,
    pub assets: Option<PathBuf>,
    pub data: PathBuf,
    pub readonly_source: Option<PathBuf>,
    pub private_data: PathBuf,
    pub backend: String,
    pub device: Option<String>,
    pub dimension: usize,
    pub gui_smoke: bool,
    pub smoke: bool,
    pub math: bool,
    pub report: PathBuf,
    pub dimension_check: bool,
    pub dimension_benchmark: bool,
    pub library_check: bool,
    pub prepare_workers: usize,
    pub server: bool,
    pub shared_api: bool,
    pub remote: Option<network::Remote>,
    pub remote_credentials: Option<(String,String)>,
    pub choose_connection: bool,
}
impl Options {
    fn parse(reader: Option<dev_index::Reader>) -> Res<Self> {
        let args = std::env::args().collect::<Vec<_>>();
        let value = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let readonly_source = reader.as_ref().map(|r| r.source.clone());
        let home = reader.map(|r| r.home).or_else(|| value("--home").map(PathBuf::from)).unwrap_or(
            std::env::current_exe()
                .map_err(err)?
                .parent()
                .unwrap()
                .to_owned(),
        );
        std::fs::create_dir_all(home.join("data")).map_err(err)?;
        let home = canonical(&home)?;
        let private_data = canonical(&home.join("data"))?;
        let settings: serde_json::Value =
            read_json(&home.join("data/settings.json")).unwrap_or_default();
        let remote_url=if readonly_source.is_some() || args.iter().any(|a|a=="--serve-api"){String::new()}
            else{value("--connect").or_else(||settings["remote_url"].as_str().map(str::to_string)).unwrap_or_default()};
        let remote=if remote_url.trim().is_empty(){None}else{Some(network::Remote::new(&remote_url)?)};
        let backend = value("--backend")
            .or_else(|| settings["backend"].as_str().map(str::to_string))
            .unwrap_or("auto".into());
        if !["auto", "cuda", "vulkan", "cpu"].contains(&backend.as_str()) {
            return Err("--backend must be auto, cuda, vulkan or cpu".into());
        }
        let isolated_diagnostic=args.iter().any(|a|["--smoke","--gui-smoke","--diagnose","--dimension-check","--benchmark-dimensions","--search-audit-check","--folder-map-check","--chat-check","--ai-config-check", "--chat-format-check"].contains(&a.as_str()));
        let data = value("--data-dir").or_else(||if isolated_diagnostic || readonly_source.is_some(){None}else{settings["library_path"].as_str().filter(|p|!p.is_empty()).map(str::to_string)}).map(PathBuf::from).unwrap_or_else(|| {
            if args
                .iter()
                .any(|s| ["--smoke", "--gui-smoke", "--diagnose"].contains(&s.as_str()))
            {
                home.join("verification/native-library")
            } else {
                home.join("data/library")
            }
        });
        std::fs::create_dir_all(&data).map_err(err)?;
        let data = canonical(&data)?;
        let requested = value("--dimension").map(|s| s.parse::<usize>().map_err(err)).transpose()?
            .or_else(|| settings["index_dimension"].as_u64().map(|n| n as usize)).unwrap_or(DEFAULT_INDEX_DIMENSION);
        if !INDEX_DIMENSIONS.contains(&requested) { return Err("--dimension must be 128, 256, 512 or 768".into()); }
        let library_check = args.contains(&"--check-library".into());
        let prepare_workers=value("--prepare-workers").map(|s|s.parse::<usize>().map_err(err)).transpose()?
            .unwrap_or_else(||preferences::preparation_workers(&settings));
        if prepare_workers>image_pipeline::maximum_workers() {return Err(format!("--prepare-workers must be 0 (automatic) through {} (available CPU threads)",image_pipeline::maximum_workers()));}
        let dimension = if library_check || remote.is_some() { requested }
            else { store::Library::dimension_on_disk(readonly_source.as_deref().unwrap_or(&data))?.unwrap_or(requested) };
        let explicit_local = readonly_source.is_some() || args.iter().any(|a|a=="--local"||a=="--serve-api")
            || settings["library_mode"].as_str()==Some("local");
        let model_diagnostic = args.iter().any(|a|["--smoke","--diagnose","--dimension-check","--benchmark-dimensions","--gui-smoke"].contains(&a.as_str()))
            && !args.iter().any(|a|a=="--connection-choice-check");
        let choose_connection=args.iter().any(|a|a=="--cobalt-ui-check") || remote.is_none() && !explicit_local && !model_diagnostic && !data.join("catalog.json").exists();
        let reader_enabled = readonly_source.is_some();
        Ok(Self {
            report: value("--report")
                .map(PathBuf::from)
                .unwrap_or_else(|| if library_check { home.join("library-check.json") }
                    else { home.join("verification/diagnostics.json") }),
            assets: value("--assets").map(PathBuf::from).or_else(|| readonly_source.as_ref().and_then(|_|home.parent().map(|dev|dev.join("assets")))),
            backend,
            device: value("--device"),
            dimension,
            dimension_check: args.contains(&"--dimension-check".into()),
            dimension_benchmark: args.contains(&"--benchmark-dimensions".into()),
            library_check,
            prepare_workers,
            gui_smoke: args.contains(&"--gui-smoke".into()),
            smoke: args.contains(&"--smoke".into()) || args.contains(&"--diagnose".into()),
            math: args.contains(&"--verify-math".into()),
            home,
            data,
            private_data,
            readonly_source,
            server: args.contains(&"--server".into()),
            shared_api: reader_enabled || args.contains(&"--serve-api".into()) || settings["shared_api"].as_bool().unwrap_or(false),
            remote,
            remote_credentials: None,
            choose_connection,
        })
    }
}
fn diagnostic(o: &Options) -> Res<serde_json::Value> {
    if o.library_check {
        let lib = store::Library::open_with_dimension(&o.data, o.dimension)?;
        return Ok(serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"passed":true,
            "library":display_path(&o.data),"dimension":lib.dimension,"roots":lib.roots.len(),
            "files":lib.roots.iter().map(|r| r.info.files).sum::<usize>(),
            "vectors":lib.roots.iter().map(|r| r.records.len()).sum::<usize>(),
            "note":"Read and verified existing catalog, snapshots, and vectors; no model startup or reindexing."}));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = |s: String| {
        let _ = atomic(&o.home.join("verification/progress.txt"), s.as_bytes());
    };
    let assets = runtime::assets(&o.home, o.assets.as_deref(), &cancel, &progress)?;
    let styles = style::Styles::load(&assets.join("style-models"))?;
    let math = styles.verify(&assets.join("math-reference.json"))?;
    if o.math {
        return Ok(serde_json::json!({"math":math}));
    }
    if std::env::args().any(|a|a=="--pdf-render-check") {
        return diagnostics::pdf_render(&o.home,&assets);
    }
    if let Some(i) = std::env::args().position(|a|a=="--pdf-file-check") {
        let input = std::env::args().nth(i+1).ok_or("--pdf-file-check needs a PDF path")?;
        return diagnostics::pdf_file(&o.home,&PathBuf::from(input),None,&assets,&progress);
    }
    let run = runtime::Runtime::start(
        &assets,
        &o.home.join("data"),
        &o.backend,
        o.device.as_deref(),
        cancel.clone(),
        &progress,
    )?;
    if std::env::args().any(|a|a=="--pdf-pages-check") {
        return diagnostics::pdf_pages(&o.home,&assets,&run.api,&progress);
    }
    if std::env::args().any(|a|a=="--pdf-file-index-check") {
        let args=std::env::args().collect::<Vec<_>>();
        let inputs=args.iter().enumerate().filter(|(_,a)|a.as_str()=="--pdf-file-index-check")
            .map(|(i,_)|args.get(i+1).filter(|a|!a.starts_with("--")).map(PathBuf::from)
                .ok_or_else(||"--pdf-file-index-check needs a PDF path".to_string())).collect::<Res<Vec<_>>>()?;
        if inputs.len()==1 {
            return diagnostics::pdf_file(&o.home,&inputs[0],Some(&run.api),&assets,&progress);
        }
        let mut reports=Vec::new();
        for (index,input) in inputs.iter().enumerate(){
            let home=o.home.join(format!("book-{}",index+1));
            std::fs::create_dir_all(home.join("data")).map_err(err)?;
            reports.push(diagnostics::pdf_file(&home,input,Some(&run.api),&assets,&progress)?);
        }
        return Ok(serde_json::json!({"passed":true,"books":reports}));
    }
    if let Some(i) = std::env::args().position(|a|a=="--pdf-recovery-check") {
        let path = std::env::args().nth(i+1).ok_or("--pdf-recovery-check needs a PDF path")?;
        return diagnostics::pdf_recovery(&o.home, &PathBuf::from(path), &run.api, &progress);
    }
    if o.dimension_benchmark {return dimension_checks::benchmark(o, &run, &cancel, &progress);}
    if o.dimension_check {return dimension_checks::run(o, &assets, &run, &cancel, &progress);}
    let mut lib = store::Library::open_with_dimension(&o.data, o.dimension)?;
    lib.prepare_workers=o.prepare_workers;
    let kinds: HashSet<String> = ["image"].into_iter().map(String::from).collect();
    // An explicitly selected tiny engineering sample, never a whole share scan.
    // The ordinary diagnostic still uses the frozen validation fixtures.
    let root = if let Some(i) = std::env::args().position(|a| a == "--smoke-root") {
        let path = std::env::args().nth(i + 1).ok_or("--smoke-root needs a folder")?;
        let root = canonical(&PathBuf::from(path))?;
        let entries = std::fs::read_dir(&root).map_err(err)?.take(4)
            .collect::<Result<Vec<_>, _>>().map_err(err)?;
        if entries.len() != 3 || !root.join("b01-001.jpg").is_file() {
            return Err("--smoke-root requires exactly three images, including b01-001.jpg".into());
        }
        for entry in entries {
            use std::os::windows::fs::MetadataExt;
            let meta = std::fs::symlink_metadata(entry.path()).map_err(err)?;
            let extension = entry.path().extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if !meta.is_file() || meta.file_attributes() & 0x400 != 0
                || !["jpg", "jpeg", "png", "webp"].contains(&extension.as_str()) {
                return Err("--smoke-root accepts only three regular image files; no folders or links".into());
            }
        }
        root
    } else { assets.join("validation") };
    let first = lib.index(
        &root,
        &kinds,
        &run.api,
        &cancel,
        &progress,
        &o.home.join("data"),
    )?;
    let second = lib.index(
        &root,
        &kinds,
        &run.api,
        &cancel,
        &progress,
        &o.home.join("data"),
    )?;
    let reloaded = store::Library::open(&o.data)?;
    let mut engine = search::Engine::new(&assets, &o.home.join("data"))?;
    let mut rankings = serde_json::Map::new();
    for method in ["similarity", "current", "contrastive"] {
        let q = search::Query {
            image: Some(root.join("b01-001.jpg")),
            aspect: if method == "similarity" {
                "similarity"
            } else {
                "style"
            }
            .into(),
            method: method.into(),
            ..Default::default()
        };
        rankings.insert(
            method.into(),
            serde_json::to_value(engine.search(&run.api, &reloaded, &q, &cancel, &progress)?)
                .map_err(err)?,
        );
    }
    let tq = search::Query {
        text: "a drawing of an animal".into(),
        ..Default::default()
    };
    let text = engine.search(&run.api, &reloaded, &tq, &cancel, &progress)?;
    let image_inputs = if std::env::args().any(|s| s == "--image-input-check") {
        diagnostics::image_transport(&o.home, &assets, &run.api, &mut engine, &reloaded, &progress)?
    } else { serde_json::Value::Null };
    let storage = if std::env::args().any(|s| s == "--storage-check") {
        diagnostics::storage(&o.home, &assets, &run.api, &progress)?
    } else {
        serde_json::Value::Null
    };
    let mut aspects = serde_json::Map::new();
    if std::env::args().any(|s| s == "--aspects") {
        for aspect in [
            "subject",
            "style",
            "pose",
            "viewpoint",
            "composition",
            "color",
            "lighting",
        ] {
            let q = search::Query {
                image: Some(root.join("b01-001.jpg")),
                aspect: aspect.into(),
                method: "baseline".into(),
                ..Default::default()
            };
            aspects.insert(
                aspect.into(),
                serde_json::to_value(engine.search(&run.api, &reloaded, &q, &cancel, &progress)?)
                    .map_err(err)?,
            );
        }
    }
    if second.embedded != 0 || second.reused != 3 || reloaded.all().len() != 3 {
        return Err("Rescan/reload verification did not preserve three cached images".into());
    }
    Ok(
        serde_json::json!({"backend":run.backend,"device":run.device,"probes":run.probes,"math":math,"first_index":first,"cached_rescan":second,"storage":storage,"image_inputs":image_inputs,"folders":reloaded.infos(),"rankings":rankings,"aspects":aspects,"text_query":text,"note":"Real inference and numerical compatibility checks; not a fresh retrieval quality benchmark."}),
    )
}
fn main() {
    let reader = dev_index::requested().unwrap_or_else(|error| { eprintln!("{error}"); std::process::exit(2) });
    if std::env::args().any(|a|a=="--server-lan-addresses"){println!("{}",serde_json::json!(server_tls::addresses()));return;}
    if cfg!(feature="desktop-debug"){
        let args=std::env::args().collect::<Vec<_>>();
        if args.iter().any(|a|a=="--public-validator-fault-timeout"){std::thread::sleep(std::time::Duration::from_secs(30));return;}
        if args.iter().any(|a|a=="--public-validator-fault-crash"){std::process::abort();}
        if args.iter().any(|a|a=="--public-validator-fault-memory"){let mut allocation=Vec::<u8>::with_capacity(900*1024*1024);allocation.resize(900*1024*1024,1);std::hint::black_box(allocation);return;}
        if args.iter().any(|a|a=="--public-isolation-check"){let mut results=serde_json::Map::new();for flag in ["--public-validator-fault-timeout","--public-validator-fault-crash","--public-validator-fault-memory"]{let start=std::time::Instant::now();let rejected=public_upload::helper(flag,b"x",1024).is_err();results.insert(flag.into(),serde_json::json!({"rejected":rejected,"seconds":start.elapsed().as_secs_f64()}));}println!("{}",serde_json::Value::Object(results));return;}
    }

    if std::env::args().any(|a|a=="--slider-value-check"){match approved_ui::numeric_manual_check(){Ok(())=>{println!("Native slider typing and invalid-value rejection passed");std::process::exit(0)},Err(e)=>{eprintln!("{e}");std::process::exit(1)}}}
    if let Some(i)=std::env::args().position(|a|a=="--media-fixture"){let path=std::env::args().nth(i+1).expect("Fixture path");match media_checks::fixture(std::path::Path::new(&path)){Ok(())=>std::process::exit(0),Err(e)=>{eprintln!("{e}");std::process::exit(1)}}}
    if let Some(i)=std::env::args().position(|a|a=="--media-playback-check"){let path=std::env::args().nth(i+1).expect("Fixture path");let report=std::env::args().nth(i+2).expect("Report path");match media_checks::playback(std::path::Path::new(&path),std::path::Path::new(&report)){Ok(v)=>{println!("{v}");std::process::exit(0)},Err(e)=>{eprintln!("{e}");std::process::exit(1)}}}
    if let Some(i)=std::env::args().position(|a|a=="--feature-http-check"){let path=std::env::args().nth(i+1).expect("Verification path");let assets=std::env::args().nth(i+2).expect("DEV assets path");match server_web::feature_check(std::path::Path::new(&path),std::path::Path::new(&assets)){Ok(v)=>{println!("{v}");std::process::exit(0)},Err(e)=>{eprintln!("{e}");std::process::exit(1)}}}
    #[cfg(feature = "dev-index-reader")]
    if let Some(i) = std::env::args().position(|a| a == "--prompt-math-check") {
        let outcome = (|| -> Res<serde_json::Value> {
            let home = PathBuf::from(std::env::args().nth(i + 1).ok_or("Missing verification home")?);
            let assets = PathBuf::from(std::env::args().nth(i + 2).ok_or("Missing DEV assets path")?);
            if !home.components().any(|part| part.as_os_str() == "verification") || home.exists() {
                return Err("Use a fresh DEV verification home".into());
            }
            search::manual_prompt_math(&assets, &home)
        })();
        match outcome {
            Ok(report) => { println!("{report}"); std::process::exit(0); }
            Err(error) => { eprintln!("{error}"); std::process::exit(1); }
        }
    }
    if let Some(i)=std::env::args().position(|a|a=="--invite-check"){let path=std::env::args().nth(i+1).expect("Disposable verification path");match server_accounts::manual_invite_check(std::path::Path::new(&path)){Ok(report)=>{println!("{report}");std::process::exit(0)},Err(e)=>{eprintln!("{e}");std::process::exit(1)}}}
    if let Some(i)=std::env::args().position(|a|a=="--multi-account-check"){let path=std::env::args().nth(i+1).expect("Disposable verification path");match server_accounts::manual_check(std::path::Path::new(&path)){Ok(report)=>{println!("{report}");std::process::exit(0)},Err(e)=>{eprintln!("{e}");std::process::exit(1)}}}
    if std::env::args().any(|a|a=="--public-upload-check"){std::process::exit(server_checks::upload_cli());}
    if std::env::args().any(|a|a=="--render-public-preview-stream"){std::process::exit(public_upload::preview_stream_worker());}
    if std::env::args().any(|a|a=="--render-public-preview"){std::process::exit(public_upload::preview_worker());}
    if std::env::args().any(|a|a=="--validate-public-image"){std::process::exit(public_upload::worker());}
    if let Err(error) = debug_log::init(reader.as_ref().map(|r| r.home.as_path())) {
        eprintln!("Cannot start Desktop debug logging: {error}");
        platform::message(&format!("Cannot start Desktop debug logging: {error}"));
        std::process::exit(1);
    }
    // An explicit diagnostic, isolated from the real library and model startup.
    if std::env::args().any(|a| a == "--debug-log-check") {
        debug_log::check();
        debug_log::event("process_exit", serde_json::json!({"code":0,"diagnostic":true}));
        return;
    }
    let result = (|| -> Res<()> {
        let args = std::env::args().collect::<Vec<_>>();
        let cleanup = args.iter().any(|a| a == "--clean-index-snapshots");
        let preview = args.iter().any(|a| a == "--preview-index-cleanup");
        let update_check = args.iter().any(|a| a == "--update-check");
        let indexing_check = args.iter().any(|a| a == "--indexing-check");
        let preparation_check=args.iter().any(|a|a=="--preparation-check");
        let headless = args.iter().any(|a|a=="--public-server-check") || args.iter().any(|a|a=="--preview-loading-check") || preparation_check || indexing_check || update_check || cleanup || preview || args.iter().any(|a| ["--search-audit-check", "--folder-map-check", "--chat-check", "--ai-config-check", "--chat-format-check", "--remote-check", "--serve-api", "--smoke", "--verify-math", "--diagnose", "--dimension-check", "--benchmark-dimensions", "--check-library"].contains(&a.as_str()));
        let opening = if headless { None } else { Some(opening::Opening::start()) };
        let o = Options::parse(reader)?;
        debug_log::event("options_ready", serde_json::json!({"home":display_path(&o.home),
            "library":display_path(&o.data),"backend":o.backend,"gui_smoke":o.gui_smoke,
            "prepare_workers":o.prepare_workers,"startup_mode":if o.choose_connection {"choose_connection"}else if o.remote.is_some(){"remote"}else{"local"}}));
        if args.iter().any(|a|a=="--chat-format-check"){let result=chat_format::manual(&o.home);save_json(&o.report,&result.as_ref().cloned().unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e})))?;return result.map(|_|());}
        if args.iter().any(|a|a=="--ai-config-check"){let result=chat_config::manual(&o.home);save_json(&o.report,&result.as_ref().cloned().unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e})))?;return result.map(|_|());}
        if args.iter().any(|a|a=="--public-server-check"){return server_checks::fixture(&o.home,o.assets.as_deref().ok_or("Server check requires --assets")?,&o.report);}
        if args.iter().any(|a|a=="--preview-loading-check"){
            let assets=o.assets.as_deref().ok_or("Preview check requires --assets")?;let result=if args.iter().any(|a|a=="--pdf-cache-only-check"){preview_checks::pdf_cache(&o.home,assets)}else{preview_checks::run(&o.home,assets)};
            save_json(&o.report,&result.as_ref().cloned().unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e})))?;return result.map(|_|());
        }
        if args.iter().any(|a|a=="--search-audit-check") {
            let assets=o.assets.as_deref().ok_or("--search-audit-check requires --assets")?;
            let cached=args.iter().position(|a|a=="--cached-folder-library").and_then(|i|args.get(i+1)).map(PathBuf::from);
            let result=recovery_checks::run(&o.home,assets,cached.as_deref());
            save_json(&o.report,&result.as_ref().cloned().unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e})))?;
            return result.map(|_|());
        }
        if args.iter().any(|a|a=="--folder-map-check") {
            let assets=o.assets.as_deref().ok_or("--folder-map-check requires --assets")?;
            let cached=args.iter().position(|a|a=="--cached-folder-library").and_then(|i|args.get(i+1)).map(PathBuf::from);
            let result=folder_map_checks::run(&o.home,assets,cached.as_deref());
            save_json(&o.report,&result.as_ref().cloned().unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e})))?;
            return result.map(|_|());
        }
        if args.iter().any(|a|a=="--chat-check") {
            let endpoint=args.iter().position(|a|a=="--chat-endpoint").and_then(|i|args.get(i+1)).ok_or("--chat-check requires an isolated --chat-endpoint")?;
            let assets=o.assets.as_deref().ok_or("--chat-check requires --assets")?;
            let result=chat::manual_check(&o.home,endpoint,assets);
            save_json(&o.report,&result.as_ref().cloned().unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e})))?;
            return result.map(|_|());
        }
        if preparation_check {
            let cancel=AtomicBool::new(false);
            let assets=runtime::assets(&o.home,o.assets.as_deref(),&cancel,&|_|{})?;
            let result=preparation_checks::run(&o.home,&assets);
            save_json(&o.report,&result.as_ref().map_err(|e|e.as_str()))?;
            if result?["passed"]!=true {return Err("Preparation check failed; see report".into());}
            return Ok(());
        }
        if indexing_check {
            let result = indexing_checks::run(&o.home);
            save_json(&o.report, &result.as_ref().map_err(|e|e.as_str()))?;
            let report = result?;
            if report["passed"] != true { return Err("Indexing failure-injection check failed; see report".into()); }
            return Ok(());
        }
        if update_check {
            let count = args.iter().position(|a| a == "--update-files").and_then(|i| args.get(i + 1))
                .map(|s| s.parse::<usize>().map_err(err)).transpose()?.unwrap_or(6000);
            if !(2..=100_000).contains(&count) { return Err("--update-files must be 2 through 100000".into()); }
            let result = update_checks::run(&o.home, count, o.dimension);
            save_json(&o.report, &result.as_ref().map_err(|e| e.as_str()))?;
            return result.map(|_| ());
        }
        if o.library_check {
            let result = (|| {
                let _lock = platform::lock(&o.home.join("data/.instance.lock"))?;
                let _library_lock = platform::lock(&o.data.join(".library.lock"))?;
                diagnostic(&o)
            })();
            match &result {
                Ok(report) => save_json(&o.report, report)?,
                Err(error) => save_json(&o.report, &serde_json::json!({"version":env!("CARGO_PKG_VERSION"),
                    "passed":false,"library":display_path(&o.data),"error":error,
                    "recovery":store::inspect_saved_catalog(&o.data, true)
                        .unwrap_or_else(|e|serde_json::json!({"passed":false,"error":e,"activated":false}))}))?,
            }
            return result.map(|_| ());
        }
        let _lock = platform::lock(&o.home.join("data/.instance.lock"))?;
        let _library_lock = if o.remote.is_none()&&!o.choose_connection {Some(platform::lock(&o.data.join(".library.lock"))?)}else{None};
        if args.iter().any(|a|a=="--remote-check") {
            let remote=o.remote.as_ref().ok_or("--remote-check needs --connect")?;
            if args.iter().any(|a|a=="--remote-login-stdin") {
                let credentials:serde_json::Value=serde_json::from_reader(std::io::stdin()).map_err(err)?;
                remote.client.login(credentials["username"].as_str().ok_or("Missing username")?,credentials["password"].as_str().ok_or("Missing password")?)?;
            }
            let state=remote.client.request("/refseek/v1/state",&serde_json::json!({}))?;
            let hits=remote.search(&search::Query{text:"a drawing of an animal".into(),..Default::default()})?;
            save_json(&o.report,&serde_json::json!({"passed":true,"state":state,"hits":hits,"local_model_started":false}))?;
            return Ok(());
        }
        if args.iter().any(|a|a=="--serve-api") {drop(_library_lock);return app::serve(o);}
        if cleanup || preview {
            let result = store::cleanup_snapshots(&o.data, preview);
            match &result {
                Ok(report) => save_json(&o.report, report)?,
                Err(e) => save_json(&o.report, &serde_json::json!({"error": e}))?,
            }
            return result.map(|_| ());
        }
        if o.smoke || o.math || o.dimension_check || o.dimension_benchmark {
            let r = diagnostic(&o);
            match &r {
                Ok(v) => save_json(&o.report, v)?,
                Err(e) => {
                    let _ = save_json(&o.report, &serde_json::json!({"error":e}));
                }
            }
            r?;
            return Ok(());
        }
        drop(_library_lock);
        app::run(o, opening)
    })();
    debug_log::event("process_exit", serde_json::json!({"code":if result.is_ok(){0}else{1},"error":result.as_ref().err()}));
    if let Err(e) = result {
        let args = std::env::args().collect::<Vec<_>>();
        if !args.iter().any(|a| {
            ["--public-server-check", "--search-audit-check", "--folder-map-check", "--chat-check", "--ai-config-check", "--chat-format-check", "--remote-check", "--serve-api", "--smoke", "--verify-math", "--diagnose", "--gui-smoke", "--dimension-check", "--benchmark-dimensions", "--clean-index-snapshots", "--preview-index-cleanup", "--check-library", "--update-check", "--indexing-check", "--preparation-check"].contains(&a.as_str())
        }) {
            platform::message(&e);
        }
        eprintln!("{e}");
        std::process::exit(1);
    }
}
