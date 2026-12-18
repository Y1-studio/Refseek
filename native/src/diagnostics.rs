//! Opt-in manual, real-model exercise of the new snapshot format. Uses only
//! generated copies inside verification; never touches the production library.
use crate::{rpc::Api, store::Library, util::*};
use std::{
    collections::HashSet,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Generated three-page fixture: two different text topics and an image-only
/// page. Kept inside the diagnostic home; never added to the shared library.
pub fn pdf_fixture(home: &Path, assets: &Path) -> Res<std::path::PathBuf> {
    let source = home.join("verification/pdf-pages/source");
    std::fs::create_dir_all(&source).map_err(err)?;
    let path = source.join("page-search-reference.pdf");
    let jpeg = std::fs::read(assets.join("validation/b01-001.jpg")).map_err(err)?;
    let stream = |bytes: &[u8], extra: &str| {
        let mut out = format!("<< /Length {} {extra} >>\nstream\n",bytes.len()).into_bytes();
        out.extend_from_slice(bytes); out.extend_from_slice(b"\nendstream"); out
    };
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R >> >> /Contents 7 0 R >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R >> >> /Contents 8 0 R >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Dog 10 0 R >> >> /Contents 9 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream(b"0.1 0.3 0.5 rg BT /F1 30 Tf 60 715 Td (The Human Hand) Tj /F1 17 Tf 0 -52 Td (Anatomy of the wrist, palm and five fingers.) Tj 0 -32 Td (The thumb and fingers help us grasp objects.) Tj 0 -32 Td (Bones and joints support the human hand.) Tj ET", ""),
        stream(b"0.2 0.15 0.45 rg BT /F1 30 Tf 60 715 Td (Saturn and the Solar System) Tj /F1 17 Tf 0 -52 Td (Saturn is a gas giant planet with bright rings.) Tj 0 -32 Td (Astronomy studies planets, moons and stars.) Tj 0 -32 Td (Saturn orbits the Sun in our solar system.) Tj ET", ""),
        stream(b"q 492 0 0 492 60 150 cm /Dog Do Q", ""),
        stream(&jpeg,"/Type /XObject /Subtype /Image /Width 227 /Height 227 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"),
    ];
    let mut bytes = b"%PDF-1.4\n".to_vec(); let mut offsets = vec![0];
    for (i,object) in objects.iter().enumerate() {
        offsets.push(bytes.len()); bytes.extend_from_slice(format!("{} 0 obj\n",i+1).as_bytes());
        bytes.extend_from_slice(object); bytes.extend_from_slice(b"\nendobj\n");
    }
    let xref = bytes.len();
    bytes.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n",offsets.len()).as_bytes());
    for offset in offsets.iter().skip(1) { bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes()); }
    bytes.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",offsets.len()).as_bytes());
    std::fs::write(&path,bytes).map_err(err)?;
    canonical(&path)
}

pub fn pdf_render(home: &Path, assets: &Path) -> Res<serde_json::Value> {
    let pdf = pdf_fixture(home,assets)?;
    let base = home.join("verification/pdf-pages");
    let cancel = AtomicBool::new(false);
    let document = crate::pdf::Document::open(&pdf,&cancel)?;
    let pages = crate::pdf::text_pages(&pdf)?;
    let baseline = pdf_extract::extract_text_by_pages(&pdf).map_err(err)?;
    if pages != baseline { return Err("Ordinary PDF text changed from the existing extractor".into()); }
    if document.pages != 3 || pages.len()!=3 || !pages[2].trim().is_empty() { return Err("PDF fixture page mapping failed".into()); }
    for number in 1..=3 {
        std::fs::write(base.join(format!("page-{number}.png")),document.render(number,1400,&cancel)?).map_err(err)?;
    }
    drop(document);
    // Exercise native canonical paths that StorageFile cannot represent.
    let long = base.join("long-path-fixture").join("native-pdf-long-path-directory-01")
        .join("native-pdf-long-path-directory-02").join("native-pdf-long-path-directory-03")
        .join("native-pdf-long-path-directory-04").join("native-pdf-long-path-directory-05");
    std::fs::create_dir_all(&long).map_err(err)?;
    let unicode = long.join("Référence-שלום.pdf");
    std::fs::copy(&pdf,&unicode).map_err(err)?;
    let document = crate::pdf::Document::open(&unicode,&cancel)?;
    let normal = image::open(base.join("page-1.png")).map_err(err)?.to_rgba8();
    let through_long = image::load_from_memory(&document.render(1,1400,&cancel)?).map_err(err)?.to_rgba8();
    if normal!=through_long { return Err("Long-path PDF rendering differs".into()); }
    Ok(serde_json::json!({"passed":true,"pdf":pdf,"pages":3,"text_page_mapping":true,"image_only_page":true,"ordinary_text_unchanged":true,
        "long_unicode_path":unicode,"long_path_pixels_match":true}))
}

