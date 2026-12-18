//! Metadata-only media inventory; media bytes are opened only for explicit reads.
use crate::{store::Library,util::*};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{collections::BTreeMap,fs::File,io::{Read,Seek,SeekFrom},path::{Path,PathBuf}};
#[derive(Clone,Serialize,Deserialize,PartialEq,Debug)]
pub struct Item {pub path:PathBuf,pub size:u64,pub modified:u128,pub kind:String}
/// Remote metadata is untrusted. A download name must be a single normal Windows
/// filename, never a path, alternate stream or DOS device.
pub fn download_target(folder:&Path,name:&str)->Res<PathBuf>{
    let stem=name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device=matches!(stem.as_str(),"CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$")
        || ["COM","LPT"].iter().any(|prefix|stem.strip_prefix(prefix).is_some_and(|n|matches!(n,"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")));
    if name.is_empty()||name.len()>240||name.ends_with(['.',' '])||device||name.chars().any(|c|c.is_control()||"<>:\"/\\|?*".contains(c))
        || Path::new(name).components().count()!=1 || !matches!(Path::new(name).components().next(),Some(std::path::Component::Normal(_))){return Err("The server supplied an unsafe download filename".into());}
    Ok(folder.join(name))
}
pub fn id(library:&Path,item:&Item)->String{hash(format!("{}:{}:{}:{}",key(library),key(&item.path),item.size,item.modified).as_bytes())}
pub fn mime(path:&Path)->&'static str{match path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase().as_str(){"mp4"=>"video/mp4","webm"=>"video/webm","mov"=>"video/quicktime","mkv"=>"video/x-matroska","avi"=>"video/x-msvideo","pdf"=>"application/pdf","png"=>"image/png","jpg"|"jpeg"=>"image/jpeg","webp"=>"image/webp",_=>"application/octet-stream"}}
fn within(path:&Path,root:&Path)->bool{let p=crate::server_paths::identity(path);let r=crate::server_paths::identity(root);p==r||p.starts_with(&(r+"\\"))}
pub fn allowed(path:&Path,v:&Value,lib:&Library)->Res<bool>{
    if crate::folder_labels::load(&lib.dir)?.content_level(path) > crate::folder_labels::ContentLevel::from_request(v){return Ok(false);}
    if let Some(roots)=v["allowed_roots"].as_array(){return Ok(roots.iter().filter_map(|r|r.as_str()).filter(|r|Path::new(r).is_absolute()).any(|r|within(path,Path::new(r))));}Ok(true)
}
fn inventory(lib:&Library)->Res<BTreeMap<String,Item>>{let labels=crate::folder_labels::load(&lib.dir)?;let mut rows=lib.roots.iter().flat_map(|r|r.media.iter()).map(|i|(key(&i.path),i.clone())).collect::<BTreeMap<_,_>>();for r in lib.roots.iter().flat_map(|r|&r.records){if labels.folders.iter().any(|(p,l)|l.course&&under(&r.path,Path::new(p))){rows.entry(key(&r.path)).or_insert_with(||Item{path:r.path.clone(),size:r.size,modified:r.modified,kind:r.kind.clone()});}}Ok(rows)}
pub fn visibility(library:&Path,v:&Value)->Res<Value>{let labels=crate::folder_labels::load(library)?;Ok(json!({"stamp":hash(format!("{}:{}:{}",labels.revision,v["allowed_roots"],crate::folder_labels::ContentLevel::from_request(v) as u8).as_bytes()),"revision":labels.revision,"library_id":hash(key(library).as_bytes())}))}
pub fn list(lib:&Library,home:&Path,v:&Value)->Res<Value>{
    if v["id"].is_string(){let item=item(lib,home,v)?;let _=open(&item)?;return Ok(json!({"id":id(&lib.dir,&item),"size":item.size,"name":item.path.file_name().unwrap_or_default().to_string_lossy(),"path":item.path,"mime":mime(&item.path),"library_id":hash(key(&lib.dir).as_bytes())}));}
    let labels=crate::folder_labels::load(&lib.dir)?;
    let allowed_now=|p:&Path| -> bool {
        (labels.content_level(p) <= crate::folder_labels::ContentLevel::from_request(v)) && v["allowed_roots"].as_array().is_none_or(|roots|
            roots.iter().filter_map(Value::as_str).any(|r|Path::new(r).is_absolute() && within(p,Path::new(r))))
    };
    let signature=hash(&serde_json::to_vec(&(home,&lib.dir,lib.generation,labels.revision,crate::folder_labels::ContentLevel::from_request(v) as u8,&v["allowed_roots"],&v["course"],&v["name"])).map_err(err)?);
    type Listing=std::sync::Arc<(Vec<Value>,Vec<Value>)>;
    static LAST:std::sync::Mutex<Option<(String,Listing)>>=std::sync::Mutex::new(None);
    let page=|collection:&(Vec<Value>,Vec<Value>)|->Res<Value>{
        if crate::folder_labels::load(&lib.dir)?.revision!=labels.revision{return Err("Media visibility changed; refresh the collection".into());}
        let offset=v["offset"].as_u64().unwrap_or(0).min(collection.0.len() as u64) as usize;
        let end=offset.saturating_add(v["limit"].as_u64().unwrap_or(200).clamp(1,1000) as usize).min(collection.0.len());
        Ok(json!({"library_id":hash(key(&lib.dir).as_bytes()),"generation":lib.generation.to_string(),"label_revision":labels.revision,"courses":collection.1,"items":&collection.0[offset..end],"count":collection.0.len(),"more":end<collection.0.len()}))
    };
    let cached=LAST.lock().map_err(err)?.as_ref().filter(|entry|entry.0==signature).map(|entry|entry.1.clone());
    if let Some(collection)=cached{return page(&collection);}
    let mut courses=BTreeMap::<String,Value>::new();let mut items=BTreeMap::new();
    let course=v["course"].as_str().map(|p|{let text=p.replace('/',"\\");if text.starts_with("\\\\?\\"){PathBuf::from(text)}else if let Some(rest)=text.strip_prefix("\\\\"){PathBuf::from(format!("\\\\?\\UNC\\{rest}"))}else{PathBuf::from(format!("\\\\?\\{text}"))}});if course.as_ref().is_some_and(|p|!allowed_now(p)){return Err("Course is unavailable".into());}
    let previews=lib.roots.iter().flat_map(|r|&r.records).filter(|r|r.kind=="image"||r.pdf.is_some()).map(|r|key(&r.path)).collect::<std::collections::HashSet<_>>();
    let inventory=inventory(lib)?;
    let pdfs=lib.roots.iter().flat_map(|r|&r.records).filter_map(|r|r.pdf.as_ref().map(|pdf|(key(&r.path),pdf))).collect::<std::collections::HashMap<_,_>>();
    for item in inventory.values(){
        if under(&item.path,&home.join("data"))||!allowed_now(&item.path){continue;}
        let mut parent=labels.folders.iter().filter(|(p,l)|l.course&&under(&item.path,Path::new(p))).min_by_key(|(p,_)|p.len()).map(|(p,_)|item.path.ancestors().skip(1).find(|a|key(a)==*p).map(Path::to_path_buf).unwrap_or_else(||PathBuf::from(p)));
        if let Some(p)=&parent{if !allowed_now(p){parent=v["allowed_roots"].as_array().into_iter().flatten().filter_map(|r|r.as_str()).map(PathBuf::from).filter(|p|within(&item.path,p)).max_by_key(|p|key(p).len());}}
        if let Some(p)=&parent{
            let row=courses.entry(key(p)).or_insert_with(||json!({"path":p,"name":p.file_name().unwrap_or_default().to_string_lossy(),"spicy":labels.spicy(p),"degenerate":labels.content_level(p)==crate::folder_labels::ContentLevel::Degenerate,"videos":0,"files":0}));row["files"]=json!(row["files"].as_u64().unwrap_or(0)+1);if item.kind=="video"{row["videos"]=json!(row["videos"].as_u64().unwrap_or(0)+1);}
        }
        if let Some(p)=&course{if !under(&item.path,p){continue;}}else if parent.is_some()||item.kind!="video"{continue;}
        let search=v["name"].as_str().unwrap_or("").to_ascii_lowercase();if !key(&item.path).contains(&search){continue;}
        let preview=previews.contains(&key(&item.path));
        items.insert(key(&item.path),json!({"id":id(&lib.dir,item),"path":item.path,"name":item.path.file_name().unwrap_or_default().to_string_lossy(),"folder":item.path.parent().map(display_path),"kind":item.kind,"size":item.size,"modified":item.modified.to_string(),"course":parent,"spicy":labels.spicy(&item.path),"degenerate":labels.content_level(&item.path)==crate::folder_labels::ContentLevel::Degenerate,"pdf":pdfs.get(&key(&item.path)),"preview":preview,"mime":mime(&item.path)}));
    }
    let mut ordered=items.into_values().collect::<Vec<_>>();ordered.sort_by_cached_key(|v|{let mut out=String::new();let mut digits=String::new();for c in v["path"].as_str().unwrap_or("").to_lowercase().chars().chain(Some('\0')){if c.is_ascii_digit(){digits.push(c);}else{if !digits.is_empty(){out.push_str(&format!("{:0>20}",digits));digits.clear();}out.push(c);}}out});
    let collection=std::sync::Arc::new((ordered,courses.into_values().collect()));
    let result=page(&collection)?;
    *LAST.lock().map_err(err)?=Some((signature,collection));
    Ok(result)
}
pub fn item(lib:&Library,home:&Path,v:&Value)->Res<Item>{
    let wanted=v["id"].as_str().ok_or("Missing media identity")?;if wanted.len()!=64||!wanted.bytes().all(|c|c.is_ascii_hexdigit()){return Err("Invalid media identity".into());}
    type IdMap=std::sync::Arc<std::collections::HashMap<String,Item>>;
    static CACHE:std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String,IdMap>>>=std::sync::OnceLock::new();
    let revision=crate::folder_labels::load(&lib.dir)?.revision;let cache_key=format!("{}:{}:{}",key(&lib.dir),lib.generation,revision);
    let index={let mut cache=CACHE.get_or_init(Default::default).lock().map_err(err)?;if let Some(index)=cache.get(&cache_key){index.clone()}else{let index=std::sync::Arc::new(inventory(lib)?.into_values().map(|item|(id(&lib.dir,&item),item)).collect::<std::collections::HashMap<_,_>>());if cache.len()>4{cache.clear();}cache.insert(cache_key,index.clone());index}};
    let item=index.get(wanted).ok_or("Media is not in the scanned library")?;
    if under(&item.path,&home.join("data"))||!allowed(&item.path,v,lib)?{return Err("Media is unavailable".into());}Ok(item.clone())
}
pub fn open(item:&Item)->Res<File>{
    crate::server_paths::no_links(&item.path)?;let(file,actual)=crate::platform::locked_source(&item.path)?;let meta=file.metadata().map_err(err)?;
    let modified=meta.modified().map_err(err)?.duration_since(std::time::UNIX_EPOCH).map_err(err)?.as_nanos();
    if key(&actual)!=key(&item.path)||meta.len()!=item.size||modified!=item.modified{return Err("Media changed; rescan its folder on the host".into());}Ok(file)
}
pub fn chunk(item:&Item,v:&Value)->Res<Vec<u8>>{
    let offset=v["offset"].as_u64().unwrap_or(0);if offset>item.size{return Err("Range is outside the media".into());}
    let count=v["length"].as_u64().unwrap_or(2*1024*1024).clamp(1,2*1024*1024).min(item.size-offset) as usize;
    let mut file=open(item)?;file.seek(SeekFrom::Start(offset)).map_err(err)?;let mut bytes=vec![0;count];file.read_exact(&mut bytes).map_err(err)?;Ok(bytes)
}
pub fn range(header:Option<&str>,size:u64)->Res<(u64,u64,u16)>{
    let Some(header)=header else{return Ok((0,size,200));};
    let value=header.strip_prefix("bytes=").ok_or("Invalid range")?;if value.contains(',')||size==0{return Err("Invalid range".into());}let(a,b)=value.split_once('-').ok_or("Invalid range")?;
    if a.is_empty(){let n=b.parse::<u64>().map_err(err)?;if n==0{return Err("Invalid range".into());}let count=n.min(size);return Ok((size-count,count,206));}
    let start=a.parse::<u64>().map_err(err)?;let end=if b.is_empty(){size-1}else{b.parse::<u64>().map_err(err)?.min(size-1)};
    if start>=size||end<start{return Err("Invalid range".into());}Ok((start,end-start+1,206))
}
