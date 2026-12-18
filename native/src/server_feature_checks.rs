//! Exercise the real Rust handlers in-process: no TLS listener or tunnel.
use super::*;
pub(super) fn run(root:&Path,assets:&Path)->Res<Value>{
    if !root.components().any(|p|p.as_os_str()=="verification")||root.exists(){return Err("Use a fresh DEV verification directory".into());}
    std::fs::create_dir_all(root.join("content")).map_err(err)?;let content=canonical(&root.join("content"))?;
    for name in ["../escape", "..\\escape", "C:\\escape", "\\\\server\\share\\file", "file:stream", "CON.txt", "LPT1", "COM¹.txt", "trailing.", "trailing ", ".", "..", "bad\r\nname"] {
        assert!(crate::media::download_target(&content,name).is_err(),"Unsafe name accepted: {name}");
    }
    assert_eq!(crate::media::download_target(&content,"Lesson 01.mp4")?,content.join("Lesson 01.mp4"));
    let partial=content.join("download.partial");let destination=content.join("existing.txt");
    std::fs::write(&partial,b"new").map_err(err)?;std::fs::write(&destination,b"keep").map_err(err)?;
    assert!(crate::platform::publish_download(&partial,&destination).is_err());assert_eq!(std::fs::read(&destination).map_err(err)?,b"keep");
    crate::platform::publish_download(&partial,&content.join("new.txt"))?;
    let sensitive=content.join("NSFW Reference");let nested=sensitive.join("nested");
    std::fs::create_dir_all(&nested).map_err(err)?;
    let path=nested.join("fixture.mp4");let bytes=(0..1024u32).map(|i|(i%251)as u8).collect::<Vec<_>>();std::fs::write(&path,&bytes).map_err(err)?;
    let large=content.join("large.mp4");std::fs::File::create(&large).map_err(err)?.set_len(70*1024*1024).map_err(err)?;
    let media=[path.clone(),large].into_iter().map(|p|{let m=std::fs::metadata(&p).map_err(err)?;Ok(crate::media::Item{path:canonical(&p)?,size:m.len(),modified:m.modified().map_err(err)?.duration_since(std::time::UNIX_EPOCH).map_err(err)?.as_nanos(),kind:"video".into()})}).collect::<Res<Vec<_>>>()?;
    let picture = content.join("Curation fixture image.png");
    image::RgbImage::from_pixel(16, 16, image::Rgb([36, 72, 120])).save(&picture).map_err(err)?;
    let book = content.join("Curation fixture book.pdf");
    std::fs::write(&book, b"%PDF-1.4\n% Metadata-only curation fixture\n").map_err(err)?;
    let record = |path: &Path, pdf: Option<crate::pdf::Location>| -> Res<crate::store::Record> {
        let mut vector = vec![0.; 768];
        vector[0] = 1.;
        Ok(crate::store::Record {
            path: canonical(path)?, hash: file_hash(path)?, size: std::fs::metadata(path).map_err(err)?.len(),
            modified: 0, kind: if pdf.is_some() { "document" } else { "image" }.into(),
            snippet: String::new(), chunk: pdf.as_ref().map_or(0, |page| page.page as usize - 1), video_ms: None, pdf,
            vector: vector.clone().into(), search_vector: vector.into(),
        })
    };
    let mut records = vec![record(&picture, None)?];
    for page in 1..=2 { records.push(record(&book, Some(crate::pdf::Location{page,pages:2,visual:true}))?); }
    let home=root.join("home");let mut lib=crate::store::Library::open(&root.join("library"))?;lib.roots.push(crate::store::Root{info:crate::store::RootInfo{path:content.clone(),..Default::default()},records,media:Arc::new(media)});lib.commit()?;
    let catalog_before = file_hash(&lib.dir.join("catalog.json"))?;
    assert_eq!(crate::spicy_warning::load(&home)?,crate::spicy_warning::DEFAULT);
    let warning="Host warning: <img src=x onerror=alert(1)>\nSensitive material. 🔥";
    crate::spicy_warning::save(&home,warning)?;
    assert_eq!(crate::spicy_warning::load(&home)?,warning);
    assert!(crate::spicy_warning::save(&home,&"🔥".repeat(2001)).is_err());
    assert_eq!(crate::spicy_warning::load(&home)?,warning);
    assert_eq!(crate::spicy_warning::save(&home,"  ")?,crate::spicy_warning::DEFAULT);
    crate::spicy_warning::save(&home,warning)?;
    let media_id=|name:&str|->Res<String>{
        let item=lib.roots[0].media.iter().find(|item|item.path.file_name().is_some_and(|file|file==name)).ok_or("Missing fixture media")?;
        Ok(crate::media::id(&lib.dir,item))
    };
    let id=media_id("fixture.mp4")?;let large_id=media_id("large.mp4")?;let data=lib.dir.clone();
    let accounts=Accounts::open(&home.join("data/server/private"))?;let password="dev-handler-fixture-password";accounts.create_user("host",password,true,&[display_path(&content)])?;
    let(_,invite_key)=accounts.generate_invite(&[display_path(&content)])?;
    let service=Arc::new(ReadService::new(&home,lib,assets,&crate::rpc::Api{port:0})?);
    let fixture = |lan: bool| {
        let host = if lan { "192.168.1.9:8109" } else { "refseek-dev.example" };
        Arc::new(Shared {
            host: host.into(), origin: format!("https://{host}"), lan,
            tutorials: if lan { crate::tutorials::Guides::installed() } else { None },
            published: vec![content.clone()], accounts: accounts.clone(), service: service.clone(),
            stop: Arc::new(AtomicBool::new(false)), expensive: Arc::new(Semaphore::new(2)),
            previews: Arc::new(Semaphore::new(4)), preview_normal: Arc::new(Semaphore::new(3)),
            preview_large: Arc::new(Semaphore::new(1)), downloads: Arc::new(Semaphore::new(2)),
            account_previews: Mutex::new(HashMap::new()), logins: Arc::new(Semaphore::new(2)),
            attempts: Mutex::new(HashMap::new()), jobs: Mutex::new(vec![]),
            sessions: LaunchSessions::default(), pages: Default::default(), chat: Default::default(),
        })
    };
    let mut shared = fixture(false);
    let runtime=tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(err)?;
    runtime.block_on(async{
        async fn request(shared:Arc<Shared>,method:&str,path:&str,value:Value,cookie:&str,csrf:&str,range:&str)->Res<(u16,HeaderMap,Vec<u8>)>{
            let mut request = Request::builder().method(method).uri(path)
                .header("host", shared.host.as_str()).header("origin", shared.origin.as_str())
                .header("content-type", "application/json");
            let peer = if shared.lan { "192.168.1.8:12345" } else {
                request = request.header("x-forwarded-proto","https").header("cf-connecting-ip","192.0.2.20");
                "127.0.0.1:12345"
            };
            if !cookie.is_empty() { request = request.header("cookie", cookie); }
            if !csrf.is_empty() { request = request.header("x-refseek-csrf", csrf); }
            if !range.is_empty() { request = request.header("range", range); }
            let request = request.body(Body::from(value.to_string())).map_err(err)?;
            let response = handle(State(shared), Extension(peer.parse().unwrap()), request).await;
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let data = axum::body::to_bytes(response.into_body(),4*1024*1024).await.map_err(err)?;
            Ok((status, headers, data.to_vec()))
        }
        let(status,headers,_)=request(shared.clone(),"POST","/api/invite/redeem",json!({"key":invite_key,"username":"recipient","password":password}),"","","").await?;assert_eq!(status,200);
        let cookie=headers.get("set-cookie").unwrap().to_str().map_err(err)?.split(';').next().unwrap().to_string();let token=cookie.split_once('=').unwrap().1;let csrf=accounts.session(token)?.ok_or("Missing new session")?.csrf;
        assert_eq!(request(shared.clone(),"POST","/api/invite/redeem",json!({"key":invite_key,"username":"second","password":password}),"","","").await?.0,400);
        for route in ["/users","/api/users","/api/invites/generate","/api/spicy_warning"]{assert_ne!(request(shared.clone(),if route=="/users"{"GET"}else{"POST"},route,json!({}),&cookie,&csrf,"").await?.0,200);}
        let (status,_,body)=request(shared.clone(),"GET","/api/status",json!({}),&cookie,"","").await?;
        assert_eq!(status,200);assert_eq!(serde_json::from_slice::<Value>(&body).map_err(err)?["spicy_warning"],warning);
        crate::spicy_warning::save(&home,"Changed without restarting")?;
        let (_,_,body)=request(shared.clone(),"GET","/api/status",json!({}),&cookie,"","").await?;
        assert_eq!(serde_json::from_slice::<Value>(&body).map_err(err)?["spicy_warning"],"Changed without restarting");
        let (status,headers,_)=request(shared.clone(),"POST","/api/login",json!({"username":"host","password":password}),"","","").await?;assert_eq!(status,200);
        let host_cookie=headers.get("set-cookie").unwrap().to_str().map_err(err)?.split(';').next().unwrap().to_string();let host_csrf=accounts.session(host_cookie.split_once('=').unwrap().1)?.unwrap().csrf;
        assert_eq!(serde_json::from_slice::<Value>(&request(shared.clone(),"GET","/api/status",json!({}),&host_cookie,"","").await?.2).map_err(err)?["can_mark_useless_pages"], true);
        assert_eq!(serde_json::from_slice::<Value>(&request(shared.clone(),"GET","/api/status",json!({}),&cookie,"","").await?.2).map_err(err)?["can_mark_useless_pages"], false);
        let image_report = json!({"path":display_path(&picture)});
        let first_page = json!({"path":display_path(&book),"page":1});
        let report_url = "/api/useless_pages";
        assert_eq!(request(shared.clone(),"POST",report_url,image_report.clone(),&cookie,&csrf,"").await?.0,403);
        assert_eq!(request(shared.clone(),"POST",report_url,image_report.clone(),&host_cookie,"","").await?.0,403);
        for invalid in [json!({"path":display_path(&book)}),json!({"path":display_path(&book),"page":3}),json!({"path":display_path(&picture),"page":1})] {
            assert_eq!(request(shared.clone(),"POST",report_url,invalid,&host_cookie,&host_csrf,"").await?.0,400);
        }
        for mark in [image_report.clone(),first_page,image_report] {
            assert_eq!(request(shared.clone(),"POST",report_url,mark,&host_cookie,&host_csrf,"").await?.0,200);
        }
        for include_marked in [false, true] {
            let mut controls = json!({"mode":"names","name_query":"Curation fixture image","k":10});
            if include_marked { controls["ignore_useless_pages"] = json!(false); }
            let (status, _, bytes) = request(shared.clone(),"POST","/api/search_image",controls,&cookie,&csrf,"").await?;
            assert_eq!(status,200);
            assert_eq!(serde_json::from_slice::<Value>(&bytes).map_err(err)?["results"].as_array().map(Vec::len),Some(usize::from(include_marked)));
            let controls = json!({"mode":"pdfs","name_query":"Curation fixture book","k":10,"ignore_useless_pages":!include_marked});
            let (status, _, bytes) = request(shared.clone(),"POST","/api/search_image",controls,&cookie,&csrf,"").await?;
            assert_eq!(status,200);
            assert_eq!(serde_json::from_slice::<Value>(&bytes).map_err(err)?["results"][0]["pdf"]["page"], if include_marked {1} else {2});
        }
        let original = format!("/file?path={}", url::form_urlencoded::byte_serialize(display_path(&picture).as_bytes()).collect::<String>());
        assert_eq!(request(shared.clone(),"GET",&original,json!({}),&cookie,"","").await?.0,200);
        assert_eq!(file_hash(&data.join("catalog.json"))?, catalog_before);
        for (who,proof) in [(&cookie,&csrf),(&host_cookie,&host_csrf)] {
            assert_ne!(request(shared.clone(),"GET","/api/invite-log",json!({}),who,proof,"").await?.0,200);
            for route in ["/api/users","/api/users/remove","/api/invites/generate","/api/folder_labels","/api/index","/api/forget","/api/index_settings","/api/cleanup_snapshots","/api/cancel","/refseek/v1/cancel","/refseek/v1/action"]{
                assert_ne!(request(shared.clone(),"POST",route,json!({"action":{"type":"cleanup"}}),who,proof,"").await?.0,200,"Remote host operation: {route}");
            }
        }
        assert_eq!(request(shared.clone(),"POST","/refseek/v1/media_chunk",json!({"id":id}),&cookie,"","").await?.0,403);
        let (_,empty_key)=accounts.generate_invite(&[])?;
        let empty_token=accounts.redeem_invite(&empty_key,"no-grants",password)?;shared.sessions.add(&empty_token)?;
        let empty_cookie=format!("{COOKIE}={empty_token}; refseek_spicy=1");let empty_csrf=accounts.session(&empty_token)?.unwrap().csrf;
        // Exercise the package's authenticated LAN path entirely in process.
        let lan = fixture(true);
        let tutorials = lan.tutorials.is_some();
        if tutorials {
            let script = "/dev-tutorials/index.js";
            let video = "/dev-tutorials/01.mp4";
            assert_eq!(request(shared.clone(),"GET",script,json!({}),&cookie,"","").await?.0,404);
            for resource in [script, video] {
                assert_eq!(request(lan.clone(),"GET",resource,json!({}),"","","").await?.0,401);
            }
            lan.sessions.add(&empty_token)?;
            assert_eq!(request(lan.clone(),"GET",video,json!({}),&empty_cookie,"","").await?.0,403);
            let (code, headers, _) = request(lan.clone(),"POST","/api/login",
                json!({"username":"recipient","password":password}),"","","").await?;
            assert_eq!(code,200);
            let login = headers["set-cookie"].to_str().map_err(err)?.split(';').next().unwrap();
            let session = accounts.session(login.split_once('=').unwrap().1)?.unwrap();
            let (code, policy, page) = request(lan.clone(),"GET","/",json!({}),login,"","").await?;
            assert_eq!(code,200);
            let page = String::from_utf8(page).map_err(err)?;
            assert!(page.contains(script) && page.contains("data-server=\"public\""));
            std::fs::write(root.join("lan-page.html"),page.replace(&session.csrf, "fixture")).map_err(err)?;
            std::fs::write(root.join("lan-policy.txt"),policy["content-security-policy"].as_bytes()).map_err(err)?;
            for asset in ["index.js","panel.html","style.css","lessons.json"] {
                let (code,_,data) = request(lan.clone(),"GET",&format!("/dev-tutorials/{asset}"),json!({}),login,"","").await?;
                assert!(code == 200 && !data.is_empty());
            }
            for n in 1..=14 {
                let path = format!("/dev-tutorials/{n:02}.mp4");
                let (code, headers, body) = request(lan.clone(),"HEAD",&path,json!({}),login,"","").await?;
                assert!(code == 200 && body.is_empty() && headers["content-type"] == "video/mp4");
                let (code, _, sample) = request(lan.clone(),"GET",&path,json!({}),login,"","bytes=4-7").await?;
                assert_eq!(code,206);
                assert_eq!(sample.as_slice(), b"ftyp");
            }
            assert_eq!(request(lan.clone(),"POST","/api/logout",json!({}),login,&session.csrf,"").await?.0,200);
            assert_eq!(request(lan.clone(),"GET",video,json!({}),login,"","bytes=4-7").await?.0,401);
        }
        drop(lan);
        assert_eq!(request(shared.clone(),"POST","/refseek/v1/media_chunk",json!({"id":id,"allowed_roots":[content],"show_spicy":true}),&empty_cookie,&empty_csrf,"").await?.0,404);
        let(status,headers,data_bytes)=request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&cookie,"","bytes=2-5").await?;assert_eq!(status,206);assert_eq!(data_bytes,bytes[2..6]);assert_eq!(headers.get("content-range").unwrap(),"bytes 2-5/1024");
        let(status,headers,body)=request(shared.clone(),"HEAD",&format!("/media/{large_id}"),json!({}),&cookie,"","").await?;assert_eq!(status,200);assert_eq!(headers.get("content-length").unwrap(),(70*1024*1024).to_string().as_str());assert!(body.is_empty());
        std::fs::OpenOptions::new().write(true).open(content.join("large.mp4")).map_err(err)?.set_len(70*1024*1024+1).map_err(err)?;
        assert_eq!(request(shared.clone(),"HEAD",&format!("/media/{large_id}"),json!({}),&cookie,"","").await?.0,404);
        assert_eq!(request(shared.clone(),"GET",&format!("/media/{large_id}"),json!({}),&cookie,"","bytes=0-15").await?.0,404);
        assert_eq!(request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&cookie,"","bytes=99999-").await?.0,416);
        let course=crate::folder_labels::Label{course:true,..Default::default()};
        crate::folder_labels::save(&data,&content,course)?;
        crate::folder_labels::save(&data,&sensitive,course)?;
        let policy_before=request(shared.clone(),"GET","/api/visibility",json!({}),&cookie,"","").await?.2;
        let mut label=crate::folder_labels::load(&data)?.get(&sensitive);
        label.spicy=true;
        crate::folder_labels::save(&data,&sensitive,label)?;
        let labels=crate::folder_labels::load(&data)?;
        assert_eq!(labels.get(&content),course);
        assert_eq!(labels.get(&sensitive),label);
        assert!(labels.spicy(&path));
        assert!(!labels.spicy(&content.join("large.mp4")));
        assert_eq!(request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&cookie,"","").await?.0,404);
        assert_eq!(request(shared.clone(),"POST","/refseek/v1/media_chunk",json!({"id":id,"show_spicy":true}),&cookie,&csrf,"").await?.0,404);
        let policy_after=request(shared.clone(),"GET","/api/visibility",json!({}),&cookie,"","").await?.2;assert_ne!(policy_before,policy_after);
        let opted_in=format!("{cookie}; refseek_spicy=1");assert_eq!(request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&opted_in,"","bytes=-4").await?.2,bytes[1020..]);
        let highest = format!("{cookie}; refseek_spicy=2");
        assert_eq!(request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&highest,"","bytes=-4").await?.2,bytes[1020..]);
        crate::folder_labels::save(&data, &nested, crate::folder_labels::Label{degenerate:true,..Default::default()})?;
        assert_eq!(request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&opted_in,"","bytes=-4").await?.0,404);
        assert_eq!(request(shared.clone(),"POST","/refseek/v1/media_chunk",json!({"id":id,"content_level":2}),&opted_in,&csrf,"").await?.0,404);
        assert_eq!(request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&highest,"","bytes=-4").await?.2,bytes[1020..]);

        use crate::server_accounts::GrantGroup;
        let readers = ["no-grants".to_string(), "recipient".to_string()];
        let old = [display_path(&content)];
        let replacement = [display_path(&sensitive)];
        assert!(accounts.replace_group_grants(GrantGroup::Normal, &readers[1..], &replacement).is_err());
        assert_eq!(accounts.session(token)?.unwrap().user.folders, old);
        accounts.replace_group_grants(GrantGroup::Normal, &readers, &replacement)?;
        assert_eq!(request(shared.clone(),"GET",&format!("/media/{id}"),json!({}),&highest,"","").await?.0,401);
        let readers_after = accounts.list()?;
        for user in &readers_after {
            assert_eq!(user.folders.as_slice(), if user.owner { &old } else { &replacement });
        }
        let relogin = accounts.login("recipient", password)?.ok_or("Bulk update changed the password")?;
        assert_eq!(accounts.session(&relogin)?.unwrap().user.folders, replacement);
        assert!(accounts.session(host_cookie.split_once('=').unwrap().1)?.is_some());
        accounts.replace_group_grants(GrantGroup::Admin, &["host".into()], &[])?;
        let after = accounts.list()?;
        assert!(after[0].owner && after[0].folders.is_empty());
        assert!(after[1..].iter().all(|account| account.folders == replacement));
        accounts.replace_group_grants(GrantGroup::Normal, &readers, &[])?;
        assert!(accounts.list()?.iter().all(|account| account.folders.is_empty()));
        assert!(accounts.session(&relogin)?.is_none());
        assert_eq!(shared.published, vec![content.clone()]);
        Arc::get_mut(&mut shared).ok_or("Fixture handlers still running")?.service =
            status_scale_service(root, &home, assets, &content)?;
        let (_, scale_key) = accounts.generate_invite(&[display_path(&content)])?;
        let scale_token = accounts.redeem_invite(&scale_key, "scale-viewer", password)?;
        shared.sessions.add(&scale_token)?;
        let timed_out = library_status(shared.clone(), json!({"allowed_roots":[content],"content_level":0}), Duration::from_millis(50)).await?;
        assert!(timed_out.is_none(), "Scale fixture must exceed its first response deadline");
        shared.service.verify_completed_status(STATUS_SCALE_FILES_PER_FOLDER)?;
        let mut status_ms = Vec::new();
        for level in 0..=2 {
            let scale_cookie = format!("{COOKIE}={scale_token}; refseek_spicy={level}");
            let started = std::time::Instant::now();
            let (code, _, body) = request(shared.clone(),"GET","/api/status",json!({}),&scale_cookie,"","").await?;
            status_ms.push(started.elapsed().as_millis() as u64);
            assert_eq!(code, 200, "Large catalog status failed at level {level}");
            let state: Value = serde_json::from_slice(&body).map_err(err)?;
            assert_eq!(state["files"], (level + 1) * STATUS_SCALE_FILES_PER_FOLDER);
            assert_eq!(state["vectors"], state["files"]);
            assert_eq!(state["roots"], json!([display_path(&content)]));
            assert!(!state["folder_tree"].as_array().unwrap().iter().any(|folder|
                folder["path"].as_str().unwrap().contains("content-unpublished")));
            let standard_child = key(&content.join("standard").join("child"));
            assert_eq!(state["folder_labels"][standard_child]["course"], true);
            let restricted_child = key(&content.join("spicy").join("highest").join("child"));
            if level == 2 {
                assert_eq!(state["folder_labels"][restricted_child], json!({"spicy":false,"degenerate":true,"course":true}));
            } else {
                assert!(state["folder_labels"][restricted_child].is_null());
            }
        }