/// Opt-in compatibility check of a copied real book, without the live library.
pub fn pdf_file(home: &Path, input: &Path, api: Option<&Api>, assets: &Path,
    progress: &dyn Fn(String)) -> Res<serde_json::Value> {
    let before = file_hash(input)?;
    let base = home.join("verification/pdf-file");
    let source = base.join("source");
    std::fs::create_dir_all(&source).map_err(err)?;
    let copy = source.join(input.file_name().ok_or("Missing PDF name")?);
    std::fs::copy(input, &copy).map_err(err)?;
    let cancel = AtomicBool::new(false);
    let document = crate::pdf::Document::open(&copy, &cancel)?;
    let texts = document.text_pages(&copy,&cancel)?;
    if texts.len() != document.pages as usize { return Err("Real PDF text/page count mismatch".into()); }
    let samples = [1, (document.pages / 2).max(1), document.pages];
    for page in 1..=document.pages {
        // Indexing below renders every page with the real model. Only generate
        // preview/query samples here when that complete index check is requested.
        if api.is_some() && !samples.contains(&page){continue;}
        progress(format!("Compatibility render {page}/{}", document.pages));
        let png = document.render(page, 1024, &cancel)?;
        let image = image::load_from_memory(&png).map_err(err)?;
        if image.width() == 0 || image.height() == 0 { return Err("Empty page render".into()); }
        if samples.contains(&page) {
            std::fs::write(base.join(format!("page-{page}.png")), png).map_err(err)?;
        }
    }
    let count = document.pages;
    drop(document);
    let mut report = serde_json::json!({"passed":true,"source":display_path(input),"copy":display_path(&copy),
        "pages":count,"rendered_pages":count,"text_pages":texts.len(),"sample_pages":samples});
    if let Some(api) = api {
        let mut library = Library::open(&base.join("library"))?;
        let kinds = ["document".into()].into_iter().collect();
        let stats = library.index(&source,&kinds,api,&cancel,progress,&home.join("data"))?;
        let saved = Library::open(&library.dir)?;
        let records = saved.all();
        let visual = records.iter().filter(|r|r.pdf.as_ref().is_some_and(|p|p.visual)).count();
        if stats.failed != 0 || visual != count as usize { return Err("Real PDF indexing did not save every page".into()); }
        let mut engine = crate::search::Engine::new(assets,&home.join("data"))?;
        let query = crate::search::Query {image:Some(base.join(format!("page-{}.png",samples[1]))),..Default::default()};
        let hits = engine.search(api,&saved,&query,&cancel,progress)?;
        if hits.len() != count as usize || hits.first().and_then(|h|h.pdf.as_ref()).map(|p|p.page) != Some(samples[1]) {
            return Err("Real PDF image query did not find its physical page".into());
        }
        report["index"] = serde_json::to_value(stats).map_err(err)?;
        report["visual_records"] = serde_json::json!(visual);
        report["page_query_top_hit"] = serde_json::to_value(&hits[0]).map_err(err)?;
    }
    if before != file_hash(input)? || before != file_hash(&copy)? { return Err("PDF source hash changed".into()); }
    report["source_unchanged"] = serde_json::json!(true);
    Ok(report)
}

