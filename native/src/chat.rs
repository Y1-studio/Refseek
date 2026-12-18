//! Native conversation UI, modeled on Local Chat Studio's explicit Send/Retry/selection flow.
//! Reasoning has its own field and can never be returned as a search selection.
use crate::{util::*,network::{Client,StreamControl},paste};
use eframe::egui::{self,RichText};
use serde::{Serialize,Deserialize};
use serde_json::{Value,json};
use base64::Engine as _;
use std::{collections::{HashMap,HashSet},path::{Path,PathBuf},sync::{Arc,mpsc},thread};

#[derive(Clone,Serialize,Deserialize)]
pub struct Attachment {pub path:PathBuf,pub hash:String,pub page:Option<u32>,pub session:Option<String>,pub name:String,#[serde(default)]pub remote:Option<String>}
impl Attachment {
    pub fn source(path:&Path,page:Option<u32>,session:Option<String>)->Res<Self>{
        let path=canonical(path)?;let name=format!("{}{}",path.file_name().unwrap_or_default().to_string_lossy(),page.map(|p|format!(" · page {p}")).unwrap_or_default());
        Ok(Self{hash:file_hash(&path)?,path,page,session,name,remote:None})
    }
    pub fn remote(connection:&crate::network::Remote,path:&Path,page:Option<u32>)->Res<Self>{
        let image=connection.client.image(path,page,true)?.0;
        Ok(Self{path:path.into(),hash:hash(image.to_rgba8().as_raw()),page,session:None,
            name:format!("{}{}",path.file_name().unwrap_or_default().to_string_lossy(),page.map(|p|format!(" · page {p}")).unwrap_or_default()),remote:Some(connection.client.base.clone())})
    }
    fn image(&self,session:&str,connection:Option<&crate::network::Remote>)->Res<image::DynamicImage>{
        if let Some(server)=&self.remote {
            let connection=connection.filter(|c|&c.client.base==server).ok_or("Reconnect to this attachment's original library server")?;
            let image=connection.client.image(&self.path,self.page,true)?.0;
            if hash(image.to_rgba8().as_raw())!=self.hash{return Err(format!("{}: remote source changed; reattach explicitly",self.name));}return Ok(image);
        }
        self.available(session)?;
        if let Some(page)=self.page{Ok(crate::pdf::PreviewRenderer::default().render(&self.path,page,1600)?.0)}else{crate::rpc::decoded(&self.path)}
    }
    fn available(&self,session:&str)->Res<()> {
        if self.session.as_deref().is_some_and(|s|s!=session){return Err(format!("{}: pasted photo unavailable after restart",self.name));}
        if file_hash(&self.path)?!=self.hash{return Err(format!("{}: source changed; reattach it explicitly",self.name));}Ok(())
    }
    fn content(&self,session:&str,connection:Option<&crate::network::Remote>)->Res<Value>{
        let image=self.image(session,connection)?;
        // Preserve the complete image. Bound transport size without cropping.
        let image=image.resize(1600,1600,image::imageops::FilterType::Triangle);
        let mut out=std::io::Cursor::new(Vec::new());image.write_to(&mut out,image::ImageFormat::Png).map_err(err)?;
        Ok(json!({"type":"image_url","image_url":{"url":format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(out.into_inner()))}}))
    }
}
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct Reply {
    pub text:String,pub reasoning:String,pub finish:String,pub stopped:bool,
    // Preserve saved reply metadata from the answer-picker experiment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    question: Option<Value>,
}
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct Message {pub role:String,pub text:String,pub attachments:Vec<Attachment>,pub replies:Vec<Reply>,pub version:usize}
impl Message {fn final_text(&self)->&str{if self.role=="assistant"{self.replies.get(self.version).map(|r|r.text.as_str()).unwrap_or("")}else{&self.text}}}
#[derive(Clone,Serialize,Deserialize)]
struct Conversation {id:u128,title:String,messages:Vec<Message>}
#[derive(Clone,Serialize,Deserialize)]
struct Profile {name:String,instructions:String}
#[derive(Clone,Serialize,Deserialize)]
#[serde(default)]
pub struct Controls {
    pub server:String,pub model:String,stream:bool,thinking:bool,reply_limit:usize,
    model_sampling:bool,temperature:f64,top_p:f64,top_k:usize,min_p:f64,repeat_penalty:f64,repeat_last_n:i64,
    seed:i64,frequency_penalty:f64,presence_penalty:f64,stops:String,
    custom:bool,template:String,system_start:String,system_end:String,user_start:String,user_end:String,
    assistant_start:String,assistant_end:String,assistant_gen:String,
}
impl Default for Controls {fn default()->Self{Self{server:"http://127.0.0.1:5001".into(),model:String::new(),stream:true,thinking:false,reply_limit:0,
    model_sampling:false,temperature:1.0,top_p:0.95,top_k:64,min_p:0.05,repeat_penalty:1.,repeat_last_n:64,seed:-1,frequency_penalty:0.,presence_penalty:0.,stops:"[]".into(),
    custom:false,template:"Custom".into(),system_start:"<|im_start|>system\n".into(),system_end:"<|im_end|>\n".into(),
    user_start:"<|im_start|>user\n".into(),user_end:"<|im_end|>\n".into(),assistant_start:"<|im_start|>assistant\n".into(),assistant_end:"<|im_end|>\n".into(),assistant_gen:String::new()}}}
