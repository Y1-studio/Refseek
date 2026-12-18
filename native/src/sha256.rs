//! SHA-256 compatibility wrapper using the already pinned ring CPU backend.
//! Digest bytes, full-file validation and cancellation boundaries are unchanged.
use crate::util::{Res,err};
use std::{io::Read,sync::atomic::{AtomicBool,Ordering}};

fn hex(bytes:&[u8])->String {
    const DIGITS:&[u8;16]=b"0123456789abcdef";
    let mut text=String::with_capacity(bytes.len()*2);
    for &byte in bytes{text.push(DIGITS[(byte>>4)as usize]as char);text.push(DIGITS[(byte&15)as usize]as char);}
    text
}
pub fn bytes(data:&[u8])->String{hex(ring::digest::digest(&ring::digest::SHA256,data).as_ref())}
pub fn reader(input:&mut impl Read,cancel:Option<&AtomicBool>,cancelled:&str)->Res<String>{
    let mut digest=ring::digest::Context::new(&ring::digest::SHA256);
    let mut block=[0u8;131072];
    loop{
        if cancel.is_some_and(|flag|flag.load(Ordering::Relaxed)){return Err(cancelled.into());}
        let n=input.read(&mut block).map_err(err)?;if n==0{break;}
        digest.update(&block[..n]);
    }
    Ok(hex(digest.finish().as_ref()))
}

/// Explicit manual compatibility exercise; independent RustCrypto reference.
pub fn manual_check()->Res<serde_json::Value>{
    use sha2::{Digest,Sha256};
    if bytes(b"")!="e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        ||bytes(b"abc")!="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"{
        return Err("SHA-256 known vector changed".into());
    }
    struct Fragments<'a>{data:&'a[u8],step:usize}
    impl Read for Fragments<'_>{fn read(&mut self,out:&mut[u8])->std::io::Result<usize>{
        let n=out.len().min(self.step).min(self.data.len());out[..n].copy_from_slice(&self.data[..n]);self.data=&self.data[n..];Ok(n)
    }}
    let mut cases=0;
    for size in [0,1,55,56,63,64,65,127,128,129,131071,131072,131073,1024*1024+17]{
        let data=(0..size).map(|i|(i as u32).wrapping_mul(73).wrapping_add(29)as u8).collect::<Vec<_>>();
        let expected=format!("{:x}",Sha256::digest(&data));
        if bytes(&data)!=expected{return Err("SHA-256 byte digest changed".into());}
        for step in [1,7,63,64,65,1024,131072]{
            if reader(&mut Fragments{data:&data,step},None,"")?!=expected{return Err("Fragmented SHA-256 stream changed".into());}cases+=1;
        }
    }
    struct NeverRead;
    impl Read for NeverRead{fn read(&mut self,_:&mut[u8])->std::io::Result<usize>{Err(std::io::Error::other("forced read error"))}}
    let cancel=AtomicBool::new(true);
    if reader(&mut NeverRead,Some(&cancel),"cancelled").err().as_deref()!=Some("cancelled")
        ||reader(&mut NeverRead,None,"").err().as_deref()!=Some("forced read error"){
        return Err("SHA-256 cancellation/read-error behavior changed".into());
    }
    struct CancelDuring<'a>(&'a AtomicBool);
    impl Read for CancelDuring<'_>{fn read(&mut self,out:&mut[u8])->std::io::Result<usize>{out[..64].fill(7);self.0.store(true,Ordering::Relaxed);Ok(64)}}
    cancel.store(false,Ordering::Relaxed);
    if reader(&mut CancelDuring(&cancel),Some(&cancel),"cancelled during read").err().as_deref()!=Some("cancelled during read"){
        return Err("SHA-256 stream ignored cancellation".into());
    }
    Ok(serde_json::json!({"passed":true,"known_vectors":2,"fragmented_stream_cases":cases,"reference":"sha2 0.10.9","cancel_before_read":true,"cancel_between_blocks":true,"read_error_preserved":true}))
}