pub fn pdf_pages(home: &Path, assets: &Path, api: &Api, progress: &dyn Fn(String)) -> Res<serde_json::Value> {
    let rendering = pdf_render(home,assets)?;
    let pdf = pdf_fixture(home,assets)?;
    let source = pdf.parent().unwrap();
    let base = home.join("verification/pdf-pages");
    let cancel = AtomicBool::new(false);
    let mut library = Library::open(&base.join("library"))?;
    let kinds = ["document".into(),"text".into()].into_iter().collect();
    let first = library.index(source,&kinds,api,&cancel,progress,&home.join("data"))?;
    let saved = Library::open(&library.dir)?;
    if saved.all().len()!=5 || saved.all().iter().filter(|r|r.pdf.as_ref().is_some_and(|p|p.visual)).count()!=3 {
        return Err("PDF indexing did not save all text and visual pages".into());
    }
    let generation = library.generation;
    let cached = library.index(source,&kinds,api,&cancel,progress,&home.join("data"))?;
    if cached.embedded!=0 || cached.reused!=1 || generation!=library.generation { return Err("PDF no-op rescan changed the snapshot".into()); }
    let cancelled = AtomicBool::new(true);
    let stopped = library.index(source,&kinds,api,&cancelled,progress,&home.join("data"))?;
    if !stopped.cancelled || Library::open(&library.dir)?.generation != generation {
        return Err("Cancelled PDF rescan did not preserve the previous snapshot".into());
    }
    let mut engine = crate::search::Engine::new(assets,&home.join("data"))?;
    let mut rankings = serde_json::Map::new();
    for (name,text,expected) in [("hand","human hand wrist palm fingers",1),("saturn","Saturn planet rings astronomy solar system",2)] {
        let query = crate::search::Query {text:text.into(),..Default::default()};
        let hits = engine.search(api,&saved,&query,&cancel,progress)?;
        let unique = hits.iter().filter_map(|h|h.pdf.as_ref().map(|p|p.page)).collect::<HashSet<_>>();
        if hits.len()!=3 || unique.len()!=3 || hits.first().and_then(|h|h.pdf.as_ref()).map(|p|p.page)!=Some(expected) {
            return Err(format!("PDF {name} search did not return the expected page: {}",serde_json::to_string(&hits).map_err(err)?));
        }
        rankings.insert(name.into(),serde_json::to_value(hits).map_err(err)?);
    }
    let query = crate::search::Query {image:Some(assets.join("validation/b01-001.jpg")),..Default::default()};
    let visual = engine.search(api,&saved,&query,&cancel,progress)?;
    if visual.first().and_then(|h|h.pdf.as_ref()).map(|p|p.page)!=Some(3) { return Err("Image query did not find the scanned PDF page".into()); }
    rankings.insert("image_only_page".into(),serde_json::to_value(&visual).map_err(err)?);
    let mut legacy = Library::open(&base.join("legacy-library"))?;
    let mut legacy_records = saved.all().into_iter().filter(|r|r.pdf.as_ref().is_some_and(|p|!p.visual)).collect::<Vec<_>>();
    for (chunk,record) in legacy_records.iter_mut().enumerate() { record.pdf=None; record.chunk=chunk; }
    legacy.roots = vec![crate::store::Root {media:Default::default(),info:crate::store::RootInfo {path:canonical(&base)?,..Default::default()},records:legacy_records}];
    legacy.commit()?;
    let upgraded = legacy.index(source,&kinds,api,&cancel,progress,&home.join("data"))?;
    let upgraded_saved = Library::open(&legacy.dir)?.all();
    if upgraded.embedded!=1 || upgraded_saved.len()!=5 || upgraded_saved.iter().any(|r|r.pdf.is_none()) {
        return Err("Explicit update failed to upgrade a legacy PDF while splitting a parent root".into());
    }
    let mut smaller = Library::open_with_dimension(&base.join("library-256"),256)?;
    smaller.roots = saved.roots.clone();
    for root in &mut smaller.roots { root.info = crate::store::RootInfo {path:root.info.path.clone(),..Default::default()}; }
    smaller.commit()?;
    let smaller = Library::open(&smaller.dir)?;
    let focused = crate::search::Query {aspect:"style".into(),..query.clone()};
    let style = engine.search(api,&smaller,&focused,&cancel,progress)?;
    if style.len()!=3 || style.iter().any(|h|!h.pdf.as_ref().is_some_and(|p|p.visual)) { return Err("Smaller-index PDF style cache check failed".into()); }
    let original = std::fs::read(&pdf).map_err(err)?;
    std::fs::write(&pdf,b"%PDF-1.4\nmalformed PDF for preservation diagnostic").map_err(err)?;
    std::fs::write(source.join("z-after.txt"),"The human hand has fingers and a palm.").map_err(err)?;
    let failed = library.index(source,&kinds,api,&cancel,progress,&home.join("data"))?;
    let retained = Library::open(&library.dir)?.all().iter().filter(|r|r.path==pdf).cloned().collect::<Vec<_>>();
    if failed.failed!=1 || failed.embedded!=1 || retained.len()!=5 || retained.iter().zip(saved.all()).any(|(a,b)|a.hash!=b.hash || a.pdf!=b.pdf || a.vector!=b.vector) {
        return Err("Failed PDF update did not preserve every previous page vector and continue".into());
    }
    std::fs::write(&pdf,original).map_err(err)?;
    Ok(serde_json::json!({"passed":true,"pdf":pdf,"rendering":rendering,"first_index":first,"cached_rescan":cached,
        "rankings":rankings,"scanned_page_search":true,"legacy_pdf_upgraded":true,"mrl_256_trained_style":style,
        "failure_preserved_all_pages":true,"scan_continued_after_failure":true,"failed_update":failed,
        "cancelled_rescan_preserved_snapshot":true,
        "note":"Generated isolated PDF; real Q8 text/image inference, native page renders, saved/reloaded snapshots."}))
}