#[derive(Serialize,Deserialize)]
#[serde(default)]
struct Saved {conversations:Vec<Conversation>,active:usize,controls:Controls,profiles:Vec<Profile>,profile:usize}
#[derive(Deserialize)]
struct LauncherConfiguration {controls:Controls,profiles:Vec<Profile>,profile:usize}
impl Default for Saved {fn default()->Self{Self{conversations:vec![],active:0,controls:Controls::default(),profiles:vec![Profile{name:"Default".into(),instructions:"Describe photos and help compose reference-search prompts. Respond conversationally.".into()}],profile:0}}}
#[derive(Clone,Default)]
pub struct Metadata {pub model:String,pub context:usize,pub vision:bool,pub template:String,pub reply_limit:usize}
pub fn metadata(controls:&Controls)->Res<Metadata>{
    let client=Client::new_chat(&controls.server)?;
    let models:Value=serde_json::from_slice(&client.raw("GET","/v1/models?autoload=false",None)?.0).map_err(err)?;
    let rows=models["data"].as_array().ok_or("Server reports no models")?;
    let row=if !controls.model.trim().is_empty(){rows.iter().find(|m|m["id"]==controls.model)}else{
        rows.iter().find(|m|m["status"]["value"]=="loaded").or_else(||if rows.len()==1{rows.first()}else{None})
    }.ok_or("Choose the already loaded model in Desktop Server > AI chat settings")?;
    let model=row["id"].as_str().ok_or("Invalid model metadata")?;
    let route=format!("/props?autoload=false&model={}",url::form_urlencoded::byte_serialize(model.as_bytes()).collect::<String>());
    let props:Value=serde_json::from_slice(&client.raw("GET",&route,None)?.0).map_err(err)?;
    let context=props["default_generation_settings"]["n_ctx"].as_u64().or_else(||props["n_ctx"].as_u64()).or_else(||row["meta"]["n_ctx"].as_u64()).unwrap_or(0) as usize;
    if context==0{return Err("Server did not report its allocated runtime context".into());}
    Ok(Metadata{model:row["id"].as_str().unwrap_or("").into(),context,vision:props["modalities"]["vision"].as_bool().unwrap_or(false),
        template:props["chat_template"].as_str().unwrap_or("").into(),reply_limit:props["default_generation_settings"]["params"]["max_tokens"].as_u64().or_else(||props["default_generation_settings"]["params"]["n_predict"].as_u64()).unwrap_or(0) as usize})
}

/// Conservatively split known thought-channel markers before any selection is possible.
/// With an opening thought marker and no closing final marker, all remaining text is reasoning.
pub fn split_reply(text:&str,reasoning:&str)->Reply {
    let mut remaining=text.replace("<|think|><|channel>thought","<|channel>thought");
    let mut thought=reasoning.to_string();let mut answer=String::new();
    let markers=[("<think>",vec!["</think>"]), ("<|think|>",vec!["<think|>","<channel|>","<|channel>final"]),
        ("<|channel>thought",vec!["<channel|>","<|channel>final"]),("<|channel|>analysis",vec!["<|channel|>final"])];
    loop {
        let found=markers.iter().filter_map(|(open,closes)|remaining.find(open).map(|at|(at,*open,closes))).min_by_key(|f|f.0);
        let Some((at,open,closes))=found else{answer.push_str(&remaining);break;};
        answer.push_str(&remaining[..at]);let rest=&remaining[at+open.len()..];
        if let Some((end,close))=closes.iter().filter_map(|close|rest.find(close).map(|end|(end,*close))).min_by_key(|f|f.0){thought.push_str(&rest[..end]);remaining=rest[end+close.len()..].to_string();}
        else{thought.push_str(rest);break;}
    }
    Reply{text:answer.replace("<|channel>final","").replace("<|channel|>final","").replace("<think|>",""),reasoning:thought,..Default::default()}
}

