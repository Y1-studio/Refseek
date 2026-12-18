//! Read-only, bounded comparisons of disjoint folder branches in index space.
use crate::{rpc::Api,search::{Engine,Hit,Query},store::Library,util::*};
use serde::{Deserialize,Serialize};
use std::{collections::{BTreeMap,HashSet},path::{Path,PathBuf},sync::atomic::{AtomicBool,Ordering},time::Instant};
pub const MAX_FOLDERS:usize=512;
#[derive(Clone,Serialize,Deserialize)]
pub struct Request {
    pub mode:String,
    pub base:Option<PathBuf>,
    pub query:Query,
    #[serde(default)] pub expected_generation:Option<String>,
}
impl Request {
    pub fn signature(&self)->String{
        let mut v=serde_json::to_value(self).unwrap_or_default();
        for field in ["kinds","roots","excluded_roots"]{if let Some(rows)=v["query"][field].as_array_mut(){rows.sort_by_key(|a|a.to_string());}}
        hash(v.to_string().as_bytes())
    }
}
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct Neighbor {pub folder:usize,pub cosine:f64,pub mean_similarity:f64}
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct Folder {
    pub path:PathBuf,pub direct:bool,pub files:usize,pub records:usize,
    pub cohesion:Option<f64>,pub top_score:Option<f64>,pub overall_score:Option<f64>,
    pub top_files:usize,pub examples:Vec<Hit>,pub neighbors:Vec<Neighbor>,
}
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct Pair {pub left:usize,pub right:usize,pub cosine:f64,pub mean_similarity:f64}
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct Report {
    pub mode:String,pub base:Option<PathBuf>,pub generation:String,pub dimension:usize,
    pub files:usize,pub records:usize,pub folders:Vec<Folder>,pub pairs:Vec<Pair>,
    pub matrix:Vec<Vec<Option<f64>>>,#[serde(default)]pub heat_matrix:Vec<Vec<Option<f64>>>,pub undefined_folders:usize,pub elapsed_ms:u64,
    #[serde(default)]pub catalog_sha256:String,
}
fn cancelled(cancel:&AtomicBool)->Res<()>{if cancel.load(Ordering::Relaxed){Err("Folder analysis cancelled".into())}else{Ok(())}}
fn permitted(q:&Query,path:&Path)->bool{q.kinds.len()>0&&q.allows_path(path)&&q.permission_roots.as_ref().is_none_or(|roots|roots.iter().any(|r|under(path,r)))}
// Group by immediate child of base; loose files form their own disjoint bucket.
// With no base, compare non-nested top-level indexed roots.
fn branch(path:&Path,base:Option<&Path>,lib:&Library,q:&Query)->Option<(PathBuf,bool)>{
    let proposed=(||->Option<(PathBuf,bool)>{
    if let Some(base)=base{
        if !under(path,base){return None;}let parent=path.parent()?;
        if key(parent)==key(base){return Some((base.to_owned(),true));}
        let mut child=parent;while let Some(parent)=child.parent(){if key(parent)==key(base){return Some((child.to_owned(),false));}child=parent;}None
    }else{
        lib.roots.iter().map(|r|&r.info.path).filter(|r|under(path,r)).min_by_key(|r|key(r).len()).map(|r|(r.clone(),false))
    }
    })()?;
    if let Some(roots)=&q.permission_roots{if !roots.iter().any(|root|under(&proposed.0,root)){return roots.iter().filter(|root|under(path,root)).min_by_key(|r|key(r).len()).map(|r|(r.clone(),false));}}
    Some(proposed)
}
fn bucket_id(path:&Path,direct:bool)->String{format!("{}:{direct}",key(path))}
pub fn analyze(lib:&Library,engine:&mut Engine,api:&Api,request:&Request,uploaded:Option<&[u8]>,ignored:Option<&[u8]>,cancel:&AtomicBool,progress:&dyn Fn(String))->Res<Report>{
    if !["similarity","search"].contains(&request.mode.as_str()){return Err("Choose folder similarity or Search match".into());}
    if request.expected_generation.as_ref().is_some_and(|g|g!=&lib.generation.to_string()){return Err("The index changed. Refresh the Map and analyze again.".into());}
    if request.base.as_ref().is_some_and(|p|!p.is_absolute()){return Err("Choose an indexed folder location".into());}
    cancelled(cancel)?;let now=Instant::now();let mut q=request.query.clone();q.analysis_scope=request.base.clone();q.hidden_roots=crate::folder_labels::load(&lib.dir)?.hidden(q.content_level());
    let mut report=if request.mode=="similarity"{similarity(lib,&q,request.base.as_deref(),cancel,progress)?}else{
        progress("Scoring files with the current Search controls…".into());
        let hits=engine.search_for_folders(api,lib,&q,uploaded,ignored,cancel,progress)?;
        from_hits(lib,&q,request.base.as_deref(),hits,cancel)?
    };
    report.mode=request.mode.clone();report.base=request.base.clone();report.generation=lib.generation.to_string();report.dimension=lib.dimension;report.elapsed_ms=now.elapsed().as_millis() as u64;Ok(report)
}
fn similarity(lib:&Library,q:&Query,base:Option<&Path>,cancel:&AtomicBool,progress:&dyn Fn(String))->Res<Report>{
    // Sort metadata references only. Vector allocations remain shared with snapshots.
    let pdf_scope = q.pdf_scope();
    let mut records=lib.roots.iter().flat_map(|r|&r.records).filter(|r|q.includes_record(r) && pdf_scope.allows(&r.path, r.pdf.is_some()) && q.allows_kind(&r.kind,&r.path)&&permitted(q,&r.path)).map(|r|(key(&r.path),r)).collect::<Vec<_>>();
    records.sort_by(|a,b|a.0.cmp(&b.0));
    let mut groups=BTreeMap::<String,(Folder,Vec<f64>)>::new();let mut at=0;let mut files=0usize;let mut total_records=0usize;
    while at<records.len(){cancelled(cancel)?;let mut end=at+1;while end<records.len()&&records[end].0==records[at].0{end+=1;}
        let Some((path,direct))=branch(&records[at].1.path,base,lib,q)else{at=end;continue;};
        let id=bucket_id(&path,direct);if !groups.contains_key(&id)&&groups.len()>=MAX_FOLDERS{return Err(format!("More than {MAX_FOLDERS} sibling folders. Select a smaller parent location; no folders were silently sampled."));}
        let mut sum=vec![0.;lib.dimension];let mut ids=HashSet::new();let mut count=0usize;
        for(_,record)in &records[at..end]{
            let identity=(&record.hash,record.chunk,record.pdf.as_ref().map(|p|(p.page,p.visual)));
            if !ids.insert(identity){continue;}
            let vector=if lib.dimension==768{&record.vector}else{&record.search_vector};
            if vector.len()!=lib.dimension{return Err("Stored vector dimension mismatch; the index was not changed".into());}
            let norm=dot(vector,vector).sqrt();if !norm.is_finite()||norm<=1e-9{return Err("Invalid stored vector; the index was not changed".into());}
            for (a,x)in sum.iter_mut().zip(vector.iter()){*a+=*x/norm;}count+=1;
        }
        if count>0{let (folder,mean)=groups.entry(id).or_insert_with(||(Folder{path,direct,..Default::default()},vec![0.;lib.dimension]));for(a,x)in mean.iter_mut().zip(sum){*a+=x/count as f64;}folder.files+=1;folder.records+=count;files+=1;total_records+=count;}
        if files%256==0{progress(format!("Averaging stored vectors · {files} files"));}at=end;
    }
    let mut grouped=groups.into_values().collect::<Vec<_>>();grouped.sort_by(|a,b|b.0.files.cmp(&a.0.files).then(key(&a.0.path).cmp(&key(&b.0.path))));
    let mut means=Vec::with_capacity(grouped.len());let mut folders=Vec::with_capacity(grouped.len());
    for(mut folder,mut sum)in grouped{for x in &mut sum{*x/=folder.files as f64;}folder.cohesion=Some(dot(&sum,&sum).sqrt().clamp(0.,1.));folders.push(folder);means.push(sum);}
    let mut all_pairs=Vec::new();let mut matrix=vec![vec![None;folders.len()];folders.len()];
    for i in 0..folders.len(){cancelled(cancel)?;let a=folders[i].cohesion.unwrap();if i<matrix.len()&&a>1e-6{matrix[i][i]=Some(1.);}
        for j in i+1..folders.len(){let b=folders[j].cohesion.unwrap();if a<=1e-6||b<=1e-6{continue;}let mean=dot(&means[i],&means[j]);let cosine=(mean/(a*b)).clamp(-1.,1.);all_pairs.push(Pair{left:i,right:j,cosine,mean_similarity:mean});if i<matrix.len()&&j<matrix.len(){matrix[i][j]=Some(cosine);matrix[j][i]=Some(cosine);}}
    }
    all_pairs.sort_by(|a,b|b.cosine.total_cmp(&a.cosine).then(a.left.cmp(&b.left)).then(a.right.cmp(&b.right)));
    for pair in &all_pairs{for(i,j)in[(pair.left,pair.right),(pair.right,pair.left)]{if folders[i].neighbors.len()<12{folders[i].neighbors.push(Neighbor{folder:j,cosine:pair.cosine,mean_similarity:pair.mean_similarity});}}}
    let undefined=folders.iter().filter(|f|f.cohesion.is_none_or(|v|v<=1e-6)).count();
    Ok(Report{files,records:total_records,folders,pairs:all_pairs.into_iter().take(100).collect(),heat_matrix:matrix.clone(),matrix:matrix.into_iter().take(16).map(|r|r.into_iter().take(16).collect()).collect(),undefined_folders:undefined,..Default::default()})
}
// Search already scores and filters every eligible record. Fold pages/chunks to
// the best score per source path, then average files; copied files in another
// folder must remain represented instead of being globally hash-deduplicated.
pub fn from_hits(lib:&Library,q:&Query,base:Option<&Path>,hits:Vec<Hit>,cancel:&AtomicBool)->Res<Report>{
    let pdf_scope = q.pdf_scope();
    let mut files=BTreeMap::<String,Hit>::new();let mut records=0;
    for (i,hit)in hits.into_iter().enumerate(){if i%512==0{cancelled(cancel)?;}if !pdf_scope.allows(&hit.path, hit.pdf.is_some())||!permitted(q,&hit.path)||!q.allows_kind(&hit.kind,&hit.path)||branch(&hit.path,base,lib,q).is_none(){continue;}if !hit.score.is_finite()||!hit.positive.is_finite()||!hit.penalty.is_finite(){return Err("Non-finite Search score; analysis was not published".into());}records+=1;let id=key(&hit.path);if files.get(&id).is_none_or(|h|h.score<hit.score){files.insert(id,hit);}}
    let mut groups=BTreeMap::<String,(Folder,f64)>::new();let mut scored=0;
    for hit in files.into_values(){let Some((path,direct))=branch(&hit.path,base,lib,q)else{continue;};let id=bucket_id(&path,direct);if !groups.contains_key(&id)&&groups.len()>=MAX_FOLDERS{return Err(format!("More than {MAX_FOLDERS} sibling folders. Choose a smaller parent location."));}
        let(folder,sum)=groups.entry(id).or_insert_with(||(Folder{path,direct,..Default::default()},0.));folder.files+=1;*sum+=hit.score;scored+=1;folder.examples.push(hit);folder.examples.sort_by(|a,b|b.score.total_cmp(&a.score).then(key(&a.path).cmp(&key(&b.path))));folder.examples.truncate(5);
    }
    let mut folders=groups.into_values().map(|(mut f,sum)|{f.overall_score=Some(sum/f.files as f64);f.top_files=f.examples.len();f.top_score=Some(f.examples.iter().map(|h|h.score).sum::<f64>()/f.top_files as f64);f}).collect::<Vec<_>>();
    folders.sort_by(|a,b|b.top_score.unwrap().total_cmp(&a.top_score.unwrap()).then(key(&a.path).cmp(&key(&b.path))));
    Ok(Report{files:scored,records,folders,..Default::default()})
}
