//! Opt-in preview measurements and concurrency/quality checks in a disposable home.
use crate::util::*;
use std::{path::{Path,PathBuf},sync::{Arc,Mutex,Condvar,mpsc},time::{Duration,Instant}};
pub fn pdf_cache(home:&Path,assets:&Path)->Res<serde_json::Value>{
    if !home.components().any(|c|c.as_os_str()=="verification"){return Err("PDF cache check requires an isolated verification home".into());}
    let path=crate::diagnostics::pdf_fixture(home,assets)?;let original=std::fs::read(&path).map_err(err)?;
    let cache=home.join("cache");let mut renderer=crate::pdf::PreviewRenderer::default();let mut rows=vec![];
    for page in 1..=3 {
        let start=Instant::now();let cold=crate::previews::load_with_renderer(&path,Some(page),500,&cache,&mut renderer)?.to_rgba8();let cold_ms=start.elapsed().as_secs_f64()*1000.;
        crate::previews::flush_cache()?;
        let start=Instant::now();let warm=crate::previews::load_with_renderer(&path,Some(page),500,&cache,&mut renderer)?.to_rgba8();let warm_ms=start.elapsed().as_secs_f64()*1000.;
        if cold!=warm||cold.width().max(cold.height())>500{return Err("Cached PDF pixels changed or exceed 500px".into());}
        rows.push(serde_json::json!({"page":page,"cold_ms":cold_ms,"warm_ms":warm_ms,"pixels_equal":true}));
    }
    let count=std::fs::read_dir(&cache).map_err(err)?.count();if count!=3{return Err("PDF thumbnails did not reach disk cache".into());}
    let mut changed=original.clone();changed.extend_from_slice(b"\n% cache-invalidation-check\n");std::thread::sleep(Duration::from_millis(20));std::fs::write(&path,changed).map_err(err)?;
    crate::previews::load_with_renderer(&path,Some(1),800,&cache,&mut renderer)?;crate::previews::flush_cache()?;
    if std::fs::read_dir(&cache).map_err(err)?.count()!=4{return Err("Changed PDF reused stale thumbnail".into());}
    std::fs::write(&path,original).map_err(err)?;
    let strip=crate::public_upload::preview(&path,Some(3),crate::previews::STRIP_SIDE,&cache,false,&std::sync::atomic::AtomicBool::new(false))?;
    let full=crate::public_upload::preview(&path,Some(3),500,&cache,true,&std::sync::atomic::AtomicBool::new(false))?;
    let strip_image=image::load_from_memory(&strip).map_err(err)?;let full_image=image::load_from_memory(&full).map_err(err)?;
    if strip_image.width().max(strip_image.height())!=112||full_image.width().max(full_image.height())!=500||strip.len()>=full.len(){return Err("PDF strip preview must be smaller and separate from the reading preview".into());}
    Ok(serde_json::json!({"passed":true,"crt":false,"pages":rows,"source_invalidation":true,"isolated_fixture_only":true,"strip":{"max_side":112,"quality":crate::previews::STRIP_JPEG_QUALITY,"bytes":strip.len(),"reading_bytes":full.len(),"reading_max_side":500,"separate_pixels":true}}))
}
fn baseline(path:&Path,cache:&Path)->Res<image::DynamicImage>{
    let meta=std::fs::metadata(path).map_err(err)?;let modified=meta.modified().map_err(err)?.duration_since(std::time::UNIX_EPOCH).map_err(err)?.as_nanos();
    let id=hash(format!("{}:{}:{modified}:None:500:v2",path.display(),meta.len()).as_bytes());let target=cache.join(format!("{id}.png"));
    if let Ok(i)=image::open(&target){return Ok(i);}
    let i=crate::rpc::decoded(path)?;let i=if i.width()>500||i.height()>500{i.resize(500,500,image::imageops::FilterType::Lanczos3)}else{i};
    std::fs::create_dir_all(cache).map_err(err)?;i.save(&target).map_err(err)?;
    // The prior loader enumerated/statted its cache after every cold thumbnail.
    for entry in std::fs::read_dir(cache).map_err(err)?.flatten(){let _=entry.metadata();}Ok(i)
}
fn api_check(home:&Path,assets:&Path,source:&Path)->Res<serde_json::Value>{
    use crate::store::{Library,Record,Root,RootInfo};use std::sync::atomic::AtomicBool;use std::io::{Read,Write};
    let mut lib=Library::open_with_dimension(&home.join("library"),768)?;let source=canonical(source)?;let mut info=RootInfo::default();info.path=source.parent().unwrap().into();
    let size=std::fs::metadata(&source).map_err(err)?.len();let hash=file_hash(&source)?;
    lib.roots.push(Root{media:Default::default(),info,records:vec![Record{video_ms:None, path:source.clone(),size,modified:0,hash,kind:"image".into(),snippet:String::new(),chunk:0,pdf:None,vector:vec![0.;768].into(),search_vector:vec![0.;768].into()}]});
    let _host=crate::library_api::start(home,lib,assets,&crate::rpc::Api{port:0},Arc::new(AtomicBool::new(false)),Arc::new(AtomicBool::new(false)),|_|Err("Diagnostic has no writer".into()))?;
    let descriptor:serde_json::Value=read_json(&home.join("data/native-api.json"))?;let address=url::Url::parse(descriptor["url"].as_str().unwrap()).map_err(err)?;let port=address.port().unwrap();let secret=descriptor["key"].as_str().unwrap().to_string();
    let call=move|route:&str,body:serde_json::Value,authorized:bool|->Res<(u16,Vec<u8>)>{let body=body.to_string();let key=if authorized{secret.as_str()}else{"incorrect"};let mut socket=std::net::TcpStream::connect(("127.0.0.1",port)).map_err(err)?;socket.set_read_timeout(Some(Duration::from_secs(30))).map_err(err)?;
        socket.write_all(format!("POST {route} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).map_err(err)?;
        let mut bytes=vec![];socket.read_to_end(&mut bytes).map_err(err)?;let at=bytes.windows(4).position(|b|b==b"\r\n\r\n").ok_or("Invalid diagnostic HTTP response")?;
        let status=std::str::from_utf8(&bytes[..at]).map_err(err)?.split_whitespace().nth(1).unwrap().parse::<u16>().map_err(err)?;Ok((status,bytes[at+4..].to_vec()))};
    let query=serde_json::json!({"path":source,"allowed_roots":[source.parent().unwrap()]});
    let(a,first)=call("/v1/image",query.clone(),true)?;if a!=200||image::load_from_memory(&first).is_err(){return Err("Authorized API image failed".into());}
    let(b,second)=call("/v1/image",query.clone(),true)?;if b!=200||first!=second{return Err("Warm API preview changed".into());}
    if call("/v1/image",serde_json::json!({"path":source,"allowed_roots":[]}),true)?.0==200||call("/v1/image",query.clone(),false)?.0==200{return Err("API cached image bypassed authorization".into());}
    let call=Arc::new(call);let mut jobs=vec![];for _ in 0..3{let call=call.clone();let q=query.clone();jobs.push(std::thread::spawn(move||call("/v1/image",q,true)));}
    if call("/v1/state",serde_json::json!({}),true)?.0!=200{return Err("State request failed during previews".into());}for job in jobs{if job.join().map_err(|_|"Image HTTP worker panicked")??.0!=200{return Err("Concurrent API image failed".into());}}
    let original=std::fs::read(&source).map_err(err)?;let mut changed=original.clone();changed[0]^=1;std::fs::write(&source,&changed).map_err(err)?;let rejected=call("/v1/image",query,true);std::fs::write(&source,original).map_err(err)?;
    if rejected?.0==200{return Err("Cached preview bypassed indexed source hash".into());}
    Ok(serde_json::json!({"passed":true,"warm_png_exact":true,"concurrent_previews_and_state":true,"grants_and_key_enforced_on_cached_requests":true,"changed_source_rejected":true}))
}
pub fn run(home:&Path,assets:&Path)->Res<serde_json::Value>{
    std::fs::create_dir_all(home).map_err(err)?;
    let mut paths=std::fs::read_dir(assets.join("validation")).map_err(err)?.flatten().map(|e|e.path()).filter(|p|p.extension().is_some_and(|e|e.eq_ignore_ascii_case("jpg"))).collect::<Vec<_>>();paths.sort();paths.truncate(12);if paths.len()<3{return Err("Preview checks need three validation JPEGs".into());}
    let real_photos=paths.len();
    for(index,(width,height))in [(3200,2400),(2048,3072),(3840,2160)].into_iter().enumerate(){
        let path=home.join(format!("generated-large-{index}.jpg"));let image=image::RgbImage::from_fn(width,height,|x,y|{let v=x.wrapping_mul(1664525)^y.wrapping_mul(1013904223)^index as u32;image::Rgb([(v>>16)as u8,(v>>8)as u8,v as u8])});
        let file=std::fs::File::create(&path).map_err(err)?;image::codecs::jpeg::JpegEncoder::new_with_quality(file,93).encode_image(&image).map_err(err)?;paths.push(path);
    }
    for path in &paths{let _=std::fs::read(path).map_err(err)?;}
    let hashes=paths.iter().map(|p|file_hash(p)).collect::<Res<Vec<_>>>()?;
    let mut runs=vec![];
    for round in 0..2{
        let old_cache=home.join(format!("baseline-{round}"));let new_cache=home.join(format!("async-{round}"));let mut expected=vec![];let mut actual=vec![];let(mut before,mut after,mut flush)=(0.,0.,0.);
        for asynchronous in if round==0{[false,true]}else{[true,false]}{
            let start=Instant::now();
            if asynchronous{
                let(tx,rx)=mpsc::channel();let cache=new_cache.clone();let pool=crate::preview_queue::Pool::start(crate::preview_queue::workers(),move||{let tx=tx.clone();let cache=cache.clone();move|(index,path):(usize,PathBuf)|{let result=crate::previews::load(&path,None,800,&cache).map(|im|im.to_rgba8());let _=tx.send((index,result));}});
                for(index,path)in paths.iter().enumerate(){if !pool.push((index,path.clone()),false){return Err("Bounded preview queue rejected a visible page".into());}}
                for _ in &paths{actual.push(rx.recv_timeout(Duration::from_secs(60)).map_err(err)?);}after=start.elapsed().as_secs_f64()*1000.;
                let start=Instant::now();crate::previews::flush_cache()?;flush=start.elapsed().as_secs_f64()*1000.;
            }else{for path in &paths{expected.push(baseline(path,&old_cache)?.to_rgba8());}before=start.elapsed().as_secs_f64()*1000.;}
        }
        actual.sort_by_key(|(index,_)|*index);for(index,(_,im))in actual.into_iter().enumerate(){if im?!=expected[index]{return Err("Asynchronous preview pixels differ from the original Lanczos loader".into());}}
        let start=Instant::now();for path in &paths{let _=crate::previews::load(path,None,800,&new_cache)?;}let warm=start.elapsed().as_secs_f64()*1000.;
        runs.push(serde_json::json!({"round":round,"images":paths.len(),"baseline_serial_ready_ms":before,"async_all_ready_ms":after,"background_cache_flush_ms":flush,"warm_cached_serial_read_ms":warm,"pixel_identical":true}));
    }
    // Hold every normal worker; the reserved lane must still accept a viewer job.
    let gate=Arc::new((Mutex::new(false),Condvar::new()));let(tx,rx)=mpsc::channel();let held=gate.clone();
    let pool=crate::preview_queue::Pool::start(4,move||{let gate=held.clone();let tx=tx.clone();move|urgent:bool|{let _=tx.send(urgent);if !urgent{let(lock,ready)=&*gate;let mut open=lock.lock().unwrap();while !*open{open=ready.wait(open).unwrap();}}}});
    for _ in 0..3{pool.push(false,false);}for _ in 0..3{if rx.recv_timeout(Duration::from_secs(5)).map_err(err)?{return Err("Unexpected priority event".into());}}
    let start=Instant::now();pool.push(true,true);let priority=rx.recv_timeout(Duration::from_secs(5)).map_err(err)?;let priority_ms=start.elapsed().as_secs_f64()*1000.;
    {let(lock,ready)=&*gate;*lock.lock().unwrap()=true;ready.notify_all();}if !priority{return Err("Viewer blocked behind normal thumbnails".into());}
    for(path,hash)in paths.iter().zip(hashes){if file_hash(path)?!=hash{return Err("Preview source changed".into());}}
    let source=home.join("alpha-source.png");let original=image::RgbaImage::from_fn(1200,800,|x,y|image::Rgba([(x%256)as u8,(y%256)as u8,190,(x%256)as u8]));original.save(&source).map_err(err)?;
    let large=crate::previews::load(&source,None,2560,&home.join("cache"))?;
    let expected=image::DynamicImage::ImageRgba8(original).resize(500,500,image::imageops::FilterType::Lanczos3).to_rgba8();
    if large.to_rgba8()!=expected{return Err("Preview does not preserve proportional 500px pixels and transparency".into());}
    let bytes=crate::previews::png(&source,None,800,&home.join("cache"))?;let warm=crate::previews::png(&source,None,800,&home.join("cache"))?;if bytes!=warm{return Err("Encoded memory cache changed preview bytes".into());}
    crate::previews::flush_cache()?;let api=api_check(&home.join("api"),assets,&source)?;
    Ok(serde_json::json!({"passed":true,"workers":crate::preview_queue::workers(),"real_photos":real_photos,"generated_large_images":3,"runs":runs,"api":api,"priority_lane_ready_ms":priority_ms,"priority_while_all_normal_lanes_blocked":priority,"proportional_500px_pixels_and_alpha_exact":true,"encoded_cache_exact":true,"source_files_unchanged":true,"scope":"decoder/cache pipeline; excludes model startup, search and GPU uploads"}))
}