enum Event {Metadata(Res<Metadata>),Delta(String,String),Snapshot(String,String),Done(Res<String>),Photo(String,Res<egui::ColorImage>)}
pub enum AttachAction {Reference,Selected,File,Paste}
pub struct Chat {
    formatting:crate::chat_format::Cache,
    configuration_path:PathBuf,configuration_hash:String,configuration_at:std::time::Instant,configured:bool,
    saved:Saved,path:PathBuf,pub open:bool,pub popped:bool,pub busy:bool,
    pub composer:String,pub attachments:Vec<Attachment>,pub attach_action:Option<AttachAction>,
    pub connection:Option<crate::network::Remote>,
    pub meta:Option<Metadata>,pub error:Option<String>,pub omitted:usize,
    rx:mpsc::Receiver<Event>,tx:mpsc::Sender<Event>,control:Option<Arc<StreamControl>>,
    target:Option<(usize,usize,usize)>,raw_text:String,raw_thought:String,selection:Option<(usize,String)>,
    editing:Option<usize>,skip_missing:bool,checking:bool,dirty:bool,
    photos:HashMap<String,egui::TextureHandle>,photo_requests:HashSet<String>,photo_rx:Vec<(String,Res<egui::ColorImage>)>,preview:Option<Attachment>,
}
impl Chat {
    pub fn screenshot_fixture(&mut self){
        self.open=true;
        self.saved.conversations[self.saved.active].title="Photo search assistance".into();
        self.saved.conversations[self.saved.active].messages=vec![
            Message{role:"user".into(),text:"Help describe this photo for a reference search.".into(),..Default::default()},
            Message{role:"assistant".into(),replies:vec![Reply{text:"# Reference description

- **Appearance:** Long cyan hair and *flowing sleeves*.
- **Pose:** Raised arms in warm afternoon light.

Try selecting a phrase to add it as a Want prompt.

`Full-frame image`".into(),reasoning:"This separate field is never eligible for selection-to-search.".into(),finish:"stop".into(),..Default::default()}],..Default::default()}];
    }
    pub fn new(home:&Path)->Self {
        let path=home.join("data/chat/conversations.json");let saved=read_json::<Saved>(&path).unwrap_or_default();let(tx,rx)=mpsc::channel();
        let mut chat=Self{formatting:Default::default(),saved,path,open:false,popped:false,busy:false,composer:String::new(),attachments:vec![],attach_action:None,connection:None,meta:None,error:None,omitted:0,
            configuration_path:home.join("data/chat/configuration.json"),configuration_hash:String::new(),configuration_at:std::time::Instant::now()-std::time::Duration::from_secs(2),configured:false,
            rx,tx,control:None,target:None,raw_text:String::new(),raw_thought:String::new(),selection:None,editing:None,skip_missing:false,checking:false,dirty:false,
            photos:HashMap::new(),photo_requests:HashSet::new(),photo_rx:vec![],preview:None};
        if chat.saved.conversations.is_empty(){chat.new_conversation();}
        chat.saved.active=chat.saved.active.min(chat.saved.conversations.len()-1);
        if chat.saved.profiles.is_empty(){chat.saved.profiles=Saved::default().profiles;}
        chat.saved.profile=chat.saved.profile.min(chat.saved.profiles.len()-1);chat
    }
    pub fn attach(&mut self,attachment:Attachment){self.attachments.push(attachment);self.open=true;}
    fn new_conversation(&mut self){self.saved.conversations.push(Conversation{id:stamp(),title:"New conversation".into(),messages:vec![]});self.saved.active=self.saved.conversations.len()-1;self.selection=None;self.dirty=true;}
    pub fn save(&mut self){if self.dirty {match save_json(&self.path,&self.saved){Ok(_)=>self.dirty=false,Err(e)=>self.error=Some(format!("Could not save chat: {e}"))}}}
    pub fn stop(&mut self){if let Some(control)=&self.control{control.stop();}}
    fn check(&mut self){if self.checking||self.busy{return;}self.checking=true;let controls=self.saved.controls.clone();let tx=self.tx.clone();thread::spawn(move||{let _=tx.send(Event::Metadata(metadata(&controls)));});}
    fn refresh_configuration(&mut self){
        if self.busy||self.connection.is_some()||self.configuration_at.elapsed()<std::time::Duration::from_secs(1){return;}self.configuration_at=std::time::Instant::now();
        let result=(||->Res<(String,LauncherConfiguration)>{let bytes=std::fs::read(&self.configuration_path).map_err(err)?;let config:LauncherConfiguration=serde_json::from_slice(&bytes).map_err(err)?;
            if config.profiles.is_empty()||config.profile>=config.profiles.len()||config.controls.server.trim().is_empty(){return Err("Configure AI chat in Desktop Server > AI chat settings".into());}Ok((hash(&bytes),config))})();
        match result{Ok((stamp,config))=>{if stamp!=self.configuration_hash{self.configuration_hash=stamp;self.saved.controls=config.controls;self.saved.profiles=config.profiles;self.saved.profile=config.profile;self.configured=true;self.meta=None;self.error=None;self.check();}},Err(_)=>{self.configured=false;self.meta=None;}}
    }
    pub fn poll(&mut self){
        while let Ok(event)=self.rx.try_recv(){match event {
            Event::Photo(key,image)=>self.photo_rx.push((key,image)),
            Event::Metadata(result)=>{self.checking=false;match result{Ok(meta)=>{self.meta=Some(meta);self.error=None},Err(e)=>{self.meta=None;self.error=Some(format!("Chat offline: {e}"));}}},
            Event::Delta(text,thought)=>{self.raw_text.push_str(&text);self.raw_thought.push_str(&thought);
                if let Some((c,m,v))=self.target{let reply=split_reply(&self.raw_text,&self.raw_thought);self.saved.conversations[c].messages[m].replies[v]=reply;}},
            Event::Snapshot(text,thought)=>{self.raw_text=text;self.raw_thought=thought;if let Some((c,m,v))=self.target{self.saved.conversations[c].messages[m].replies[v]=split_reply(&self.raw_text,&self.raw_thought);}},
            Event::Done(result)=>{let stopped=self.control.as_ref().is_some_and(|c|c.cancelled.load(std::sync::atomic::Ordering::Relaxed));
                if let Some((c,m,v))=self.target{let reply=&mut self.saved.conversations[c].messages[m].replies[v];reply.stopped=stopped;
                    match result{Ok(finish)=>reply.finish=finish,Err(e)=>if !stopped{self.error=Some(e);}}}
                self.busy=false;self.control=None;self.target=None;self.dirty=true;self.save();},
        }}
    }
    fn generate_remote(&mut self,session:&str,retry:Option<usize>)->Res<()> {
        let connection=self.connection.as_ref().ok_or("Connect to the Browser host first")?.clone();let active=self.saved.active;
        if retry.is_none(){if self.composer.trim().is_empty()&&self.attachments.is_empty(){return Ok(());}if let Some(edit)=self.editing.take(){let messages=&mut self.saved.conversations[active].messages;if messages[edit].role=="assistant"{let old=messages[edit].replies.get(messages[edit].version).cloned().unwrap_or_default();messages[edit].replies.push(Reply{text:std::mem::take(&mut self.composer),reasoning:old.reasoning,finish:"edited".into(),..Default::default()});messages[edit].version=messages[edit].replies.len()-1;}else{messages[edit].text=std::mem::take(&mut self.composer);messages[edit].attachments=std::mem::take(&mut self.attachments);}self.selection=None;self.dirty=true;self.save();return Ok(());}}
        let end=retry.unwrap_or(self.saved.conversations[active].messages.len());let mut history=self.saved.conversations[active].messages[..end].to_vec();if retry.is_none(){history.push(Message{role:"user".into(),text:self.composer.clone(),attachments:self.attachments.clone(),..Default::default()});}
        if history.last().is_none_or(|m|m.role!="user"){return Err("Retry requires an earlier user message".into());}
        let mut messages=vec![];for message in &history{let mut text=message.final_text().to_owned();let mut attachments=vec![];for attachment in &message.attachments {
            if attachment.remote.as_deref()==Some(&connection.client.base){attachments.push(json!({"type":"image","path":attachment.path,"page":attachment.page}));}
            else {match attachment.content(session,self.connection.as_ref()){Ok(content)=>attachments.push(json!({"type":"image","data_url":content["image_url"]["url"]})),Err(e)=>if self.skip_missing{text.push_str(&format!("\n[Photo unavailable: {e}]"));}else{return Err(e);}}}
        }messages.push(json!({"role":message.role,"text":text,"attachments":attachments}));}
        if messages.len()>32{messages.drain(..messages.len()-32);}
        let payload=json!({"messages":messages});let target=if let Some(index)=retry{let m=&mut self.saved.conversations[active].messages[index];m.replies.push(Reply::default());m.version=m.replies.len()-1;(active,index,m.version)}else{let c=&mut self.saved.conversations[active];if c.messages.is_empty(){c.title=self.composer.chars().take(45).collect();if c.title.is_empty(){c.title="Photo conversation".into();}}c.messages.push(history.pop().unwrap());self.composer.clear();self.attachments.clear();c.messages.push(Message{role:"assistant".into(),replies:vec![Reply::default()],..Default::default()});(active,c.messages.len()-1,0)};
        self.selection=None;self.target=Some(target);self.raw_text.clear();self.raw_thought.clear();self.busy=true;self.error=None;let control=Arc::new(StreamControl::default());self.control=Some(control.clone());let tx=self.tx.clone();self.dirty=true;self.save();
        thread::spawn(move||{let result=(||->Res<String>{let response:Value=serde_json::from_slice(&connection.client.raw("POST","/api/chat/send",Some(&payload))?.0).map_err(err)?;let id=response["id"].as_str().ok_or("Browser host did not accept the conversation")?;loop{if control.cancelled.load(std::sync::atomic::Ordering::Relaxed){let _=connection.client.raw("POST","/api/chat/stop",Some(&json!({"id":id})));return Ok("stopped".into());}let snapshot:Value=serde_json::from_slice(&connection.client.raw("GET",&format!("/api/chat/job?id={}",url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>()),None)?.0).map_err(err)?;let _=tx.send(Event::Snapshot(snapshot["text"].as_str().unwrap_or("").into(),snapshot["reasoning"].as_str().unwrap_or("").into()));if snapshot["done"].as_bool()==Some(true){if let Some(error)=snapshot["error"].as_str().filter(|s|!s.is_empty()){return Err(error.into());}return Ok(snapshot["finish"].as_str().unwrap_or("").into());}thread::sleep(std::time::Duration::from_millis(150));}})();let _=tx.send(Event::Done(result));});Ok(())
    }
    fn generate(&mut self,session:&str,retry:Option<usize>)->Res<()> {
        if self.busy{return Err("Stop the current reply first".into());}
        if self.connection.is_some(){return self.generate_remote(session,retry);}
        let meta=self.meta.clone().ok_or("Configure chat in Desktop Server > AI chat settings and refresh the connection before sending")?;
        let controls=self.saved.controls.clone();let active=self.saved.active;
        if retry.is_none(){
            if self.composer.trim().is_empty()&&self.attachments.is_empty(){return Ok(());}
            if let Some(edit)=self.editing.take(){
                let messages=&mut self.saved.conversations[active].messages;
                if messages[edit].role=="assistant" {
                    let old=messages[edit].replies.get(messages[edit].version).cloned().unwrap_or_default();
                    messages[edit].replies.push(Reply{text:std::mem::take(&mut self.composer),reasoning:old.reasoning,finish:"edited".into(),..Default::default()});
                    messages[edit].version=messages[edit].replies.len()-1;
                }else{messages[edit].text=std::mem::take(&mut self.composer);messages[edit].attachments=std::mem::take(&mut self.attachments);}
                // Edits keep history; choose Retry on the answer to generate a new version.
                self.selection=None;self.dirty=true;return Ok(());
            }
        }
        let end=retry.unwrap_or(self.saved.conversations[active].messages.len());
        let mut history=self.saved.conversations[active].messages[..end].to_vec();
        if retry.is_none(){history.push(Message{role:"user".into(),text:self.composer.clone(),attachments:self.attachments.clone(),..Default::default()});}
        if history.last().is_none_or(|m|m.role!="user"){return Err("Retry requires an earlier user message".into());}
        let instructions=self.saved.profiles[self.saved.profile].instructions.clone();
        let budget=meta.context.saturating_sub(if controls.reply_limit>0{controls.reply_limit}else{meta.reply_limit.max(1024)}).saturating_sub(instructions.len()+128);
        let estimate=|m:&Message|m.final_text().len()+m.attachments.len()*4096+64;
        let mut used=0;let mut start=history.len();
        for (i,m) in history.iter().enumerate().rev(){let cost=estimate(m);if used+cost>budget{break;}used+=cost;start=i;}
        if start==history.len(){return Err("The latest message/photos do not fit the reported context. Reduce attachments or the reply limit.".into());}
        while start<history.len()&&history[start].role!="user"{start+=1;}
        self.omitted=start;
        let mut messages=if instructions.is_empty(){vec![]}else{vec![json!({"role":"system","content":instructions})]};
        for message in &history[start..] {
            let mut content=vec![json!({"type":"text","text":message.final_text()})];
            for attachment in &message.attachments {
                match attachment.content(session,self.connection.as_ref()){Ok(image)=>content.push(image),Err(e)=>if self.skip_missing{content.push(json!({"type":"text","text":format!("[Photo unavailable: {e}]")}));}else{return Err(e);}}
            }
            if content.len()>1&&!meta.vision{return Err("The currently loaded server does not report vision support".into());}
            messages.push(json!({"role":message.role,"content":if content.len()==1{json!(message.final_text())}else{json!(content)}}));
        }
        if controls.custom&&messages.iter().any(|m|m["content"].is_array()){return Err("Custom text completion cannot send photos. Disable it explicitly to use the server's vision template; your template is preserved.".into());}
        let stops:Vec<String>=serde_json::from_str(&controls.stops).map_err(|e|format!("Stop sequences must be a JSON string array: {e}"))?;
        let mut payload=json!({"model":if controls.model.trim().is_empty(){&meta.model}else{&controls.model},"stream":controls.stream,
            "temperature":controls.temperature,"top_p":controls.top_p,"top_k":controls.top_k,"min_p":controls.min_p,"repeat_penalty":controls.repeat_penalty,
            "repeat_last_n":controls.repeat_last_n,"seed":controls.seed,"frequency_penalty":controls.frequency_penalty,"presence_penalty":controls.presence_penalty,"stop":stops,
            "autoload":false,"chat_template_kwargs":{"enable_thinking":controls.thinking},"reasoning_format":"deepseek"});
        if controls.reply_limit>0{payload["max_tokens"]=json!(controls.reply_limit);}
        if !controls.thinking{payload["reasoning_effort"]=json!("none");}
        let route=if controls.custom{
            let mut prompt=String::new();for m in &messages {let(start,end)=match m["role"].as_str(){Some("system")=>(&controls.system_start,&controls.system_end),Some("user")=>(&controls.user_start,&controls.user_end),_=>(&controls.assistant_start,&controls.assistant_end)};
                prompt.push_str(start);prompt.push_str(m["content"].as_str().unwrap_or(""));prompt.push_str(end);}
            prompt.push_str(if controls.assistant_gen.is_empty(){&controls.assistant_start}else{&controls.assistant_gen});payload["prompt"]=json!(prompt);"/v1/completions"
        }else{payload["messages"]=json!(messages);"/v1/chat/completions"};
        if controls.model_sampling {
            for key in crate::chat_config::SAMPLING_KEYS { payload.as_object_mut().unwrap().remove(*key); }
        }
        let client=Client::new_chat(&controls.server)?;
        let target=if let Some(index)=retry {
            let message=&mut self.saved.conversations[active].messages[index];message.replies.push(Reply::default());message.version=message.replies.len()-1;(active,index,message.version)
        }else{
            let conversation=&mut self.saved.conversations[active];if conversation.messages.is_empty(){conversation.title=self.composer.chars().take(45).collect();if conversation.title.is_empty(){conversation.title="Photo conversation".into();}}
            conversation.messages.push(history.pop().unwrap());self.composer.clear();self.attachments.clear();
            conversation.messages.push(Message{role:"assistant".into(),replies:vec![Reply::default()],..Default::default()});(active,conversation.messages.len()-1,0)
        };
        self.selection=None;self.target=Some(target);self.raw_text=if controls.custom&&controls.assistant_gen.ends_with("<|channel>thought"){"<|channel>thought".into()}else{String::new()};self.raw_thought.clear();self.busy=true;self.error=None;
        let control=Arc::new(StreamControl::default());self.control=Some(control.clone());let tx=self.tx.clone();
        self.dirty=true;self.save();
        thread::spawn(move||{
            let mut pending=Vec::new();let mut complete=Vec::new();let mut finish=String::new();let mut saw_event=false;
            let result=client.stream(route,&payload,control,|bytes|{
                if !controls.stream{complete.extend_from_slice(bytes);return Ok(());}
                pending.extend_from_slice(bytes);if pending.len()>4*1024*1024{return Err("Malformed chat stream".into());}
                while let Some(end)=pending.iter().position(|b|*b==b'\n') {
                    let line=pending.drain(..=end).collect::<Vec<_>>();let line=std::str::from_utf8(&line).map_err(err)?.trim();
                    if let Some(data)=line.strip_prefix("data:"){let data=data.trim();if data=="[DONE]"{continue;}
                        let value:Value=serde_json::from_str(data).map_err(err)?;saw_event=true;if value.get("error").is_some(){return Err("The chat server reported a generation error".into());}
                        let choice=&value["choices"][0];let delta=&choice["delta"];
                        let text=delta["content"].as_str().or_else(||choice["text"].as_str()).unwrap_or("");let thought=delta["reasoning_content"].as_str().unwrap_or("");
                        if let Some(reason)=choice["finish_reason"].as_str(){finish=reason.into();}let _=tx.send(Event::Delta(text.into(),thought.into()));
                    }
                }Ok(())
            }).and_then(|_|{
                if controls.stream&&!saw_event{return Err("The server did not return an SSE stream. Ask the launcher operator to turn Streaming off.".into());}
                if !controls.stream{let value:Value=serde_json::from_slice(&complete).map_err(err)?;let choice=&value["choices"][0];let message=&choice["message"];
                    let text=message["content"].as_str().or_else(||choice["text"].as_str()).unwrap_or("");let thought=message["reasoning_content"].as_str().unwrap_or("");
                    finish=choice["finish_reason"].as_str().unwrap_or("").into();let _=tx.send(Event::Delta(text.into(),thought.into()));}
                Ok(finish)
            });let _=tx.send(Event::Done(result));
        });Ok(())
    }
    pub fn ui(&mut self,ui:&mut egui::Ui,cache:Option<&paste::Cache>)->Option<String>{
        use crate::approved_ui as skin;
        egui::Frame::new().fill(skin::face(ui))
            .stroke(egui::Stroke::new(1.,skin::EDGE)).inner_margin(10)
            .show(ui, |ui|self.workspace(ui,cache)).inner
    }
    fn workspace(&mut self,ui:&mut egui::Ui,cache:Option<&paste::Cache>)->Option<String>{
        use crate::approved_ui as skin;
        let width=(ui.clip_rect().right()-ui.cursor().left()).min(ui.available_width()).max(0.);
        ui.set_width(width);
        let session=cache.map(|c|c.session.as_str()).unwrap_or("");let mut send_selection=None;
        let trace=|ui:&egui::Ui,section:&str|{if std::env::args().any(|a|a=="--chat-layout-check"){crate::debug_event!("chat_layout",json!({"section":section,"right":ui.min_rect().max.x,"allowed":ui.max_rect().max.x}));}};
        for (key,image) in self.photo_rx.drain(..){match image{Ok(image)=>{self.photo_requests.remove(&key);while self.photos.len()>=24||self.photos.values().map(|t|t.size()[0]*t.size()[1]*4).sum::<usize>()>32*1024*1024{if let Some(old)=self.photos.keys().next().cloned(){self.photos.remove(&old);}else{break;}}self.photos.insert(key.clone(),ui.ctx().load_texture(&key,image,egui::TextureOptions::LINEAR));},Err(e)=>self.error=Some(e)}}
        let title_fill=if skin::pinboard(ui){skin::paper(ui)}else{skin::BLUE};
        let title_text=if skin::pinboard(ui){skin::ink(ui)}else{egui::Color32::WHITE};
        egui::Frame::new().fill(title_fill).inner_margin(egui::Margin::symmetric(8,6)).show(ui,|ui|{
            let title=||egui::Label::new(RichText::new("Photo Chat").color(title_text).strong());
            let compact=ui.available_width()<skin::size(ui)*19.;
            if compact{ui.add(title().wrap());}
            ui.horizontal(|ui|{
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if skin::button(ui,"Close",false,true,true).clicked(){self.open=false;self.popped=false;}
                    if skin::button(ui,if self.popped{"Dock"}else{"Pop out"},false,true,true).clicked(){self.popped=!self.popped;}
                    if !compact{ui.with_layout(egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.add(title().truncate());});}
                });
            });
        });
        trace(ui,"heading");
        self.refresh_configuration();
        let show_label=ui.available_width()>skin::size(ui)*25.;
        if !show_label{ui.small("Conversation");}
        ui.horizontal(|ui|{
            if show_label{ui.small("Conversation");}
            let button_space=skin::button_width(ui,"New")+ui.spacing().item_spacing.x+16.;
            let combo_width=(ui.available_width()-button_space).max(36.);
            ui.allocate_ui_with_layout(egui::vec2(combo_width,0.),egui::Layout::left_to_right(egui::Align::Center),|ui|{
                ui.set_width(combo_width);
                ui.add_enabled_ui(!self.busy,|ui|{
                    egui::ComboBox::from_id_salt("conversation").width(combo_width).wrap_mode(egui::TextWrapMode::Truncate)
                        .selected_text(&self.saved.conversations[self.saved.active].title).show_ui(ui,|ui|{
                        for(i,c)in self.saved.conversations.iter().enumerate(){if ui.selectable_value(&mut self.saved.active,i,&c.title).changed(){self.selection=None;self.composer.clear();self.attachments.clear();self.editing=None;self.dirty=true;}}
                    });
                });
            });
            if skin::button(ui,"New",false,!self.busy,true).clicked(){
                self.new_conversation();self.composer.clear();self.attachments.clear();self.editing=None;
            }
        });
        trace(ui,"conversation");
        let mut retry=None;let mut edit=None;
        let mut body_font = egui::TextStyle::Body.resolve(ui.style());
        let mut input_font = skin::input_font(ui);
        let mut reply_font = egui::FontId::proportional(ui.text_style_height(&egui::TextStyle::Body).max(20.));
        if ui.ctx().data(|data| data.get_temp::<bool>(egui::Id::new("pixel-input-font"))) == Some(true) {
            let family = egui::FontFamily::Name("refseek-pixel-mixed".into());
            body_font.family = family.clone();
            input_font.family = family.clone();
            reply_font.family = family;
        }
        let visible_height=ui.available_height().min((ui.ctx().content_rect().bottom()-ui.cursor().top()-20.).max(0.));
        let height=(visible_height-ui.text_style_height(&egui::TextStyle::Body)*10.5-54.).max(105.);
        egui::Frame::new().fill(skin::paper(ui)).stroke(egui::Stroke::new(1.,skin::EDGE)).inner_margin(8).show(ui,|ui|{
        let scroll=egui::ScrollArea::vertical().id_salt("chat-history").max_height(height).min_scrolled_height(height).auto_shrink([false,false]).stick_to_bottom(true).show(ui,|ui|{
            if self.saved.conversations[self.saved.active].messages.is_empty(){
                let width=ui.available_width().min(580.);
                ui.add_space(((height-ui.text_style_height(&egui::TextStyle::Body)*6.)/2.).max(0.));
                ui.vertical_centered(|ui|{ui.allocate_ui_with_layout(egui::vec2(width,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
                    ui.heading("A place to work with your images.");
                    ui.label("Attach a reference, a search result or a PDF page, then ask a question.");
                    ui.label("Select part of a final answer to add it to Want.");
                });});
            }
            for (index,message) in self.saved.conversations[self.saved.active].messages.iter_mut().enumerate(){
                ui.push_id(index,|ui|{egui::Frame::group(ui.style()).show(ui,|ui|{
                    ui.label(RichText::new(&message.role).strong());
                    for attachment in &message.attachments{ui.small(format!("Photo: {}{}",attachment.name,if attachment.session.as_deref().is_some_and(|s|s!=session){" · unavailable after restart"}else if attachment.remote.is_some(){" · library reference"}else if !attachment.path.exists(){" · missing source"}else{""}));
                        if photo(ui,attachment,session,self.connection.as_ref(),180,&mut self.photos,&mut self.photo_requests,&self.tx){self.preview=Some(attachment.clone());}}
                    if message.role=="assistant" {
                        if let Some(reply)=message.replies.get(message.version){
                            if !reply.reasoning.is_empty(){egui::CollapsingHeader::new("Reasoning").show(ui,|ui|{ui.small("Not included in search");ui.add(egui::Label::new(&reply.reasoning).selectable(false).wrap());});}
                            let formatted=self.formatting.get(&reply.text);let selectable=!(self.busy&&self.target.is_some_and(|(_,m,_)|m==index));
                            if let Some(text)=crate::chat_format::show(ui,&formatted,&reply_font,ui.id().with(("final-answer",index,message.version)),selectable){self.selection=Some((index,text));}
                            if reply.stopped{ui.small("Stopped · partial reply kept");}if reply.finish=="length"{ui.small("Reply limit reached. Increase the limit or Retry.");}
                            if reply.text.trim().is_empty()&&!self.busy{ui.small("No final answer. Try disabling Thinking or increasing the reply limit.");}
                        }
                        ui.add_enabled_ui(!self.busy,|ui|{ui.horizontal_wrapped(|ui|{
                            if ui.button("Retry").clicked(){retry=Some(index);}
                            if message.replies.len()>1{if ui.add_enabled(message.version>0,egui::Button::new("Previous answer")).clicked(){message.version-=1;self.selection=None;self.dirty=true;}
                                ui.small(format!("{} / {}",message.version+1,message.replies.len()));
                                if ui.add_enabled(message.version+1<message.replies.len(),egui::Button::new("Next answer")).clicked(){message.version+=1;self.selection=None;self.dirty=true;}}
                            let selected=self.selection.as_ref().filter(|(m,_)|*m==index).map(|(_,s)|s.clone());
                            if ui.add_enabled(selected.is_some(),egui::Button::new("Add to Want")).on_hover_text("Add the selected final-answer text to Want without searching").clicked(){send_selection=selected;}
                        });});
                    }else{ui.label(RichText::new(&message.text).font(body_font.clone()));}
                    ui.horizontal_wrapped(|ui|{if ui.button("Copy").clicked(){ui.ctx().copy_text(message.final_text().into());}
                        if ui.add_enabled(!self.busy,egui::Button::new("Edit")).clicked(){edit=Some(index);}});
                });});
            }
        });skin::scroll_chrome(ui,&scroll);});
        trace(ui,"history");
        if let Some(index)=edit{let m=&self.saved.conversations[self.saved.active].messages[index];self.composer=m.final_text().into();self.attachments=m.attachments.clone();self.editing=Some(index);}
        if self.editing.is_some(){ui.label("Editing message; save keeps existing answers. Retry to generate a new answer version.");if ui.button("Cancel edit").clicked(){self.editing=None;self.composer.clear();self.attachments.clear();}}
        if !self.attachments.is_empty(){egui::CollapsingHeader::new(format!("{} attached photos",self.attachments.len())).show(ui,|ui|{egui::ScrollArea::vertical().id_salt("chat-pending-photos").max_height(160.).show(ui,|ui|{for i in (0..self.attachments.len()).rev(){ui.horizontal_wrapped(|ui|{ui.label(&self.attachments[i].name);if ui.small_button("Remove").clicked(){self.attachments.remove(i);}});
            if let Some(attachment)=self.attachments.get(i){if photo(ui,attachment,session,self.connection.as_ref(),180,&mut self.photos,&mut self.photo_requests,&self.tx){self.preview=Some(attachment.clone());}}}
        });});}
        ui.separator();
        if ui.available_width()>skin::size(ui)*15. {
            ui.horizontal(|ui|{ui.small("Message");ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.small("Ctrl + Enter to send");});});
        } else {
            ui.horizontal_wrapped(|ui|{ui.small("Message");ui.small("Ctrl + Enter to send");});
        }
        let response=ui.add(egui::TextEdit::multiline(&mut self.composer).hint_text("Ask about a photo…")
            .font(input_font).background_color(skin::paper(ui)).desired_width(ui.available_width()).desired_rows(3));
        ui.horizontal_wrapped(|ui|{
            ui.small("Attach");
            for(label,action)in[("Reference",AttachAction::Reference),("Result / PDF page",AttachAction::Selected),("Image file",AttachAction::File),("Paste",AttachAction::Paste)]{
                if skin::button(ui,label,false,!self.busy,true).clicked(){self.attach_action=Some(action);}
            }
        });
        trace(ui,"composer");
        ui.checkbox(&mut self.skip_missing,"Text only for unavailable old photos");
        if response.has_focus()&&ui.input(|i|i.modifiers.ctrl&&i.key_pressed(egui::Key::V)){
            if let (Some(cache),Ok(image))=(cache,paste::clipboard_image()){
                match cache.save(&image).and_then(|path|Attachment::source(&path,None,Some(cache.session.clone()))){Ok(attachment)=>self.attachments.push(attachment),Err(e)=>self.error=Some(e)}
            }
        }
        let shortcut=response.has_focus()&&ui.input(|i|i.modifiers.ctrl&&i.key_pressed(egui::Key::Enter));
        let mut send=false;
        ui.horizontal(|ui|{
            if self.busy{ui.spinner();ui.small("Receiving reply…");}
            else if ui.available_width()>skin::size(ui)*25.{ui.small("Attachments are sent only on Send.");}
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                if skin::primary(ui,if self.editing.is_some(){"Save edit"}else{"Send"},!self.busy).clicked()||(!self.busy&&shortcut){send=true;}
                if skin::button(ui,"Stop",false,self.busy,true).clicked(){self.stop();}
            });
        });
        if let Some(error)=&self.error{ui.colored_label(ui.visuals().error_fg_color,error);}
        if self.omitted>0{ui.small(format!("{} older messages omitted from this request.",self.omitted));}
        egui::CollapsingHeader::new("Connection").show(ui,|ui|{
            ui.small("AI settings are managed in Desktop Server > AI chat settings.");
            if self.connection.is_none()&&skin::button(ui,"Refresh connection",false,self.configured&&!self.busy&&!self.checking,true).clicked(){self.check();}
            if let Some(meta)=&self.meta{ui.small(format!("{} · {} tokens · vision {}",meta.model,meta.context,if meta.vision{"yes"}else{"no"}));}
        });
        if let Some(index)=retry{if let Err(error)=self.generate(session,Some(index)){self.error=Some(error);}}
        if send{if let Err(error)=self.generate(session,None){self.error=Some(error);}}
        if let Some(attachment)=self.preview.clone(){let mut open=true;egui::Window::new("Chat photo").open(&mut open).resizable(true).show(ui.ctx(),|ui|{ui.label(&attachment.name);photo(ui,&attachment,session,self.connection.as_ref(),1400,&mut self.photos,&mut self.photo_requests,&self.tx);});if !open{self.preview=None;}}
        trace(ui,"send");self.save();send_selection
    }

}
fn photo(ui:&mut egui::Ui,attachment:&Attachment,session:&str,connection:Option<&crate::network::Remote>,side:u32,textures:&mut HashMap<String,egui::TextureHandle>,requests:&mut HashSet<String>,tx:&mpsc::Sender<Event>)->bool{
    if attachment.session.as_deref().is_some_and(|s|s!=session)||(attachment.remote.is_none()&&!attachment.path.is_file()){return false;}
    let key=format!("{}:{:?}:{side}",attachment.hash,attachment.page);
    if let Some(texture)=textures.get(&key){let original=texture.size_vec2();let factor=(ui.available_width()/original.x).min(if side>512{600./original.y}else{1.});
        let response=ui.add(egui::Image::new((texture.id(),original*factor)).tint(egui::Color32::TRANSPARENT).sense(egui::Sense::click()));crate::pixel_ui::preserve_image(ui,response.rect,texture.id());return response.clicked();}
    let rect=egui::Rect::from_min_size(ui.next_widget_position(),egui::vec2(150.,100.));
    if ui.is_rect_visible(rect)&&requests.len()<128&&requests.insert(key.clone()){
        let attachment=attachment.clone();let session=session.to_string();let tx=tx.clone();let key=key.clone();let connection=connection.cloned();
        thread::spawn(move||{let image=(||->Res<egui::ColorImage>{
            let image=attachment.image(&session,connection.as_ref())?;
            let image=image.resize(side,side,image::imageops::FilterType::Triangle).to_rgba8();Ok(egui::ColorImage::from_rgba_unmultiplied([image.width() as usize,image.height() as usize],&image))})();let _=tx.send(Event::Photo(key,image));});
    }
    ui.small("Photo preview pending / unavailable");if ui.small_button("Retry photo preview").clicked(){requests.remove(&key);}false
}
impl Drop for Chat {fn drop(&mut self){self.stop();self.dirty=true;self.save();}}

