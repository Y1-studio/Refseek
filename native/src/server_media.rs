//! Range streaming uses bounded buffers and never holds the search engine lock.
use super::*;
use std::io::{Read,Seek,SeekFrom};
struct MediaBody {rx:tokio::sync::mpsc::Receiver<Result<axum::body::Bytes,std::io::Error>>,cancel:Arc<AtomicBool>,_lease:Arc<dyn Send+Sync>}
pub(crate) fn stream_body(rx:tokio::sync::mpsc::Receiver<Result<axum::body::Bytes,std::io::Error>>, cancel:Arc<AtomicBool>, lease:Arc<dyn Send+Sync>)->Body {
    Body::new(MediaBody{rx,cancel,_lease:lease})
}
impl Drop for MediaBody{fn drop(&mut self){self.cancel.store(true,Ordering::Relaxed);}}
impl axum::body::HttpBody for MediaBody{
    type Data=axum::body::Bytes;type Error=std::io::Error;
    fn poll_frame(mut self:std::pin::Pin<&mut Self>,cx:&mut std::task::Context<'_>)->std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>,Self::Error>>>{
        match self.rx.poll_recv(cx){std::task::Poll::Pending=>std::task::Poll::Pending,std::task::Poll::Ready(None)=>std::task::Poll::Ready(None),std::task::Poll::Ready(Some(v))=>std::task::Poll::Ready(Some(v.map(hyper::body::Frame::data)))}
    }
}

pub(crate) async fn pdf_download(
    head: bool,
    stop: Arc<AtomicBool>,
    lease: Arc<dyn Send + Sync>,
    open: impl FnOnce(&AtomicBool) -> Res<crate::library_api::PdfDownload> + Send + 'static,
    check: impl Fn(&Path) -> Res<()> + Send + Sync + 'static,
) -> Response<Body> {
    let opening = Arc::new(AtomicBool::new(false));
    let _cancel_open = Cancel(opening.clone());
    let held = lease.clone();
    let check = Arc::new(check);
    let check_open = check.clone();
    let opened = tokio::task::spawn_blocking(move || {
        let _lease = held;
        let source = open(&opening)?;
        check_open(&source.path)?;
        Ok::<_, String>(source)
    });
    let crate::library_api::PdfDownload { mut file, path, size } = match tokio::time::timeout(Duration::from_secs(120), opened).await {
        Ok(Ok(Ok(source))) => source,
        _ => return fail(404, "PDF download is unavailable"),
    };
    let filename = path.file_name().unwrap_or_default().to_string_lossy();
    let filename = url::form_urlencoded::byte_serialize(filename.as_bytes()).collect::<String>().replace('+', "%20");
    let body = if head {
        Body::empty()
    } else {
        let (tx, rx) = tokio::sync::mpsc::channel(2);
        let cancel = Arc::new(AtomicBool::new(false));
        let stopping = cancel.clone();
        let held = lease.clone();
        tokio::task::spawn_blocking(move || {
            let _lease = held;
            let result = (|| -> Res<()> {
                let mut remaining = size;
                let mut checked = Instant::now() - Duration::from_secs(1);
                while remaining > 0 && !stopping.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
                    if checked.elapsed() >= Duration::from_secs(1) {
                        check(&path)?;
                        checked = Instant::now();
                    }
                    let mut block = vec![0; remaining.min(64 * 1024) as usize];
                    file.read_exact(&mut block).map_err(err)?;
                    remaining -= block.len() as u64;
                    if tx.blocking_send(Ok(axum::body::Bytes::from(block))).is_err() { break; }
                }
                Ok(())
            })();
            if let Err(error) = result { let _ = tx.blocking_send(Err(std::io::Error::other(error))); }
        });
        stream_body(rx, cancel, lease)
    };
    let mut response = response(200, body, "application/pdf");
    response.headers_mut().insert("content-length", size.into());
    response.headers_mut().insert("content-disposition", format!("attachment; filename*=UTF-8''{filename}").parse().unwrap());
    response.headers_mut().insert("content-security-policy", "sandbox; default-src 'none'".parse().unwrap());
    response
}

pub(super) async fn serve(shared:Arc<Shared>,session:&crate::server_accounts::Session,token:String,roots:Vec<PathBuf>,headers:&HeaderMap,id:&str,head:bool,download:bool,level:crate::folder_labels::ContentLevel)->Response<Body>{
    let payload=json!({"id":id,"allowed_roots":roots,"content_level":level as u8});
    let service=shared.service.clone();let body=payload.clone();
    // Validate and hold the exact scanned file before sending success headers.
    let (item,mut file)=match tokio::task::spawn_blocking(move||->Res<_>{let item=service.media_item(&body)?;let file=crate::media::open(&item)?;Ok((item,file))}).await{Ok(Ok(source))=>source,_=>return fail(404,"Media is unavailable")};
    let(start,count,status)=match crate::media::range(header(headers,"range"),item.size){Ok(v)=>v,Err(_)=>{let mut r=response(416,"","text/plain");r.headers_mut().insert("content-range",format!("bytes */{}",item.size).parse().unwrap());return r;}};
    let lease=match preview_lease(&shared,&session.user.username,false,true).await{Ok(v)=>v,Err(_)=>return fail(503,"Playback is busy; try again shortly")};
    let cancel=Arc::new(AtomicBool::new(false));let(tx,rx)=tokio::sync::mpsc::channel(2);
    if !head {
        let stopping=cancel.clone();let shared=shared.clone();let held=lease.clone();
        tokio::task::spawn_blocking(move||{let _lease=held;let result=(||->Res<()>{file.seek(SeekFrom::Start(start)).map_err(err)?;let mut remaining=count;let mut checked=Instant::now()-Duration::from_secs(2);
            while remaining>0&&!stopping.load(Ordering::Relaxed)&&!shared.stop.load(Ordering::Relaxed){
                if checked.elapsed()>=Duration::from_secs(1){if shared.accounts.session(&token)?.is_none(){return Err("Account access changed".into());}shared.service.media_item(&payload)?;checked=Instant::now();}
                let mut block=vec![0;remaining.min(65536) as usize];file.read_exact(&mut block).map_err(err)?;remaining-=block.len() as u64;
                if tx.blocking_send(Ok(axum::body::Bytes::from(block))).is_err(){break;}
            }Ok(())})();if let Err(e)=result{let _=tx.blocking_send(Err(std::io::Error::other(e)));}});
    }
    let mut r=Response::new(if head{Body::empty()}else{Body::new(MediaBody{rx,cancel,_lease:lease})});*r.status_mut()=axum::http::StatusCode::from_u16(status).unwrap();
    for(k,v)in[("content-type",crate::media::mime(&item.path).to_string()),("content-length",count.to_string()),("accept-ranges","bytes".into()),("cache-control","private, no-store".into()),("x-content-type-options","nosniff".into())]{r.headers_mut().insert(k,v.parse().unwrap());}
    if status==206{r.headers_mut().insert("content-range",format!("bytes {start}-{}/{}",start+count-1,item.size).parse().unwrap());}
    if download{let name=item.path.file_name().unwrap_or_default().to_string_lossy();let name=url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>();r.headers_mut().insert("content-disposition",format!("attachment; filename*=UTF-8''{name}").parse().unwrap());}r
}