Ok(json!({"passed":true,"actual_rust_handlers":true,"authenticated_lan_tutorials":tutorials,"network_listener":false,"large_catalog_recovered_status_ms":status_ms[0],"large_catalog_cold_status_ms":&status_ms[1..],"large_catalog_records":4*STATUS_SCALE_FILES_PER_FOLDER,"useless_page_report_and_search":true,"useless_page_guest_and_csrf_denied":true,"useless_page_original_and_catalog_unchanged":true,"invite_redemption":true,"remote_invite_log_denied":true,"remote_management_denied":true,"owner_management_denied":true,"forged_grants_denied":true,"csrf_required":true,"download_path_traversal_denied":true,"download_no_overwrite":true,"ranges_and_head":true,"large_media":true,"changed_media_rejected":true,"spicy_gates_stream_and_chunks":true,"client_cannot_override_visibility":true,"visibility_updates":true,"degenerate_gates_stream_and_chunks":true,"bulk_group_grants":true,"session_revocation":true}))
    })
}

const STATUS_SCALE_FILES_PER_FOLDER: usize = 112_631;

fn status_scale_service(root: &Path, home: &Path, assets: &Path, content: &Path) -> Res<Arc<ReadService>> {
    use crate::folder_labels::{Label, Labels};
    use crate::store::{Library, Record, Root, RootInfo};

    let mut library = Library::open(&root.join("status-scale-library"))?;
    let spicy = content.join("spicy");
    let highest = spicy.join("highest");
    let mut labels = Labels::default();
    // Legacy spelling still matches at a folder boundary, with inherited course and visibility.
    let legacy_key = content.to_string_lossy().to_uppercase().replace('\\', "/");
    labels.folders.insert(legacy_key, Label { course: true, ..Default::default() });
    labels.folders.insert(key(&spicy), Label { spicy: true, ..Default::default() });
    labels.folders.insert(key(&highest), Label { degenerate: true, ..Default::default() });
    for i in 0..210 {
        labels.folders.insert(key(&content.join(format!("other-folder-{i:03}"))), Label { spicy: true, ..Default::default() });
    }
    save_json(&library.dir.join("folder-labels.json"), &labels)?;
    let outside = content.with_file_name("content-unpublished");
    let mut vector = vec![0.; 768];
    vector[0] = 1.;
    let vector: Arc<[f64]> = vector.into();
    let mut records = Vec::with_capacity(4 * STATUS_SCALE_FILES_PER_FOLDER);
    for folder in [content.join("standard"), spicy, highest, outside] {
        let child = folder.join("child");
        records.extend((0..STATUS_SCALE_FILES_PER_FOLDER).map(|i| Record {
            path: child.join(format!("fixture-{i:06}.png")),
            hash: String::new(), size: 1, modified: 0, kind: "image".into(), snippet: String::new(),
            chunk: 0, video_ms: None, pdf: None, vector: vector.clone(), search_vector: vector.clone(),
        }));
    }
    library.roots.push(Root {
        info: RootInfo { path: content.parent().ok_or("Fixture content has no parent")?.into(), ..Default::default() },
        records,
        media: Arc::new(Vec::new()),
    });
    Ok(Arc::new(ReadService::new(home, library, assets, &crate::rpc::Api { port: 0 })?))
}
