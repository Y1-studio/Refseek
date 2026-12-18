use crate::{
    rpc::Api,
    store::{Library, Record},
    style::Styles,
    useless_pages::MarkSet,
    util::*,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}},
};
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    pub composition: Option<Composition>,
    pub name_query: Option<String>,
    pub show_spicy: bool,
    pub show_degenerate: bool,
    pub pdf_picker: bool,
    pub scope_union: bool,
    pub included_pdfs: Vec<PathBuf>,
    pub excluded_pdfs: Vec<PathBuf>,
    pub ignore_useless_pages: bool,
    #[serde(skip)] pub(crate) useless_marks: Option<Arc<MarkSet>>,
    #[serde(skip)] pub hidden_roots: Vec<PathBuf>,
    pub text: String,
    pub image: Option<PathBuf>,
    pub ignore_image: Option<PathBuf>,
    pub negative: String,
    pub aspect: String,
    pub method: String,
    pub strength: f64,
    pub image_weight: f64,
    pub negative_weight: f64,
    pub ignore_weight: f64,
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub excluded_roots: Vec<PathBuf>,
    #[serde(default)]
    pub only_folder: Option<PathBuf>,
    pub kinds: HashSet<String>,
    pub combine_max: bool,
    #[serde(skip)]
    pub permission_roots: Option<Vec<PathBuf>>,
    #[serde(skip)] pub analysis_scope:Option<PathBuf>,
}
impl Default for Query {
    fn default() -> Self {
        Self {
            composition: None,
            name_query: None,show_spicy:false,show_degenerate:false,hidden_roots:vec![],
            pdf_picker:false,scope_union:false,included_pdfs:vec![],excluded_pdfs:vec![],
            ignore_useless_pages: true, useless_marks: None,
            text: String::new(),
            image: None,
            ignore_image: None,
            negative: String::new(),
            aspect: "similarity".into(),
            method: "contrastive".into(),
            strength: 1.,
            image_weight: 0.5,
            negative_weight: 0.5,
            ignore_weight: 1.,
            roots: vec![],
            excluded_roots: vec![],
            only_folder: None,
            kinds: ["image", "document", "audio", "video"]
                .into_iter()
                .map(String::from)
                .collect(),
            combine_max: false,
            permission_roots: None,analysis_scope:None,
        }
    }
}
pub(crate) struct PdfScope {
    include: HashSet<String>,
    skip: HashSet<String>,
}

impl PdfScope {
    pub(crate) fn allows(&self, path: &Path, is_pdf: bool) -> bool {
        if !is_pdf { return self.include.is_empty(); }
        if self.include.is_empty() && self.skip.is_empty() { return true; }
        let path = crate::server_paths::identity(path);
        !self.skip.contains(&path) && (self.include.is_empty() || self.include.contains(&path))
    }
}

impl Query {
    fn active_useless_marks(&self) -> Option<&MarkSet> {
        self.useless_marks.as_deref().filter(|marks| self.ignore_useless_pages && !marks.is_empty())
    }

    pub(crate) fn useless_revision(&self) -> Option<&str> {
        self.active_useless_marks().map(MarkSet::revision)
    }

    pub(crate) fn includes_record(&self, record: &Record) -> bool {
        self.active_useless_marks().is_none_or(|marks| {
            !marks.contains(&record.path, record.pdf.as_ref().map(|pdf| pdf.page), &record.hash)
        })
    }

    pub(crate) fn pdf_scope(&self) -> PdfScope {
        let identities = |paths: &[PathBuf]| paths.iter().map(|path| crate::server_paths::identity(path)).collect();
        PdfScope { include: identities(&self.included_pdfs), skip: identities(&self.excluded_pdfs) }
    }

    pub fn content_level(&self) -> crate::folder_labels::ContentLevel {
        crate::folder_labels::ContentLevel::from_preferences(self.show_spicy, self.show_degenerate)
    }

    pub fn set_content_level(&mut self, level: crate::folder_labels::ContentLevel) {
        self.show_spicy = level >= crate::folder_labels::ContentLevel::Spicy;
        self.show_degenerate = level >= crate::folder_labels::ContentLevel::Degenerate;
    }

