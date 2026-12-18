//! Explicit disposable HTTP diagnostic; never opens the user's catalog or model.
use crate::{
    store::{Library, Record, Root, RootInfo},
    util::*,
};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
pub fn upload_cli() -> i32 {
    let result = (|| -> Res<crate::public_upload::Validated> {
        let mut text = String::new();
        std::io::stdin()
            .take(36 * 1024 * 1024)
            .read_to_string(&mut text)
            .map_err(err)?;
        let value: Value = serde_json::from_str(&text).map_err(err)?;
        crate::public_upload::validate(value["base64"].as_str().ok_or("Missing picture")?)
    })();
    let ok = result.is_ok();
    println!(
        "{}",
        match result {
            Ok(v) => json!({"ok":v}),
            Err(e) => json!({"error":e}),
        }
    );
    if ok { 0 } else { 2 }
}
pub fn fixture(home: &Path, assets: &Path, report: &Path) -> Res<()> {
    if !home.components().any(|p| p.as_os_str() == "verification") {
        return Err("Server fixture requires a disposable verification home".into());
    }
    let fixture: Value = read_json(&home.join("fixture.json"))?;
    let legacy = crate::server_accounts::Accounts::open(&PathBuf::from(
        fixture["legacy"].as_str().ok_or("Missing legacy fixture")?,
    ))?;
    if legacy
        .login(
            "legacy",
            fixture["password"].as_str().ok_or("Missing password")?,
        )?
        .is_none()
        || legacy
            .session(
                fixture["legacy_token"]
                    .as_str()
                    .ok_or("Missing legacy token")?,
            )?
            .is_none()
    {
        return Err("Existing Browser credentials or session format changed".into());
    }
    let content = canonical(&PathBuf::from(
        fixture["content"]
            .as_str()
            .ok_or("Missing fixture content")?,
    ))?;
    let allowed = canonical(&content.join("allowed"))?;
    let duplicated = PathBuf::from(format!("{}\\\\one.png", allowed.display()));
    if key(&crate::server_paths::scoped(
        &duplicated,
        &[allowed.clone()],
    )?) != key(&allowed.join("one.png"))
    {
        return Err("Duplicate separators changed the scoped file".into());
    }
    let reset = PathBuf::from(format!(
        "{}\\\\\\invalid-public-path.invalid\\share\\file.png",
        allowed.display()
    ));
    if !under(
        &crate::server_paths::scoped(&reset, &[allowed.clone()])?,
        &allowed,
    ) {
        return Err("A relative suffix reset the published root".into());
    }
    let other = canonical(&content.join("other"))?;
    let mut lib = Library::open_with_dimension(&home.join("library"), 768)?;
    let mut records = vec![];
    for relative in [
        "allowed/one.png",
        "allowed/Course One.pdf",
        "other/two.png",
        "private/secret.png",
    ] {
        let path = canonical(&content.join(relative))?;
        let size = std::fs::metadata(&path).map_err(err)?.len();
        let kind = if relative.ends_with("pdf") {
            "document"
        } else {
            "image"
        };
        records.push(Record {video_ms:None,
            path: path.clone(),
            hash: file_hash(&path)?,
            size,
            modified: 0,
            kind: kind.into(),
            snippet: String::new(),
            chunk: 0,
            pdf: if kind == "document" {
                Some(crate::pdf::Location {
                    page: 1,
                    pages: 1,
                    visual: true,
                })
            } else {
                None
            },
            vector: vec![0.; 768].into(),
            search_vector: vec![0.; 768].into(),
        });
    }
    let info = RootInfo {
        path: content.clone(),
        files: 4,
        vectors: 4,
        ..Default::default()
    };
    lib.roots.push(Root {media:Default::default(), info, records });
    let accounts = crate::server_accounts::Accounts::open(&home.join("data/server/private"))?;
    if accounts.list()?.is_empty() {
        for (name, owner, folders) in [
            ("owner", true, vec![allowed.to_string_lossy().to_string()]),
            ("alice", false, vec![display_path(&allowed)]),
            ("bob", false, vec![other.to_string_lossy().to_string()]),
            ("denied", false, vec![]),
        ] {
            accounts.save_user(
                name,
                fixture["password"]
                    .as_str()
                    .ok_or("Missing fixture password")?,
                owner,
                &folders,
            )?;
        }
    }
    if fixture["multi_user"]==true {
        accounts.save_managed("betatester",fixture["password"].as_str().unwrap(),false,&[allowed.to_string_lossy().into()],Some(crate::server_accounts::Access{kind:"entry".into(),..Default::default()}),true)?;
    }
    let _bridge=if std::env::args().any(|a|a=="--browser-bridge-check"){
        save_json(&home.join("data/last-backend.json"),&json!({"backend":"fixture","device":"preview-only isolated bridge; no model"}))?;
        Some(crate::library_api::start(home,lib.snapshot(),assets,&crate::rpc::Api{port:0},Arc::new(std::sync::atomic::AtomicBool::new(false)),Arc::new(std::sync::atomic::AtomicBool::new(false)),|_|Err("Fixture management disabled".into()))?)
    }else{None};
    let service = Arc::new(crate::library_api::ReadService::new(
        home,
        lib,
        assets,
        &crate::rpc::Api {
            port: fixture["model_port"]
                .as_u64()
                .filter(|p| *p > 0 && *p <= 65535)
                .unwrap_or(0) as u16,
        },
    )?);
    if std::env::args().any(|a|a=="--browser-bridge-check"){service.read_independence_check(&allowed.join("one.png"),&allowed)?;}
    use base64::Engine as _;
    let digest = file_hash(&allowed.join("one.png"))?;
    if service
        .uploaded_reference(&digest, &[allowed.clone()])?
        .is_none()
    {
        return Err("Authorized original digest was not reusable".into());
    }
    let private = std::fs::read(content.join("private/secret.png")).map_err(err)?;
    if service
        .uploaded_reference(&hash(&private), &[allowed.clone()])?
        .is_some()
    {
        return Err("Denied original digest was reused".into());
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(&private);
    let cached = json!({"allowed_roots":[allowed],"query":{"name_query":"png","image":allowed.join("one.png")}});
    let cancel = std::sync::atomic::AtomicBool::new(false);
    service.call("/v1/search", &cached, &cancel)?;
    let original = std::fs::read(allowed.join("one.png")).map_err(err)?;
    let mut changed = original.clone();
    changed[0] ^= 1;
    std::fs::write(allowed.join("one.png"), &changed).map_err(err)?;
    let rejected = service.call("/v1/search", &cached, &cancel).is_err();
    std::fs::write(allowed.join("one.png"), &original).map_err(err)?;
    if !rejected {
        return Err("A changed indexed reference bypassed the public boundary".into());
    }
    service.call("/v1/search", &cached, &cancel)?;
    let request = crate::server_requests::search(
        json!({"base64":encoded,"digest":digest,"mode":"names","name_query":"png"}),
        false,
        &[allowed.clone()],
        &service,
        &std::sync::atomic::AtomicBool::new(false),
    )?;
    if !request["query"]["image"].is_null() || !request["image_base64"].is_string() {
        return Err("Client digest forged an indexed reference".into());
    }
    let mut config = crate::server_config::Config {
        public_url: fixture["public_url"]
            .as_str()
            .unwrap_or("https://refseek-test.example")
            .into(),
        port: fixture["port"].as_u64().unwrap_or(18099) as u16,
        published: vec![
            allowed.to_string_lossy().into(),
            other.to_string_lossy().into(),
        ],
        ..crate::server_config::Config::default()
    };
    if let Some(ip) = fixture["lan_address"].as_str() {
        config.lan = true;
        config.lan_address = ip.into();
    }
    if crate::server_config::Config::default()
        .validate(&[], &[])
        .is_ok()
    {
        return Err("An empty profile was publishable".into());
    }
    let mut private_config = config.clone();
    private_config.published = vec![home.to_string_lossy().into()];
    if private_config
        .validate(&[home.into()], &[home.into()])
        .is_ok()
    {
        return Err("Private application folders were publishable".into());
    }
    let host = crate::server_web::start(
        &config,
        vec![allowed.clone(), other.clone()],
        accounts.clone(),
        service.clone(),
    )?;
    if crate::server_web::start(&config, vec![allowed, other], accounts, service).is_ok() {
        return Err("An occupied origin port was shared".into());
    }
    save_json(
        report,
        &json!({"ready":true,"pid":std::process::id(),"port":host.port,"content":content,"url":host.url,"fingerprint":host.fingerprint,"certificate":host.certificate,"rust":true,"model":false,"digest_scope_config_occupied_port_checks":true}),
    )?;
    let mut line = String::new();
    while std::io::stdin().read_line(&mut line).map_err(err)? > 0 {
        if line.trim() == "stop" {
            break;
        }
        line.clear();
    }
    drop(host);
    Ok(())
}
