//! Opt-in 2.2.2 checks. Writes only its explicit isolated home; no model startup.
use crate::{search::{Engine,Query},store::{Library,SearchSnapshot},util::*};
use serde_json::{json,Value};
use std::{path::Path,sync::{Arc,atomic::AtomicBool},time::Instant};
fn check(ok:bool,label:&str)->Res<()>{if ok{Ok(())}else{Err(format!("2.2.2 check failed: {label}"))}}
pub fn run(home:&Path,assets:&Path,cached:Option<&Path>)->Res<Value>{
    std::fs::create_dir_all(home).map_err(err)?;
    let prompts=crate::search::manual_prompt_math(assets,home)?;
    let source=home.join("preview-source.png");
    let original=image::RgbaImage::from_fn(1200,800,|x,y|{let c=if (x/4)%2==0{0}else{255};image::Rgba([c,if y<10{255}else{c},c,255])});
    original.save(&source).map_err(err)?;let before=file_hash(&source)?;
    let small=crate::previews::load(&source,None,crate::previews::THUMB_SIDE,&home.join("previews"))?;
    let large=crate::previews::load(&source,None,crate::previews::LARGE_SIDE,&home.join("previews"))?;
    check(small.width()==800&&small.height()==533,"800px full-frame thumbnail")?;
    check(large.to_rgba8()==original,"large preview never upsamples or loses source pixels")?;
    let cached_small=crate::previews::load(&source,None,crate::previews::THUMB_SIDE,&home.join("previews"))?;
    check(cached_small.to_rgba8()==small.to_rgba8(),"lossless cached thumbnail")?;
    let old=image::DynamicImage::ImageRgba8(original.clone()).resize(400,400,image::imageops::FilterType::Triangle).resize(300,300,image::imageops::FilterType::Triangle).resize(800,800,image::imageops::FilterType::Triangle);
    let contrast=|im:&image::DynamicImage|{let im=im.to_luma8();let y=im.height()/2;(1..im.width()).map(|x|(im.get_pixel(x,y)[0] as f64-im.get_pixel(x-1,y)[0] as f64).abs()).sum::<f64>()/(im.width()-1) as f64};
    let sharper=contrast(&small);let previous=contrast(&old);check(sharper>previous*1.5,"fine lines remain clearer than the old double resize")?;
    check(file_hash(&source)?==before,"preview source stays unchanged")?;
    let mut timing=Value::Null;
    if let Some(path)=cached{
        let started=Instant::now();let lib=Library::open(path)?;let startup_ms=started.elapsed().as_secs_f64()*1000.;
        let cache=SearchSnapshot::new(&lib);let first=cache.get()?;cache.publish(&lib)?;check(Arc::ptr_eq(&first,&cache.get()?),"unchanged publication reuses snapshot")?;
        let reference=lib.roots.iter().flat_map(|r|&r.records).find(|r|r.kind=="image"&&r.path.is_file()).map(|r|r.path.clone());
        let mut engine=Engine::new(assets,&home.join("data"))?;let api=crate::rpc::Api{port:0};let cancel=AtomicBool::new(false);
        let query=Query{image:reference.clone(),strength:0.,..Default::default()};
        let mut reload_ms=Vec::new();let mut cached_ms=Vec::new();let mut maximum_error=0f64;let mut count=0;
        for _ in 0..2{
            let started=Instant::now();let reloaded=Library::open(path)?;let baseline=if reference.is_some(){engine.search(&api,&reloaded,&query,&cancel,&|_|{})?}else{vec![]};reload_ms.push(started.elapsed().as_secs_f64()*1000.);drop(reloaded);
            let started=Instant::now();let snapshot=cache.get()?;let actual=if reference.is_some(){engine.search(&api,&snapshot,&query,&cancel,&|_|{})?}else{vec![]};cached_ms.push(started.elapsed().as_secs_f64()*1000.);
            check(baseline.len()==actual.len(),"snapshot query result count")?;count=actual.len();for(a,b)in baseline.iter().zip(&actual){check(a.path==b.path&&a.pdf==b.pdf,"snapshot result order")?;maximum_error=maximum_error.max((a.score-b.score).abs());}
        }
        check(maximum_error<1e-10,"snapshot scores remain exact")?;
        let mut published=lib.snapshot();published.generation=published.generation.wrapping_add(1);published.roots.clear();cache.publish(&published)?;
        check(cache.get()?.generation==published.generation&&cache.get()?.roots.is_empty()&&!first.roots.is_empty(),"new publication replaces query view while existing readers retain old vectors")?;
        timing=json!({"records":lib.roots.iter().map(|r|r.records.len()).sum::<usize>(),"startup_load_ms":startup_ms,"old_reload_and_query_ms":reload_ms,"loaded_snapshot_and_query_ms":cached_ms,"scored_from_stored_q8_vectors":reference.is_some(),"hits":count,"maximum_score_error":maximum_error});
    }
    Ok(json!({"passed":true,"prompt_math":prompts,"preview":{"small_width":small.width(),"small_height":small.height(),"large_source_exact":true,"cache_exact":true,"new_line_contrast":sharper,"previous_line_contrast":previous},"timing":timing,"live_model_started":false,"user_index_written":false}))
}