    pub fn allows_kind(&self, kind: &str, path: &Path) -> bool {
        self.kinds.contains(kind) || (kind == "image" && self.kinds.contains(
            if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gif")) { "gif" } else { "still" }
        ))
    }
    fn allows_scope_path(&self, path: &Path) -> bool {
        !self.hidden_roots.iter().any(|root| under(path, root))
            && self.analysis_scope.as_ref().is_none_or(|base| under(path, base))
    }
    pub fn allows_path(&self, path: &Path) -> bool {
        if !self.allows_scope_path(path){return false;}
        if self.only_folder.as_ref().is_some_and(|folder| {
            path.parent().is_none_or(|parent| key(parent) != key(folder))
        }) {
            return false;
        }
        let included = self.roots.iter().filter(|r| under(path, r)).map(|r| key(r).len()).max();
        let excluded = self.excluded_roots.iter().filter(|r| under(path, r)).map(|r| key(r).len()).max();
        match (included, excluded) {
            (Some(a), Some(b)) => a > b,
            (None, Some(_)) => false,
            (Some(_), None) => true,
            (None, None) => self.roots.is_empty(),
        }
    }
    pub(crate) fn allows_search_scope(&self, path: &Path, is_pdf: bool, pdf: &PdfScope) -> bool {
        if !self.scope_union {
            return self.allows_path(path) && pdf.allows(path, is_pdf);
        }
        if !self.allows_scope_path(path) {
            return false;
        }
        let exact = if is_pdf && (!pdf.include.is_empty() || !pdf.skip.is_empty()) {
            let identity = crate::server_paths::identity(path);
            if pdf.skip.contains(&identity) { return false; }
            pdf.include.contains(&identity).then(|| key(path).len())
        } else { None };
        let direct = self.only_folder.as_ref().filter(|folder|
            path.parent().is_some_and(|parent| key(parent) == key(folder)))
            .map(|folder| key(folder).len());
        let included = self.roots.iter().filter(|root| under(path, root))
            .map(|root| key(root).len()).chain(exact).chain(direct).max();
        let excluded = self.excluded_roots.iter().filter(|root| under(path, root))
            .map(|root| key(root).len()).max();
        match (included, excluded) {
            (Some(inside), Some(outside)) => inside > outside,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => self.roots.is_empty() && self.only_folder.is_none() && pdf.include.is_empty(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TextCue { pub text:String, pub weight:f64 }
impl Default for TextCue {fn default()->Self{Self{text:String::new(),weight:1.}}}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageCue {pub path:Option<PathBuf>,pub base64:Option<String>,pub weight:f64,pub aspect:String,pub method:String}
impl Default for ImageCue {fn default()->Self{Self{path:None,base64:None,weight:1.,aspect:"similarity".into(),method:"contrastive".into()}}}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Composition {pub want_strength:f64,pub wants:Vec<TextCue>,pub removes:Vec<TextCue>,pub positive:Vec<ImageCue>,pub negative:Vec<ImageCue>,pub positive_strength:f64,pub negative_strength:f64,pub negative_text_strength:f64}
impl Default for Composition {fn default()->Self{Self{want_strength:1.,wants:vec![],removes:vec![],positive:vec![],negative:vec![],positive_strength:1.,negative_strength:1.,negative_text_strength:0.5}}}
impl Composition {
    pub fn validate(&self)->Res<()> {
        let gain=|v:f64|v.is_finite()&&(0.0..=2.0).contains(&v);
        if self.wants.len()>20||self.removes.len()>20||self.positive.len()>12||self.negative.len()>12
            || ![self.want_strength,self.positive_strength,self.negative_strength,self.negative_text_strength].into_iter().all(gain)
            || self.wants.iter().chain(&self.removes).any(|v|v.text.len()>16384||!gain(v.weight))
            || self.positive.iter().chain(&self.negative).any(|v|!gain(v.weight)||v.path.is_some()==v.base64.is_some()
                ||v.base64.as_ref().is_some_and(|s|s.len()>36*1024*1024)
                ||! ["similarity","subject","style","pose","viewpoint","composition","color","lighting"].contains(&v.aspect.as_str())
                ||! ["baseline","current","contrastive"].contains(&v.method.as_str())) {
            return Err("Invalid weighted search controls or reference limits".into());
        }Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Hit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<serde_json::Value>,
    pub path: PathBuf,
    pub kind: String,
    pub snippet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf: Option<crate::pdf::Location>,
    pub score: f64,
    pub positive: f64,
    pub penalty: f64,
}
#[derive(Deserialize)]
struct Group {
    context_count: usize,
    prompts: Vec<String>,
}
pub struct Engine {
    pub styles: Styles,
    assets: PathBuf,
    data: PathBuf,
    bases: HashMap<String, Vec<Vec<f64>>>,
    text_cache: HashMap<String, Vec<f64>>,
    gallery: HashMap<String, (u128, Vec<Vec<f64>>)>,
    gallery_useless_revision: Option<String>,
    pub style_compatible: bool,
}
fn mean(v: &[Vec<f64>]) -> Vec<f64> {
    let mut out = vec![0.; v.first().map(Vec::len).unwrap_or(768)];
    for x in v {
        for (i, y) in x.iter().enumerate() {
            out[i] += y / v.len() as f64;
        }
    }
    out
}
fn channel(v: &[f64], basis: &[Vec<f64>], residual: bool) -> Vec<f64> {
    let coords = basis.iter().map(|a| dot(v, a)).collect::<Vec<_>>();
    if residual {
        let mut r = v.to_vec();
        for (a, c) in basis.iter().zip(coords) {
            for (i, y) in a.iter().enumerate() {
                r[i] -= c * y;
            }
        }
        unit(&r)
    } else {
        unit(&coords)
    }
}

fn candidate_records<'a>(lib: &'a Library, q: &Query, cancel: &AtomicBool) -> Res<Vec<&'a Record>> {
    if lib.roots.iter().all(|root| root.records.is_empty()) {
        return Err("The native library is empty. Add a folder in Library & indexing.".into());
    }
    // Leave excluded pages out of gallery vectors and aspect projections by
    // applying the shared marks before collecting candidates for either scorer.
    let mut records = Vec::new();
    for (index, record) in lib.roots.iter().flat_map(|root| &root.records).enumerate() {
        if index % 500 == 0 && cancel.load(Ordering::Relaxed) { return Err("Search cancelled".into()); }
        if q.includes_record(record) { records.push(record); }
    }
    Ok(records)
}

fn cached_reference<'a>(lib: &'a Library, hash: &str) -> Option<&'a Record> {
    // Explicit references are available even when excluded as search candidates.
    lib.roots.iter().flat_map(|root| &root.records).find(|r| r.kind == "image" && r.hash == hash)
}

#[cfg(feature = "dev-index-reader")]
fn manual_useless_marks(engine: &mut Engine, lib: &mut Library, style: &Query) -> Res<serde_json::Value> {
    let root = &mut lib.roots[0];
    let image = root.records[1].path.clone();
    let image_hash = root.records[1].hash.clone();
    let newer_image = root.records[2].path.clone();
    let book = root.info.path.join("reviewed-pages.pdf");
    let book_hash = "same hash across PDF page and text records";
    for (page, visual) in [(1, true), (1, false), (2, true)] {
        let mut record = root.records[1 + page as usize].clone();
        record.path = book.clone();
        record.hash = book_hash.into();
        record.kind = "document".into();
        record.pdf = Some(crate::pdf::Location { page, pages: 2, visual });
        root.records.push(record);
    }
    lib.generation = lib.generation.wrapping_add(1);
    let marks = crate::useless_pages::fixture_marks(&[
        (&image, None, &image_hash),
        (&newer_image, None, "superseded image content"),
        (&root.info.path.join("REVIEWED-PAGES.PDF"), Some(1), book_hash),
    ]);
    let page = |hit: &Hit| hit.pdf.as_ref().map(|pdf| pdf.page);
    let marked = |hit: &Hit| hit.path == image || hit.path == book && page(hit) == Some(1);
    let api = Api { port: 0 };
    let cancel = AtomicBool::new(false);
    let rank = |engine: &mut Engine, query: &Query| engine.search(&api, lib, query, &cancel, &|_| {});

    let mut query = Query { text: "left".into(), useless_marks: Some(marks.clone()), ..Default::default() };
    let filtered = rank(engine, &query)?;
    if filtered.iter().any(marked) || !filtered.iter().any(|hit| hit.path == newer_image)
        || !filtered.iter().any(|hit| hit.path == book && page(hit) == Some(2))
    {
        return Err("Search did not filter by exact file version and page".into());
    }
    query.ignore_useless_pages = false;
    let shown = rank(engine, &query)?;
    if shown.iter().filter(|hit| marked(hit)).count() != 2 {
        return Err("Turning off Ignore useless pages did not restore marked items".into());
    }
    query.name_query = Some("reviewed-pages".into());
    query.pdf_picker = true;
    if name_lookup(lib, &query, &cancel)?.first().and_then(page) != Some(1) {
        return Err("PDF name lookup did not restore the marked first page".into());
    }
    query.ignore_useless_pages = true;
    if name_lookup(lib, &query, &cancel)?.first().and_then(page) != Some(2) {
        return Err("PDF name lookup selected a marked page".into());
    }

    let mut focused = style.clone();
    focused.useless_marks = Some(marks);
    focused.ignore_useless_pages = false;
    let baseline = rank(engine, &focused)?;
    let tag = format!("style:contrastive:{}", lib.dimension);
    let features = engine.gallery[&tag].1.len();
    focused.ignore_useless_pages = true;
    let filtered = rank(engine, &focused)?;
    let expected = baseline.iter().filter(|hit| !marked(hit)).collect::<Vec<_>>();
    if filtered.len() != expected.len() || engine.gallery[&tag].1.len() + 3 != features
        || filtered.iter().zip(&expected).any(|(a, b)| a.path != b.path || a.pdf != b.pdf || (a.score - b.score).abs() > 1e-10)
    {
        return Err("Marked candidates overlapped aspect features or changed remaining scores".into());
    }
    focused.ignore_useless_pages = false;
    let restored = rank(engine, &focused)?;
    if restored.len() != baseline.len() || engine.gallery[&tag].1.len() != features
        || restored.iter().zip(&baseline).any(|(a, b)| a.path != b.path || a.pdf != b.pdf || (a.score - b.score).abs() > 1e-10)
    {
        return Err("Restoring marked candidates reused an incompatible aspect cache".into());
    }
    Ok(serde_json::json!({"exact_hash_and_page":true,"legacy_search":true,"name_lookup":true,
        "composed_aspect_search":true,"omitted_candidate_vectors":3,"opt_out_restored_results":true}))
}
/// Explicit manual fixture for the requested OR behavior and literal gains.
pub fn manual_prompt_math(assets:&Path,home:&Path)->Res<serde_json::Value>{
    use crate::store::{Root,RootInfo};
    let mut reports=Vec::new();
    for dimension in [128,768]{
        let mut engine=Engine::new(assets,&home.join("data"))?;
        let axis=|x:f64,y:f64|{let mut v=vec![0.;768];v[0]=x;v[1]=y;unit(&v)};
        for(name,x,y)in[("left",1.,0.),("right",0.,1.),("reverse",-1.,0.)]{engine.text_cache.insert(name.into(),axis(x,y));}
        let mut lib=Library::open_with_dimension(&home.join(format!("prompts-{dimension}")),dimension)?;lib.generation=17;
        let records=[("x",1.,0.),("y",0.,1.),("reverse-x",-1.,0.),("reverse-y",0.,-1.),("mixed",1.,1.)].iter().map(|(name,x,y)|{let v=axis(*x,*y);Record{video_ms:None, path:home.join(format!("{name}.png")),hash:name.to_string(),kind:"image".into(),size:1,modified:0,snippet:String::new(),chunk:0,pdf:None,search_vector:if dimension==768{v.clone()}else{mrl(&v,dimension)}.into(),vector:v.into()}}).collect();
        lib.roots.push(Root{media:Default::default(),info:RootInfo{path:home.into(),..Default::default()},records});
        let api=Api{port:0};let cancel=AtomicBool::new(false);
        let legacy=Query{text:"left\nright".into(),combine_max:true,..Default::default()};
        let composed=Query{text:"left".into(),combine_max:true,composition:Some(Composition{wants:vec![TextCue{text:"right".into(),weight:1.}],..Default::default()}),..Default::default()};
        let expected=engine.search(&api,&lib,&legacy,&cancel,&|_|{})?;let actual=engine.search(&api,&lib,&composed,&cancel,&|_|{})?;
        let error=expected.iter().map(|a|actual.iter().find(|b|b.path==a.path).map(|b|(a.score-b.score).abs()).unwrap_or(f64::INFINITY)).fold(0.,f64::max);
        if error>1e-10{return Err("Want alternatives diverge from prefork Match any".into());}
        let opposed=Query{text:"left".into(),combine_max:true,composition:Some(Composition{wants:vec![TextCue{text:"reverse".into(),weight:1.}],..Default::default()}),..Default::default()};
        let opposed=engine.search(&api,&lib,&opposed,&cancel,&|_|{})?;
        let zero=Query{text:"right".into(),combine_max:true,composition:Some(Composition{wants:vec![TextCue{text:"left".into(),weight:0.}],..Default::default()}),..Default::default()};
        let zero=engine.search(&api,&lib,&zero,&cancel,&|_|{})?;
        if zero.iter().find(|h|h.path.file_stem().unwrap()=="reverse-y").unwrap().score!= -1.{return Err("A zero-gain alternative changed an active score".into());}
        let half=Query{combine_max:true,composition:Some(Composition{wants:vec![TextCue{text:"left".into(),weight:0.5}],..Default::default()}),..Default::default()};
        let half=engine.search(&api,&lib,&half,&cancel,&|_|{})?;
        if (half.iter().find(|h|h.path.file_stem().unwrap()=="x").unwrap().score-0.5).abs()>1e-10{return Err("Want percentage lost literal effect".into());}
        let reference=assets.join("validation/b01-001.jpg");lib.roots[0].records[0].path=reference.clone();lib.roots[0].records[0].hash=file_hash(&reference)?;
        for i in 0..3{engine.gallery.insert(format!("unused-{i}"),(lib.generation,vec![]));}
        let style=Query{composition:Some(Composition{positive:vec![ImageCue{path:Some(reference),aspect:"style".into(),method:"contrastive".into(),..Default::default()}],..Default::default()}),..Default::default()};
        let cold=engine.search(&api,&lib,&style,&cancel,&|_|{})?;if !engine.gallery.contains_key(&format!("style:contrastive:{dimension}")){return Err("Fourth aspect bypassed the batch feature cache".into());}let warm=engine.search(&api,&lib,&style,&cancel,&|_|{})?;if cold.len()!=warm.len()||cold.iter().zip(&warm).any(|(a,b)|a.path!=b.path||(a.score-b.score).abs()>1e-10){return Err("Feature cache eviction changed scores".into());}
        let report = serde_json::json!({"dimension":dimension,"legacy_any_error":error,"fourth_aspect_cached_without_score_change":true,"opposed_alternatives":opposed,"zero_weight_alternative":zero,"half_weight_alternative":half});
        #[cfg(feature = "dev-index-reader")]
        let report = {
            let mut report = report;
            report["useless_pages"] = manual_useless_marks(&mut engine, &mut lib, &style)?;
            report
        };
        reports.push(report);
    }
    Ok(serde_json::json!({"passed":true,"cases":reports}))
}
// The v3 composer uses the unweighted retained inputs for normalization, then
// applies literal gains. Renormalizing the gained vector would erase a lone
// cue's percentage. Negatives are independent scalar penalties, not vectors
// subtracted before normalization. Legacy requests keep the original path.
impl Engine {
    fn cue_image(&self,api:&Api,cue:&ImageCue,lib:&Library,cancel:&AtomicBool)->Res<(Vec<f64>,String)> {
        if let Some(path)=&cue.path{return self.image(api,path,lib);}
        use base64::Engine as _;
        let bytes=base64::engine::general_purpose::STANDARD.decode(cue.base64.as_deref().ok_or("Missing reference image")?).map_err(err)?;
        if bytes.is_empty()||bytes.len()>25*1024*1024{return Err("Reference image exceeds 25 MiB".into());}
        let h=hash(&bytes);if let Some(record)=cached_reference(lib, &h){return Ok((unit(&record.vector),h));}
        let(mime,prepared)=crate::rpc::prepared_bytes(&bytes)?;Ok((api.prepared_image_cancellable(&mime,&prepared,cancel)?,h))
    }
    fn search_composed(&mut self,api:&Api,lib:&Library,q:&Query,c:&Composition,cancel:&AtomicBool,progress:&dyn Fn(String),dedup_copies:bool)->Res<Vec<Hit>> {
        c.validate()?;if !q.negative_weight.is_finite()||!(0.0..=2.0).contains(&q.negative_weight){return Err("Invalid negative strength".into());}if !q.image_weight.is_finite()||!(0.0..=1.0).contains(&q.image_weight)||!q.strength.is_finite()||!(0.0..=1.0).contains(&q.strength){return Err("Invalid reference balance or aspect strength".into());}
        self.gallery.retain(|_,(generation,_)|*generation==lib.generation);
        let records = candidate_records(lib, q, cancel)?;
        if records.is_empty() { return Ok(vec![]); }
        let d=lib.dimension;let resize=|v:Vec<f64>|if d==768{v}else{mrl(&v,d)};
        let mut text_items=Vec::new();if !q.text.trim().is_empty(){text_items.push(TextCue{text:q.text.trim().into(),weight:1.});}if c.want_strength > 0. {
            text_items.extend(c.wants.iter().filter(|v| !v.text.trim().is_empty()).map(|cue| TextCue {
                text: cue.text.clone(), weight: cue.weight * c.want_strength,
            }));
        }
        let mut texts=Vec::new();for item in &text_items {if cancel.load(Ordering::Relaxed){return Err("Search cancelled".into());}texts.push(resize(self.text(api,item.text.trim())?));}
        let alternative=q.combine_max&&c.positive.is_empty();
        let mut t0=vec![0.;d];let mut tw=vec![0.;d];if !texts.is_empty(){let base=mean(&texts);let norm=dot(&base,&base).sqrt();if norm<=1e-6&&!alternative{return Err("Positive words oppose one another; change the inputs".into());}let norm=norm.max(1e-12);for(v,item)in texts.iter().zip(&text_items){for i in 0..d {tw[i]+=v[i]*item.weight/texts.len() as f64/norm;}}t0=base.iter().map(|v|v/norm).collect();}
        let mut positives=Vec::new();let mut positive_hashes=HashSet::new();for cue in &c.positive {if cancel.load(Ordering::Relaxed){return Err("Search cancelled".into());}let(v,h)=self.cue_image(api,cue,lib,cancel)?;if cue.weight>0.&&c.positive_strength>0.{positive_hashes.insert(h);}positives.push(v);}
        let mut negatives=Vec::new();for cue in &c.negative {if cancel.load(Ordering::Relaxed){return Err("Search cancelled".into());}negatives.push(resize(self.cue_image(api,cue,lib,cancel)?.0));}
        let mut removes=Vec::new();let remove_items=c.removes.iter().filter(|v|!v.text.trim().is_empty()).collect::<Vec<_>>();for cue in &remove_items {if cancel.load(Ordering::Relaxed){return Err("Search cancelled".into());}removes.push(resize(self.text(api,cue.text.trim())?));}
        let general=if q.negative.trim().is_empty()||q.negative_weight==0.{None}else{if cancel.load(Ordering::Relaxed){return Err("Search cancelled".into());}Some(resize(self.text(api,q.negative.trim())?))};
        let negative_only=texts.is_empty()&&positives.is_empty();
        if negative_only&&general.is_none()&&!(c.negative_text_strength>0.&&remove_items.iter().any(|cue|cue.weight>0.)){return Err("Enter text, a negative query, or a positive reference image".into());}
        let alpha=if positives.is_empty(){0.}else if texts.is_empty(){1.}else{q.image_weight};
        let positive_mrl=positives.iter().cloned().map(resize).collect::<Vec<_>>();
        let mut p0=vec![0.;d];let mut pw=vec![0.;d];for(v,cue)in positive_mrl.iter().zip(&c.positive){for i in 0..d{p0[i]+=v[i]/positives.len() as f64;pw[i]+=v[i]*cue.weight/positives.len() as f64;}}
        let base=(0..d).map(|i|(1.-alpha)*t0[i]+alpha*p0[i]).collect::<Vec<_>>();let norm=if negative_only{1.}else{dot(&base,&base).sqrt()};if norm<=1e-6&&!alternative{return Err("Positive inputs cancel; change the balance or references".into());}
        let gained=(0..d).map(|i|(1.-alpha)*tw[i]+alpha*c.positive_strength*pw[i]).collect::<Vec<_>>();if !negative_only&&((!alternative&&dot(&gained,&gained).sqrt()<=1e-6)||(alternative&&!text_items.iter().any(|c|c.weight>0.))){return Err("No active positive direction; increase a cue or reference strength".into());}
        let gallery=records.iter().map(|r|if d==768{r.vector.as_ref()}else{r.search_vector.as_ref()}).collect::<Vec<_>>();
        let mut focused=Vec::<Option<(Vec<f64>,String,bool,f64,Option<Vec<Vec<f64>>>)>>::new();
        for(cue,v)in c.positive.iter().zip(&positives){if cue.aspect=="similarity"||q.strength==0.{focused.push(None);continue;}
            let trained=cue.aspect=="style"&&cue.method!="baseline";if trained&&!self.style_compatible{return Err("Trained style probes did not pass".into());}
            let tag=if trained{format!("style:{}:{d}",cue.method)}else{format!("focus:{}:{d}",cue.aspect)};
            let basis=if trained{None}else{Some(self.basis(api,if cue.aspect=="subject"{"style"}else{&cue.aspect},d,cancel,progress)?)};
            if self.gallery.get(&tag).is_none_or(|(g,_)|*g!=lib.generation){if self.gallery.len()>=3{self.gallery.clear();}let features=if trained{self.styles.get(&cue.method).project_batch(&records.iter().map(|r|r.vector.as_ref()).collect::<Vec<_>>())}else{gallery.iter().map(|v|channel(v,basis.as_ref().unwrap(),cue.aspect=="subject")).collect()};self.gallery.insert(tag.clone(),(lib.generation,features));}
            let feature=if trained{self.styles.get(&cue.method).project(v)}else{channel(&resize(v.clone()),basis.as_ref().unwrap(),cue.aspect=="subject")};let weight=if trained{self.styles.get(&cue.method).weight}else{1.};focused.push(Some((feature,tag,trained,weight,basis)));
        }
        let pdf_scope = q.pdf_scope();
        let has_focus=focused.iter().any(Option::is_some);let mut hits=Vec::new();
        for(i,r)in records.iter().enumerate(){if i%500==0&&cancel.load(Ordering::Relaxed){return Err("Search cancelled".into());}if !q.allows_kind(&r.kind, &r.path)||!q.allows_search_scope(&r.path,r.pdf.is_some(),&pdf_scope)||q.permission_roots.as_ref().is_some_and(|roots|!roots.iter().any(|root|under(&r.path,root)))||has_focus&&!r.visual()||positive_hashes.contains(&r.hash){continue;}
            let vector=gallery[i];let ordinary=if negative_only{0.}else if positives.is_empty()&&q.combine_max{texts.iter().zip(&text_items).filter(|(_,cue)|cue.weight>0.).map(|(v,cue)|cue.weight*dot(v,vector)).fold(f64::NEG_INFINITY,f64::max)}else{dot(&gained,vector)/norm};
            let positive=if has_focus {let mut score=0.;for(index,cue)in c.positive.iter().enumerate(){let aspect=if let Some((feature,tag,trained,w,basis))=&focused[index]{let projected=if let Some((generation,features))=self.gallery.get(tag).filter(|(g,_)|*g==lib.generation){let _=generation;dot(feature,&features[i])}else if *trained{dot(feature,&self.styles.get(&cue.method).project(&r.vector))}else{dot(feature,&channel(vector,basis.as_ref().unwrap(),cue.aspect=="subject"))};if *trained{(1.-w)*dot(&positives[index],&r.vector)+w*projected}else{projected}}else{dot(&positive_mrl[index],vector)};score+=cue.weight*aspect/positives.len() as f64;}(1.-q.strength)*ordinary+q.strength*(alpha*c.positive_strength*score+(1.-alpha)*dot(&tw,vector))}else{ordinary};
            let text_penalty=if removes.is_empty(){0.}else{removes.iter().zip(&remove_items).map(|(v,cue)|cue.weight*dot(v,vector)).sum::<f64>()/removes.len() as f64};let image_penalty=if negatives.is_empty(){0.}else{negatives.iter().zip(&c.negative).map(|(v,cue)|cue.weight*dot(v,vector)).sum::<f64>()/negatives.len() as f64};let mut penalty=c.negative_text_strength*text_penalty+c.negative_strength*image_penalty;if let Some(v)=&general{penalty+=q.negative_weight*dot(v,vector);}
            hits.push((r.hash.clone(),Hit{video: crate::video_index::playback(lib,r), path:r.path.clone(),kind:r.kind.clone(),snippet:r.snippet.clone(),pdf:r.pdf.clone(),score:positive-penalty,positive,penalty}));
        }
        hits.sort_by(|a,b|b.1.score.total_cmp(&a.1.score));let mut paths=HashSet::new();let mut hashes=HashSet::new();Ok(hits.into_iter().filter(|(h,r)|{let page=r.pdf.as_ref().map(|p|p.page);let p=(key(&r.path),page);let h=(h.clone(),page);if paths.contains(&p)||dedup_copies&&q.included_pdfs.is_empty()&&hashes.contains(&h){return false;}paths.insert(p);hashes.insert(h);true}).map(|(_,r)|r).collect())
    }
}
impl Engine {
    pub fn new(assets: &Path, data: &Path) -> Res<Self> {
        Ok(Self {
            styles: Styles::load(&assets.join("style-models"))?,
            assets: assets.to_owned(),
            data: data.to_owned(),
            bases: HashMap::new(),
            text_cache: HashMap::new(),
            gallery: HashMap::new(),
            gallery_useless_revision: None,
            style_compatible: true,
        })
    }
    fn text(&mut self, api: &Api, s: &str) -> Res<Vec<f64>> {
        if let Some(v) = self.text_cache.get(s) {
            return Ok(v.clone());
        }
        let v = api.text(s)?;
        if self.text_cache.len() > 10000 {
            self.text_cache.clear();
        }
        self.text_cache.insert(s.into(), v.clone());
        Ok(v)
    }
    fn basis(
        &mut self,
        api: &Api,
        name: &str,
        dimension: usize,
        cancel: &AtomicBool,
        progress: &dyn Fn(String),
    ) -> Res<Vec<Vec<f64>>> {
        let tag = format!("{name}:{dimension}");
        if let Some(v) = self.bases.get(&tag) {
            return Ok(v.clone());
        }
        let all: HashMap<String, Group> = read_json(&self.assets.join("aspects.json"))?;
        let g = all.get(name).ok_or("Unknown aspect")?;
        let fingerprint = hash(
            format!(
                "native-q8-focus-v2:{dimension}:{}",
                serde_json::to_string(&g.prompts).map_err(err)?
            )
            .as_bytes(),
        );
        let cache = self
            .data
            .join("calibration")
            .join(format!("{name}-{fingerprint}.json"));
        if let Ok(b) = read_json::<Vec<Vec<f64>>>(&cache) {
            if !b.is_empty() && b.iter().all(|v| v.len() == dimension && v.iter().all(|x| x.is_finite()) && (dot(v, v) - 1.).abs() < 1e-6) {
                self.bases.insert(tag.clone(), b.clone());
                return Ok(b);
            }
        }
        let mut embedded = vec![];
        for (i, batch) in g.prompts.chunks(4).enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Calibration cancelled".into());
            }
            progress(format!(
                "Calibrating {name} · {}/{} descriptions",
                (i * 4).min(g.prompts.len()),
                g.prompts.len()
            ));
            embedded.extend(api.embed(batch.iter().map(|s| serde_json::json!(s)).collect())?
                .into_iter().map(|v| if dimension == 768 {v} else {mrl(&v, dimension)}));
        }
        let means = embedded
            .chunks(g.context_count)
            .map(mean)
            .collect::<Vec<_>>();
        let mut axes: Vec<Vec<f64>> = vec![];
        for m in means.iter().skip(1) {
            let mut a = m
                .iter()
                .zip(&means[0])
                .map(|(x, y)| x - y)
                .collect::<Vec<_>>();
            for _ in 0..2 {
                for b in &axes {
                    let c = dot(&a, b);
                    for (i, y) in b.iter().enumerate() {
                        a[i] -= c * y;
                    }
                }
            }
            if dot(&a, &a) > 1e-10 {
                axes.push(unit(&a));
            }
        }
        if axes.is_empty() {
            return Err("Could not calibrate aspect".into());
        }
        save_json(&cache, &axes)?;
        self.bases.insert(tag, axes.clone());
        Ok(axes)
    }
    fn image(&self, api: &Api, p: &Path, lib: &Library) -> Res<(Vec<f64>, String)> {
        let h = file_hash(p)?;
        if let Some(r) = cached_reference(lib, &h) {
            return Ok((unit(&r.vector), h));
        }
        Ok((api.image(p)?, h))
    }
    pub fn search(
        &mut self,
        api: &Api,
        lib: &Library,
        q: &Query,
        cancel: &AtomicBool,
        progress: &dyn Fn(String),
    ) -> Res<Vec<Hit>> {
        self.search_uploaded(api, lib, q, None, None, cancel, progress)
    }
    pub fn search_uploaded(
        &mut self, api: &Api, lib: &Library, q: &Query,
        uploaded: Option<&[u8]>, ignored: Option<&[u8]>,
        cancel: &AtomicBool, progress: &dyn Fn(String),
    ) -> Res<Vec<Hit>> {
        let revision=crate::folder_labels::load(&lib.dir)?.revision;let result=self.search_uploaded_impl(api,lib,q,uploaded,ignored,cancel,progress,true);if revision!=crate::folder_labels::load(&lib.dir)?.revision{return Err("Folder visibility changed; search again".into());}result
    }
    pub fn search_for_folders(
        &mut self, api: &Api, lib: &Library, q: &Query,
        uploaded: Option<&[u8]>, ignored: Option<&[u8]>,
        cancel: &AtomicBool, progress: &dyn Fn(String),
    ) -> Res<Vec<Hit>> {
        let revision=crate::folder_labels::load(&lib.dir)?.revision;let result=self.search_uploaded_impl(api,lib,q,uploaded,ignored,cancel,progress,false);if revision!=crate::folder_labels::load(&lib.dir)?.revision{return Err("Folder visibility changed; analyze again".into());}result
    }
    fn search_uploaded_impl(
        &mut self, api: &Api, lib: &Library, q: &Query,
        uploaded: Option<&[u8]>, ignored: Option<&[u8]>,
        cancel: &AtomicBool, progress: &dyn Fn(String),
        dedup_copies:bool,
    ) -> Res<Vec<Hit>> {
        let hidden=crate::folder_labels::load(&lib.dir)?.hidden(q.content_level());
        let mut filtered;let q=if hidden.is_empty(){q}else{filtered=q.clone();filtered.hidden_roots=hidden;&filtered};
        if q.name_query.is_some(){return name_lookup(lib,q,cancel);}
        let useless_revision = q.useless_revision();
        if self.gallery_useless_revision.as_deref() != useless_revision {
            // Feature rows are positional and must match the filtered gallery.
            self.gallery.clear();
            self.gallery_useless_revision = useless_revision.map(str::to_owned);
        }
        if let Some(composition) = &q.composition {
            return self.search_composed(api, lib, q, composition, cancel, progress,dedup_copies);
        }
        let records = candidate_records(lib, q, cancel)?;
        if records.is_empty() { return Ok(vec![]); }
        let has_image = uploaded.is_some() || q.image.is_some();
        let trained_mode = has_image && q.aspect == "style" && q.method != "baseline" && q.strength > 0.;
        // Ordinary similarity, text and exclusions use the index dimension.
        // Only the frozen trained-style image channel retains its 768d input.
        let dimension = lib.dimension;
        let resize = |v: Vec<f64>| if dimension == 768 {v} else {mrl(&v, dimension)};
        let gallery_vectors = records.iter().map(|r| if dimension == 768 {r.vector.as_ref()}
            else {r.search_vector.as_ref()}).collect::<Vec<_>>();
        let wants = q
            .text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(20)
            .collect::<Vec<_>>();
        if wants.is_empty() && !has_image {
            return Err("Enter text or choose a reference image".into());
        }
        let mut texts = vec![];
        for s in wants {
            if cancel.load(Ordering::Relaxed) {
                return Err("Search cancelled".into());
            }
            texts.push(resize(self.text(api, s)?));
        }
        let text = if texts.is_empty() {
            None
        } else {
            Some(unit(&mean(&texts)))
        };
        let (image, image_hash, native_image) = if let Some(bytes) = uploaded {
            let h = hash(bytes);
            let v = if let Some(r) = cached_reference(lib, &h) { unit(&r.vector) }
                else { let (mime, prepared) = crate::rpc::prepared_bytes(bytes)?;
                    api.prepared_image_cancellable(&mime, &prepared, cancel)? };
            (Some(resize(v.clone())), Some(h), Some(v))
        } else if let Some(p) = &q.image {
            let (v, h) = self.image(api, p, lib)?;
            (Some(resize(v.clone())), Some(h), Some(v))
        } else {
            (None, None, None)
        };
        let ignore = if let Some(bytes) = ignored {
            let (mime, prepared) = crate::rpc::prepared_bytes(bytes)?;
            Some(resize(api.prepared_image_cancellable(&mime, &prepared, cancel)?))
        } else if let Some(p) = &q.ignore_image {
            Some(resize(self.image(api, p, lib)?.0))
        } else {
            None
        };
        let mut negatives = vec![];
        for s in q
            .negative
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(20)
        {
            negatives.push(resize(self.text(api, s)?));
        }
        let negative = if negatives.is_empty() {
            None
        } else {
            Some(mean(&negatives))
        };
        let alpha = if image.is_none() {
            0.
        } else if text.is_none() {
            1.
        } else {
            q.image_weight
        };
        let mut blend = vec![0.; dimension];
        if let Some(v) = &image {
            for (i, x) in v.iter().enumerate() {
                blend[i] += alpha * x;
            }
        }
        if let Some(v) = &text {
            for (i, x) in v.iter().enumerate() {
                blend[i] += (1. - alpha) * x;
            }
        }
        let norm = dot(&blend, &blend).sqrt().max(1e-12);
        let focused = image.is_some() && q.aspect != "similarity" && q.strength > 0.;
        let trained = trained_mode;
        if trained && !self.style_compatible {
            return Err(
                "Trained styles are unavailable because the live model probes did not pass".into(),
            );
        }
        let basis = if focused && !trained {
            Some(self.basis(
                api,
                if q.aspect == "subject" {
                    "style"
                } else {
                    &q.aspect
                },
                dimension,
                cancel,
                progress,
            )?)
        } else {
            None
        };
        let tag = if trained {
            format!("style:{}:{dimension}", q.method)
        } else if focused {
            format!("focus:{}:{dimension}", q.aspect)
        } else {
            String::new()
        };
        let feature_query = if trained {
            Some(self.styles.get(&q.method).project(native_image.as_ref().unwrap()))
        } else if let Some(b) = &basis {
            Some(channel(image.as_ref().unwrap(), b, q.aspect == "subject"))
        } else {
            None
        };
        if focused
            && self
                .gallery
                .get(&tag)
                .is_none_or(|(g, _)| *g != lib.generation)
        {
            progress(format!("Preparing {} library features…", q.aspect));
            let features = if trained {
                self.styles
                    .get(&q.method)
                    .project_batch(&records.iter().map(|r|r.vector.as_ref()).collect::<Vec<_>>())
            } else {
                gallery_vectors
                    .iter()
                    .map(|v| channel(v, basis.as_ref().unwrap(), q.aspect == "subject"))
                    .collect()
            };
            if self.gallery.len() > 3 {
                self.gallery.clear();
            }
            self.gallery.insert(tag.clone(), (lib.generation, features));
        }
        let features = self.gallery.get(&tag).map(|(_, v)| v);
        let mut hits = vec![];
        let pdf_scope = q.pdf_scope();
        for (i, r) in records.iter().enumerate() {
            if i % 500 == 0 && cancel.load(Ordering::Relaxed) {
                return Err("Search cancelled".into());
            }
            if !q.allows_search_scope(&r.path, r.pdf.is_some(), &pdf_scope)
                || !q.allows_kind(&r.kind, &r.path)
                || q.permission_roots.as_ref().is_some_and(|roots| !roots.iter().any(|root| under(&r.path, root)))
            {
                continue;
            }
            if image.is_some() && q.aspect != "similarity" && !r.visual() {
                continue;
            }
            if image_hash.as_ref().is_some_and(|h| *h == r.hash) {
                continue;
            }
            let vector = gallery_vectors[i];
            let ic = image.as_ref().map(|v| dot(v, vector)).unwrap_or(0.);
            let tc = text.as_ref().map(|v| dot(v, vector)).unwrap_or(0.);
            let ordinary = if image.is_none() && q.combine_max {
                texts.iter().map(|v| dot(v, vector)).fold(-1., f64::max)
            } else {
                (alpha * ic + (1. - alpha) * tc) / norm
            };
            let positive = if focused {
                let mut aspect = dot(feature_query.as_ref().unwrap(), &features.unwrap()[i]);
                if trained {
                    let w = self.styles.get(&q.method).weight;
                    let full_image_similarity = dot(native_image.as_ref().unwrap(), &r.vector);
                    aspect = (1. - w) * full_image_similarity + w * aspect;
                }
                let target = alpha * aspect + (1. - alpha) * tc;
                (1. - q.strength) * ordinary + q.strength * target
            } else {
                ordinary
            };
            let penalty = negative
                .as_ref()
                .map(|v| q.negative_weight * dot(v, vector))
                .unwrap_or(0.)
                + ignore
                    .as_ref()
                    .map(|v| q.ignore_weight * dot(v, vector))
                    .unwrap_or(0.);
            hits.push((
                r.hash.clone(),
                Hit {
                    video: crate::video_index::playback(lib,r), path: r.path.clone(),
                    kind: r.kind.clone(),
                    snippet: r.snippet.clone(),
                    pdf: r.pdf.clone(),
                    score: positive - penalty,
                    positive,
                    penalty,
                },
            ));
        }
        hits.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
        let mut paths = HashSet::new();
        let mut hashes = HashSet::new();
        Ok(hits
            .into_iter()
            .filter(|(h, r)| {
                // Text chunks and the visual vector compete within one page;
                // different pages in the same PDF remain independent results.
                let page = r.pdf.as_ref().map(|p| p.page);
                let path_key = (key(&r.path), page);
                let hash_key = (h.clone(), page);
                if paths.contains(&path_key) || dedup_copies&&q.included_pdfs.is_empty()&&hashes.contains(&hash_key) { return false; }
                paths.insert(path_key); hashes.insert(hash_key); true
            })
            .map(|(_, r)| r)
            .collect())
    }
}

