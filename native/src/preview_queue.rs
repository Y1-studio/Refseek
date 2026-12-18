//! Bounded preview workers. One lane remains available for references/viewers.
use std::{collections::VecDeque,sync::{Arc,Condvar,Mutex},thread};
struct Jobs<T>{urgent:VecDeque<T>,normal:VecDeque<T>,closed:bool}
pub struct Pool<T>{shared:Arc<(Mutex<Jobs<T>>,Condvar)>}
pub fn workers()->usize{thread::available_parallelism().map_or(2,usize::from).clamp(2,4)}
impl<T:Send+'static> Pool<T>{
    pub fn start<F:FnMut(T)+'static>(count:usize,factory:impl Fn()->F+Send+Sync+'static)->Self{
        let shared=Arc::new((Mutex::new(Jobs{urgent:VecDeque::new(),normal:VecDeque::new(),closed:false}),Condvar::new()));
        let factory=Arc::new(factory);
        for lane in 0..count.clamp(2,4){let shared=shared.clone();let factory=factory.clone();thread::spawn(move||{let mut work=factory();loop{
            let job={let(lock,ready)=&*shared;let Ok(mut jobs)=lock.lock()else{return;};loop{
                if jobs.closed{return;}
                if let Some(job)=jobs.urgent.pop_front(){break job;}
                if lane!=0{if let Some(job)=jobs.normal.pop_front(){break job;}}
                jobs=match ready.wait(jobs){Ok(jobs)=>jobs,Err(_)=>return};
            }};work(job);
        }});}Self{shared}
    }
    pub fn push(&self,job:T,urgent:bool)->bool{
        let(lock,ready)=&*self.shared;let Ok(mut jobs)=lock.lock()else{return false;};
        if jobs.closed||jobs.urgent.len()+jobs.normal.len()>=24{return false;}
        if urgent{jobs.urgent.push_back(job);}else{jobs.normal.push_back(job);}ready.notify_all();true
    }
    pub fn clear(&self){if let Ok(mut jobs)=self.shared.0.lock(){jobs.urgent.clear();jobs.normal.clear();}}
    pub fn clear_urgent(&self)->Vec<T>{self.shared.0.lock().map(|mut jobs|jobs.urgent.drain(..).collect()).unwrap_or_default()}
}
impl<T> Drop for Pool<T>{fn drop(&mut self){let(lock,ready)=&*self.shared;if let Ok(mut jobs)=lock.lock(){jobs.closed=true;jobs.urgent.clear();jobs.normal.clear();ready.notify_all();}}}
