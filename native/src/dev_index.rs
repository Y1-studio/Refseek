//! Resolve the DEV reader before opening logs, acquiring locks or loading settings.
use crate::util::*;
use std::path::PathBuf;

pub struct Reader {
    pub home: PathBuf,
    pub source: PathBuf,
}

pub fn requested() -> Res<Option<Reader>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--indexreadonly") {
        return Ok(None);
    }
    #[cfg(not(feature = "dev-index-reader"))]
    return Err("--indexreadonly is available only in packaged DEV".into());
    #[cfg(feature = "dev-index-reader")]
    resolve(&args).map(Some)
}

#[cfg(feature = "dev-index-reader")]
fn resolve(args: &[String]) -> Res<Reader> {
    let exe = std::env::current_exe().map_err(err)?;
    let dev = exe.parent().ok_or("Missing DEV package")?;
    let name = format!("Refseek-Dev-{}.exe", env!("CARGO_PKG_VERSION"));
    if exe.file_name() != Some(name.as_ref()) || !dev.ends_with("environments/dev") {
        return Err("--indexreadonly requires the versioned executable in environments/dev".into());
    }
    let home = dev.join("home");
    let data = home.join("data");
    let library = data.join("library");
    let assets = dev.join("assets");
    let logs = data.join("logs");
    for path in [&library, &assets, &logs] {
        crate::server_paths::no_links(path)?;
    }
    let mut tokens = args.iter();
    while let Some(flag) = tokens.next() {
        let expected = match flag.as_str() {
            "--indexreadonly" | "--local" | "--server" | "--dev-browser" => continue,
            "--backend" | "--prepare-workers" => {
                tokens.next().filter(|v| !v.starts_with('-')).ok_or("Missing option value")?;
                continue;
            }
            "--home" => &home,
            "--data-dir" => &library,
            "--assets" => &assets,
            "--debug-log-dir" => &logs,
            _ => return Err(format!("{flag} cannot be combined with --indexreadonly")),
        };
        let supplied = tokens.next().ok_or("Missing DEV path")?;
        if canonical(std::path::Path::new(supplied))? != canonical(expected)? {
            return Err(format!("{flag} must use its packaged DEV path in read-only mode"));
        }
    }
    let source = canonical(&dev.join("live-index-source"))?;
    if !source.join("catalog.json").is_file() || under(&source, &canonical(dev)?) {
        return Err("DEV live-index-source must point to an external published library".into());
    }
    Ok(Reader { home, source })
}