/// Manual real-model regression using a copy of a PDF that previously panicked.
/// The user's PDF and production library are read-only inputs.
pub fn pdf_recovery(home:&Path, input:&Path, api:&Api, progress:&dyn Fn(String)) -> Res<serde_json::Value> {
    use crate::store::{Record,Root,RootInfo};
    let base=home.join("verification").join(format!("pdf-recovery-{}",stamp()));
    let source=base.join("source");
    std::fs::create_dir_all(&source).map_err(err)?;
    let source=canonical(&source)?;
    let bad=source.join("a-previously-crashing.pdf");
    std::fs::copy(input,&bad).map_err(err)?;
    let after=source.join("z-after.txt");
    std::fs::write(&after,"A drawing of a person, anatomy and figure drawing reference.").map_err(err)?;
    let mut lib=Library::open(&base.join("library"))?;
    let mut vector=vec![0.;768];vector[0]=1.;
    let old=Record {video_ms:None, path:bad.clone(),hash:hash(b"previous saved version"),size:1,modified:0,
        kind:"document".into(),snippet:"Previous saved PDF record".into(),chunk:0,pdf:None,
        vector:vector.into(),search_vector:Default::default()};
    lib.roots=vec![Root {media:Default::default(),info:RootInfo {path:source.clone(),..Default::default()},records:vec![old.clone()]}];
    lib.commit()?;
    let stats=lib.update_live(&source,&["document".into(),"text".into()].into_iter().collect(),api,
        &AtomicBool::new(false),progress,&home.join("data"),&|_|{},&|_|{})?;
    let saved=Library::open(&lib.dir)?.all();
    let retained=saved.iter().any(|r|r.path==bad && r.hash==old.hash && r.snippet==old.snippet && r.vector==old.vector);
    let continued=saved.iter().any(|r|r.path==after && r.kind=="text");
    let recovered_pages=saved.iter().filter(|r|r.path==bad && r.pdf.as_ref().is_some_and(|p|p.visual)).count();
    let recovered=stats.failed==0 && stats.embedded==2 && recovered_pages>0
        && recovered_pages==crate::pdf::Document::open(&bad,&AtomicBool::new(false))?.pages as usize;
    let preserved=stats.failed==1 && stats.embedded==1 && retained
        && stats.warnings.iter().any(|s|s.contains("PDF reader failed"));
    let passed=stats.processed==2 && !stats.cancelled && stats.error.is_none() && continued && (recovered||preserved);
    if !passed {return Err(format!("PDF recovery verification failed: retained={retained}, continued={continued}, stats={}",
        serde_json::to_string(&stats).map_err(err)?));}
    Ok(serde_json::json!({"passed":passed,"previous_vectors_retained":retained,"recovered":recovered,"recovered_pages":recovered_pages,"indexed_file_after_bad_pdf":continued,
        "copied_source":bad,"stats":stats,"note":"Real text inference; generated index and copied PDF only."}))
}
/// Full-frame fixtures for a manual real-model reproduction of WebP inputs.
pub fn image_inputs(home: &Path, assets: &Path) -> Res<Vec<std::path::PathBuf>> {
    let dir = home.join("verification/image-inputs");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let image = crate::rpc::decoded(&assets.join("validation/b01-001.jpg"))?
        .resize(512, 512, image::imageops::FilterType::Lanczos3);
    let webp = dir.join("small.webp");
    image.save_with_format(&webp, image::ImageFormat::WebP).map_err(err)?;
    let disguised = dir.join("webp-with-jpeg-extension.jpg");
    std::fs::copy(&webp, &disguised).map_err(err)?;
    let alpha = image::RgbaImage::from_fn(190, 270, |x, y| image::Rgba([
        (x % 256) as u8, (y % 256) as u8, ((x+y) % 256) as u8, (x % 256) as u8,
    ]));
    let transparent = dir.join("transparent.webp");
    alpha.save_with_format(&transparent, image::ImageFormat::WebP).map_err(err)?;
    Ok(vec![webp, disguised, transparent])
}
pub fn image_transport(
    home: &Path, assets: &Path, api: &Api,
    engine: &mut crate::search::Engine, gallery: &Library,
    progress: &dyn Fn(String),
) -> Res<serde_json::Value> {
    let files = image_inputs(home, assets)?;
    let cancel = AtomicBool::new(false);
    let mut cases = vec![];
    for path in &files {
        let (mime, bytes) = crate::rpc::prepared(path)?;
        let source = crate::rpc::decoded(path)?;
        let transport = image::load_from_memory(&bytes).map_err(err)?;
        let lossless = source.to_rgba8() == transport.to_rgba8();
        if mime != "image/png" || !lossless {
            return Err("Small WebP input did not preserve the full decoded frame".into());
        }
        let vector = api.image(path)?;
        if !valid(&vector) { return Err("Image input returned an invalid vector".into()); }
        let query = crate::search::Query {
            image: Some(path.clone()), ignore_image: Some(files[1].clone()),
            aspect: "style".into(), ..Default::default()
        };
        let hits = engine.search(api, gallery, &query, &cancel, progress)?;
        if hits.is_empty() { return Err("Unindexed WebP reference returned no results".into()); }
        cases.push(serde_json::json!({"source":display_path(path),"sent_mime":mime,
            "lossless_pixels":lossless,"dimensions":[transport.width(),transport.height()],
            "embedding_dimensions":vector.len(),"uncached_reference_and_negative_search_hits":hits.len()}));
    }
    // JPEG and PNG transport must remain byte-for-byte unchanged.
    let jpeg = assets.join("validation/b01-001.jpg");
    let source = crate::rpc::decoded(&jpeg)?.resize(512, 512, image::imageops::FilterType::Lanczos3);
    let png = home.join("verification/image-inputs/unchanged.png");
    source.save(&png).map_err(err)?;
    let unchanged_png = crate::rpc::prepared(&png)?.1 == std::fs::read(&png).map_err(err)?;
    let unchanged_jpeg = crate::rpc::prepared(&jpeg)?.1 == std::fs::read(&jpeg).map_err(err)?;
    let mut indexed = Library::open(&home.join("verification/image-input-library"))?;
    let kinds = ["image".into()].into_iter().collect();
    let stats = indexed.index(&home.join("verification/image-inputs"), &kinds, api, &cancel, progress, &home.join("data"))?;
    if stats.failed != 0 || !unchanged_jpeg || !unchanged_png {
        return Err("Image preparation/indexing verification failed".into());
    }
    Ok(serde_json::json!({"cases":cases,"jpeg_unchanged":unchanged_jpeg,"png_unchanged":unchanged_png,
        "index":stats,"display_drive":display_path(Path::new(r"\\?\C:\Example")),
        "display_unc":display_path(Path::new(r"\\?\UNC\server\share\folder"))}))
}
pub fn storage(
    home: &Path,
    assets: &Path,
    api: &Api,
    progress: &dyn Fn(String),
) -> Res<serde_json::Value> {
    let dir = home.join("verification/storage").join(stamp().to_string());
    let a = dir.join("source/a");
    let b = dir.join("source/b");
    let sub = a.join("nested");
    for p in [&a, &b, &sub] {
        std::fs::create_dir_all(p).map_err(err)?;
    }
    std::fs::copy(assets.join("validation/b01-001.jpg"), a.join("one.jpg")).map_err(err)?;
    std::fs::copy(assets.join("validation/b01-014.jpg"), sub.join("two.jpg")).map_err(err)?;
    // Same image, another root: should reuse an existing content-addressed vector.
    std::fs::copy(assets.join("validation/b01-001.jpg"), b.join("copy.jpg")).map_err(err)?;
    std::fs::write(
        a.join("notes.txt"),
        "A native Rust semantic folder search. This document describes a dog in a garden.",
    )
    .map_err(err)?;
    let mut lib = Library::open(&dir.join("library"))?;
    let kinds: HashSet<String> = ["image", "text"].into_iter().map(String::from).collect();
    let cancel = AtomicBool::new(false);
    let excluded = home.join("data");
    let first = lib.index(&a, &kinds, api, &cancel, progress, &excluded)?;
    let one_snapshot = lib.infos()[0].snapshot.clone();
    let rescan = lib.index(&a, &kinds, api, &cancel, progress, &excluded)?;
    if rescan.embedded != 0 || rescan.reused != 3 || lib.infos()[0].snapshot != one_snapshot {
        return Err("Unchanged root did not retain its immutable snapshot".into());
    }
    let cross = lib.index(&b, &kinds, api, &cancel, progress, &excluded)?;
    if cross.embedded != 0 || cross.reused != 1 {
        return Err("Cross-folder content cache reuse failed".into());
    }
    let split = lib.index(&sub, &kinds, api, &cancel, progress, &excluded)?;
    if lib.all().len() != 4
        || lib.roots.iter().any(|r| {
            r.records
                .iter()
                .any(|v| under(&v.path, &sub) && key(&r.info.path) != key(&sub))
        })
    {
        return Err("Nested-root ownership or record count failed".into());
    }
    let previous = lib
        .all()
        .iter()
        .find(|r| r.path.file_name().unwrap_or_default() == "one.jpg")
        .unwrap()
        .clone();
    std::fs::write(a.join("one.jpg"), b"incomplete image download").map_err(err)?;
    let failed = lib.index(&a, &kinds, api, &cancel, progress, &excluded)?;
    let retained = lib
        .all()
        .iter()
        .any(|r| r.path == previous.path && r.hash == previous.hash && r.vector == previous.vector);
    if failed.failed != 1 || !retained {
        return Err("Failed replacement discarded previous vectors".into());
    }
    cancel.store(true, Ordering::Relaxed);
    let cancelled = lib.index(&a, &kinds, api, &cancel, progress, &excluded)?;
    let reload = Library::open(&dir.join("library"))?;
    if !cancelled.cancelled || reload.all().len() != 4 {
        return Err("Cancelled scan lost records".into());
    }
    let cleanup = snapshot_retention(lib)?;
    Ok(
        serde_json::json!({"initial":first,"unchanged_rescan":rescan,"cross_folder_reuse":cross,"nested_root_split":split,"failed_replacement":failed,"previous_vector_preserved":retained,"cancelled_scan":cancelled,"reload_records":reload.all().len(),"roots":reload.infos(),"cleanup":cleanup,"passed":true}),
    )
}

