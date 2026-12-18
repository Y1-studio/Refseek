//! Opt-in Desktop diagnostics. Never logs document text, vectors or environment.
use serde_json::{Value, json};
use std::{
    fs::OpenOptions, io::Write, path::PathBuf,
    sync::{OnceLock, mpsc}, time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Record {
    bytes: Vec<u8>,
    flush: bool,
    written: Option<mpsc::Sender<()>>,
}
struct Log { records: mpsc::SyncSender<Record>, start: Instant }
static LOG: OnceLock<Log> = OnceLock::new();

pub fn init(dev_home: Option<&std::path::Path>) -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if !cfg!(feature = "desktop-debug") && !args.iter().any(|a| a == "--debug-log") {
        return Ok(());
    }
    let value = |flag| args.iter().position(|a| a == flag)
        .and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let home = dev_home.map(PathBuf::from).or_else(||value("--home")).unwrap_or(std::env::current_exe().map_err(|e| e.to_string())?
        .parent().ok_or("No executable folder")?.to_owned());
    let dir = value("--debug-log-dir").unwrap_or_else(|| home.join("data/logs"));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let path = dir.join(format!("desktop-debug-{stamp}-{}.jsonl", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let (records, pending)=mpsc::sync_channel::<Record>(1024);
    std::thread::Builder::new().name("desktop-debug-log".into()).spawn(move|| {
        while let Ok(record)=pending.recv() {
            let result=file.write_all(&record.bytes).and_then(|_|file.flush()).and_then(|_|{
                if record.flush {file.sync_data()}else{Ok(())}
            });
            if result.is_err(){eprintln!("Desktop debug log write failed");}
            if let Some(written)=record.written{let _=written.send(());}
        }
    }).map_err(|error| error.to_string())?;
    LOG.set(Log { records, start: Instant::now() }).map_err(|_| "Debug logger already started")?;
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Write the panic first, before collecting a potentially expensive trace.
        event("panic", json!({"message":info.to_string()}));
        event("panic_backtrace", json!({"backtrace":std::backtrace::Backtrace::force_capture().to_string()}));
        previous(info);
    }));
    event("process_start", json!({"version":env!("CARGO_PKG_VERSION"),"debug_build":cfg!(feature="desktop-debug"),
        "executable":std::env::current_exe().ok(),"home":home,"log":path}));
    eprintln!("Desktop debug log: {}", path.display());
    Ok(())
}

pub fn event(name: &str, details: Value) {
    let Some(log) = LOG.get() else { return };
    let current = std::thread::current();
    let record = json!({"unix_ms":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
        "elapsed_ms":log.start.elapsed().as_millis(),"pid":std::process::id(),
        "thread":current.name().unwrap_or("unnamed"),"thread_id":format!("{:?}",current.id()),
        "event":name,"details":details});
    let Ok(mut bytes) = serde_json::to_vec(&record) else { return };
    bytes.push(b'\n');
    // Storage faults must not block the UI, search, or listener. Drop entries if the writer falls behind.
    if name=="process_exit" {
        let (written,ack)=mpsc::channel();
        if log.records.try_send(Record{bytes,flush:true,written:Some(written)}).is_ok(){
            let _=ack.recv_timeout(Duration::from_millis(500));
        }
    }else{
        let _=log.records.try_send(Record{bytes,flush:name.starts_with("panic"),written:None});
    }
}

pub struct Stage { name: &'static str, started: Instant, active: bool }
pub fn stage(name: &'static str, details: impl FnOnce() -> Value) -> Stage {
    let active = enabled();
    if active { event("stage_begin", json!({"stage":name,"context":details()})); }
    Stage { name, started: Instant::now(), active }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if self.active { event("stage_end", json!({"stage":self.name,
            "elapsed_ms":self.started.elapsed().as_millis(),"unwinding":std::thread::panicking()})); }
    }
}
pub fn enabled() -> bool { LOG.get().is_some() }

#[macro_export]
macro_rules! debug_event {
    ($name:expr, $details:expr) => {
        if $crate::debug_log::enabled() { $crate::debug_log::event($name, $details); }
    };
}

pub fn check() {
    assert!(enabled(), "Use the debug build or --debug-log for this diagnostic");
    let _stage = stage("logging_check", ||json!({"fixture":"synthetic.pdf"}));
    let caught = std::panic::catch_unwind(||panic!("Intentional caught panic for debug-log verification"));
    event("logging_check_complete", json!({"panic_caught":caught.is_err()}));
}