/// Metadata-only lookup over one loaded catalog snapshot, never a filesystem scan.
pub fn name_lookup(lib:&Library,q:&Query,cancel:&AtomicBool)->Res<Vec<Hit>>{
    let text=q.name_query.as_deref().unwrap_or("");if text.len()>65536{return Err("Name query is too long".into());}
    let terms=text.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();if terms.is_empty() && !q.pdf_picker{return Ok(vec![]);}
    let pdf_scope = q.pdf_scope();
    let mut found=std::collections::BTreeMap::new();
    for (i,r) in lib.roots.iter().flat_map(|root|root.records.iter()).enumerate(){
        if i%500==0&&cancel.load(Ordering::Relaxed){return Err("Search cancelled".into());}
        if !q.includes_record(r)||!q.allows_kind(&r.kind, &r.path)||!q.allows_search_scope(&r.path,r.pdf.is_some(),&pdf_scope)||q.permission_roots.as_ref().is_some_and(|roots|!roots.iter().any(|root|under(&r.path,root))){continue;}
        if q.pdf_picker && r.pdf.is_none(){continue;}
        let candidate = if q.pdf_picker { r.path.file_name().unwrap_or_default().to_string_lossy().into_owned() } else { display_path(&r.path) };
        let path=candidate.replace('\\',"/").to_lowercase();if !terms.iter().all(|term|path.contains(&term.replace('\\',"/"))){continue;}
        let id=key(&r.path);let hit=Hit{video: crate::video_index::playback(lib,r), path:r.path.clone(),kind:r.kind.clone(),snippet:r.snippet.clone(),pdf:r.pdf.clone(),score:0.,positive:0.,penalty:0.};
        found.entry(id).and_modify(|old:&mut Hit|{if hit.pdf.as_ref().map(|p|p.page)<old.pdf.as_ref().map(|p|p.page){*old=hit.clone();}}).or_insert(hit);
    }
    Ok(found.into_values().collect())
}