fn snapshot_retention(mut lib: Library) -> Res<serde_json::Value> {
    use crate::store::cleanup_snapshots;
    let active = lib.dir.join("catalog.json");
    let previous = lib.dir.join("catalog.previous.json");
    let mut changed = Vec::new();
    for i in 0..4 {
        lib.roots[0].records[0].snippet = format!("checkpoint {i}");
        lib.commit()?;
        changed.push(lib.roots[0].info.snapshot.clone());
    }
    if changed[..2].iter().any(|p| lib.dir.join(p).exists())
        || changed[2..].iter().any(|p| !lib.dir.join(p).is_dir()) {
        return Err("Checkpoint retention did not keep exactly the two referenced generations".into());
    }
    let a = std::fs::read(&active).map_err(err)?;
    let b = std::fs::read(&previous).map_err(err)?;
    lib.commit()?;
    if std::fs::read(&previous).map_err(err)? != b || std::fs::read(&active).map_err(err)? != a {
        return Err("Unchanged commit rotated the catalogs".into());
    }
    let shard = lib.dir.join(&changed[3]).parent().unwrap().to_owned();
    let old = shard.join(stamp().to_string());
    std::fs::create_dir(&old).map_err(err)?;
    let bytes = std::fs::copy(lib.dir.join(&changed[3]).join("vectors.f32"), old.join("vectors.f32")).map_err(err)?;
    let unknown = shard.join("0");
    std::fs::create_dir(&unknown).map_err(err)?;
    std::fs::write(unknown.join("keep.txt"), "not a Refseek snapshot").map_err(err)?;
    let preview = cleanup_snapshots(&lib.dir, true)?;
    if preview.candidates != 1 || preview.candidate_bytes != bytes || !old.is_dir() {
        return Err("Cleanup preview did not identify exactly the old snapshot".into());
    }
    atomic(&previous, b"invalid catalog")?;
    let refused = cleanup_snapshots(&lib.dir, false).is_err() && old.is_dir();
    atomic(&previous, &b)?;
    if !refused { return Err("Cleanup did not fail closed on an invalid recovery catalog".into()); }
    let result = cleanup_snapshots(&lib.dir, false)?;
    if result.removed != 1 || result.freed_bytes != bytes || old.exists() || !unknown.join("keep.txt").is_file()
        || std::fs::read(&active).map_err(err)? != a || std::fs::read(&previous).map_err(err)? != b
        || Library::open(&lib.dir)?.all().len() != 4 {
        return Err("Cleanup did not preserve the active/recovery data and unrelated files".into());
    }
    Ok(serde_json::json!({"automatic_retention":true,"unchanged_commit_preserved_recovery":true,
        "invalid_recovery_refused":true,"preview":preview,"cleanup":result}))
}
