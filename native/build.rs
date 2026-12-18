use std::{env, fs, path::{Path, PathBuf}, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=resources/Refseek.rc");
    println!("cargo:rerun-if-changed=resources/RefseekDebug.ico");
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    embed_pdfjs(&output_dir);
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let output = output_dir.join("refseek-version.o");
    let compiler = env::var_os("WINDRES").unwrap_or_else(|| "windres.exe".into());
    let mut command = Command::new(compiler);
    if env::var_os("CARGO_FEATURE_DESKTOP_DEBUG").is_some() {
        command.args(["-D", "REFSEEK_DESKTOP_DEBUG"]);
    }
    let status = command
        .args(["-i", "resources/Refseek.rc", "-O", "coff", "-o"])
        .arg(&output)
        .status()
        .expect("MinGW windres is required to embed Refseek's Windows application information");
    assert!(status.success(), "Windows application resource compilation failed");
    println!("cargo:rustc-link-arg={}", output.display());
}

fn embed_pdfjs(output: &Path) {
    let root = Path::new("resources/server/web/pdfjs");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut entries = Vec::new();
    for prefix in ["", "cmaps", "iccs", "standard_fonts", "wasm"] {
        for entry in fs::read_dir(root.join(prefix)).expect("bundled PDF.js assets") {
            let entry = entry.expect("PDF.js asset");
            if !entry.file_type().expect("PDF.js asset type").is_file() { continue; }
            let path = entry.path();
            let mime = match (prefix, path.extension().and_then(|ext| ext.to_str())) {
                ("", Some("mjs")) | ("wasm", Some("js")) => "text/javascript",
                ("standard_fonts", Some("ttf")) => "font/ttf",
                ("cmaps", Some("bcmap")) | ("iccs", Some("icc")) |
                ("standard_fonts", Some("pfb")) => "application/octet-stream",
                (_, None) if entry.file_name().to_string_lossy().starts_with("LICENSE") => "text/plain",
                _ => continue,
            };
            let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            let file = std::path::absolute(&path).expect("PDF.js asset path");
            entries.push(format!("({name:?}, {mime:?}, include_bytes!({:?})),", file.to_string_lossy()));
        }
    }
    entries.sort_unstable();
    fs::write(output.join("pdfjs_assets.rs"), format!("&[\n{}\n]", entries.join("\n")))
        .expect("write embedded PDF.js asset list");
}