/// Opt-in manual protocol exercise. The supplied endpoint is an isolated fixture,
/// never the user's live chat server; only boolean evidence is written.
pub fn manual_check(home:&Path,endpoint:&str,assets:&Path)->Res<Value>{
    use std::time::{Duration,Instant};
    let cache=paste::Cache::new(home)?;let mut chat=Chat::new(home);
    chat.saved.controls.server=endpoint.into();chat.meta=Some(metadata(&chat.saved.controls)?);
    let source=assets.join("validation/b01-001.jpg");
    let image=crate::rpc::decoded(&source)?;let pasted=cache.save(&image)?;
    chat.attach(Attachment::source(&source,None,None)?);
    chat.attach(Attachment::source(&pasted,None,Some(cache.session.clone()))?);
    chat.composer="Describe the photo".into();chat.generate(&cache.session,None)?;
    let wait=|chat:&mut Chat|->Res<()>{let end=Instant::now()+Duration::from_secs(30);while chat.busy&&Instant::now()<end{chat.poll();thread::sleep(Duration::from_millis(20));}if chat.busy{return Err("Chat fixture timed out".into());}if let Some(e)=&chat.error{return Err(e.clone());}Ok(())};
    wait(&mut chat)?;
    let reply=chat.saved.conversations[chat.saved.active].messages.last().unwrap().replies[0].clone();
    if reply.text!="Final courtyard description"||reply.reasoning!="Private thought"{return Err("Reasoning/final stream separation failed".into());}
    chat.generate(&cache.session,Some(1))?;wait(&mut chat)?;
    if chat.saved.conversations[chat.saved.active].messages[1].replies.len()!=2{return Err("Retry did not retain answer versions".into());}
    chat.saved.controls.custom=true;chat.composer="Custom photo rejection".into();chat.attachments.push(Attachment::source(&source,None,None)?);
    if !chat.generate(&cache.session,None).is_err_and(|e|e.contains("Custom text completion")){return Err("Custom mode silently accepted photos".into());}
    chat.saved.controls.custom=false;chat.attachments.clear();chat.composer="Slow reply for Stop".into();chat.generate(&cache.session,None)?;
    thread::sleep(Duration::from_millis(200));chat.stop();let end=Instant::now()+Duration::from_secs(5);
    while chat.busy&&Instant::now()<end{chat.poll();thread::sleep(Duration::from_millis(20));}
    if chat.busy{return Err("Stop did not cancel the pending native HTTP request".into());}
    chat.error=None;chat.dirty=true;chat.save();
    let saved=std::fs::read_to_string(&chat.path).map_err(err)?;
    if saved.contains("base64")||saved.contains("data:image"){return Err("Image pixels leaked into saved history".into());}
    let old=Attachment::source(&pasted,None,Some(cache.session.clone()))?;drop(cache);
    if old.available("new-session").is_ok()||pasted.exists(){return Err("Pasted image survived session cleanup".into());}
    let scratch=home.join("source-change.png");image.save(&scratch).map_err(err)?;let source_ref=Attachment::source(&scratch,None,None)?;
    std::fs::write(&scratch,b"changed").map_err(err)?;
    if source_ref.available("new-session").is_ok(){return Err("Changed source was silently accepted".into());}
    for text in ["<think>hidden</think>answer","<|channel>thought hidden<|channel>final answer","<|think|><|channel>thought hidden<channel|>answer"] {
        let split=split_reply(text,"");if split.text.contains("hidden")||!split.reasoning.contains("hidden"){return Err("Thought marker separation failed".into());}
    }
    // Conservative context trimming is exercised with text-only history.
    chat.new_conversation();chat.meta.as_mut().unwrap().context=2048;chat.saved.controls.reply_limit=256;
    chat.saved.conversations[chat.saved.active].messages=(0..10).map(|i|Message{role:if i%2==0{"user"}else{"assistant"}.into(),text:"earlier context ".repeat(45),replies:if i%2==1{vec![Reply{text:"earlier answer ".repeat(45),..Default::default()}]}else{vec![]},..Default::default()}).collect();
    chat.composer="Recent question".into();chat.generate("new-session",None)?;wait(&mut chat)?;
    if chat.omitted==0||chat.saved.conversations[chat.saved.active].messages.len()!=12{return Err("Context trimming lost saved history".into());}
    // Exercise both completion APIs with custom and inherited sampling.
    for custom in [false,true] {for inherited in [false,true] {for stream in [false,true] {
        chat.new_conversation();chat.saved.controls.custom=custom;chat.saved.controls.model_sampling=inherited;
        chat.saved.controls.stream=stream;
        chat.composer=format!("Sampling check custom={custom} inherited={inherited}");
        chat.generate("new-session",None)?;wait(&mut chat)?;
    }}}
    let service=crate::library_api::ReadService::new(home,crate::store::Library::open(&home.join("server-library"))?,assets,&crate::rpc::Api{port:0})?;
    let jobs=crate::server_chat::Jobs::default();
    for custom in [false,true] {for inherited in [false,true] {for stream in [false,true] {
        let mut config=crate::chat_config::Configuration::default();config.web_enabled=true;
        config.controls["server"]=json!(endpoint);config.controls["custom"]=json!(custom);
        config.controls["model_sampling"]=json!(inherited);config.controls["stream"]=json!(stream);
        let (_,job)=jobs.create("manual".into(),"manual".into(),"manual".into())?;
        let input=crate::server_chat::Input::parse(json!({"messages":[{"role":"user","text":format!("Sampling check custom={custom} inherited={inherited}")}]}))?;
        crate::server_chat::run(&job,input,&service,&[],crate::folder_labels::ContentLevel::Standard,&config)?;
        let reply=job.snapshot()?;
        if reply["text"]!="Final courtyard description"||reply["reasoning"]!="Private thought"{return Err("Server sampling completion matrix failed".into());}
        job.finish(Ok(()));
    }}}
    Ok(json!({"passed":true,"streaming_and_reasoning_separated":true,"retry_versions":true,"stop_cancels_http":true,"custom_photo_mode_rejected":true,
        "history_has_references_only":true,"paste_cleanup_and_restart_unavailable":true,"changed_source_rejected":true,"older_context_omitted_without_deletion":true,
        "sampling_completion_matrix":true,"server_sampling_completion_matrix":true,"live_model_verified":false,"note":"Local protocol fixture; no real chat model contacted."}))
}
