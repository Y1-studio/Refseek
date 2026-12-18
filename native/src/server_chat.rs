//! Authenticated conversation jobs. Configuration is Desktop-owned, never request-owned.
use crate::{
    chat_config::Configuration,
    library_api::ReadService,
    network::{Client, StreamControl},
    util::*,
};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
const OUTPUT: usize = 1024 * 1024;
const PICTURE_BUDGET: usize = 32 * 1024 * 1024;
const PICTURE_LIMIT_MESSAGE: &str =
    "Chat pictures exceed 32 MiB after preparation; use fewer pictures.";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    messages: Vec<Turn>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    role: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    attachments: Vec<Photo>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Photo {
    #[serde(rename = "type")]
    kind: Option<String>,
    data_url: Option<String>,
    path: Option<PathBuf>,
    page: Option<u32>,
}
impl Input {
    pub fn parse(value: Value) -> Res<Self> {
        let input: Self = serde_json::from_value(value)
            .map_err(|_| "Only conversation messages and image attachments are accepted")?;
        if input.messages.is_empty()
            || input.messages.len() > 32
            || input.messages.last().is_none_or(|m| m.role != "user")
        {
            return Err("Send 1 to 32 messages ending with a user message".into());
        }
        let mut text = 0;
        let mut photos = 0;
        for m in &input.messages {
            text += m.text.len();
            photos += m.attachments.len();
            if !["user", "assistant"].contains(&m.role.as_str())
                || m.text.len() > 65536
                || m.role == "assistant" && !m.attachments.is_empty()
            {
                return Err("Invalid conversation role or message".into());
            }
            for p in &m.attachments {
                if p.kind.as_deref().is_some_and(|k| k != "image")
                    || p.data_url.is_some() == p.path.is_some()
                    || p.page.is_some_and(|n| n == 0 || n > 10000)
                    || p.data_url.is_some() && p.page.is_some()
                    || p.path.as_ref().is_some_and(|s| s.as_os_str().len() > 32768)
                {
                    return Err("Choose one image source per attachment".into());
                }
            }
        }
        if text > 256 * 1024 || photos > 24 {
            return Err("Conversation exceeds the text or photo limit".into());
        }
        Ok(input)
    }
}
pub struct Job {
    pub owner: String,
    pub account: String,
    pub scope: String,
    created: Instant,
    pub control: Arc<StreamControl>,
    pub cancel: Arc<AtomicBool>,
    pub done: AtomicBool,
    state: Mutex<Value>,
}
impl Job {
    pub fn snapshot(&self) -> Res<Value> {
        Ok(self.state.lock().map_err(err)?.clone())
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.control.stop();
    }
    pub fn finish(&self, result: Res<()>) {
        if let Ok(mut s) = self.state.lock() {
            if result.is_err() && !self.cancel.load(Ordering::Relaxed) {
                s["error"] = if result
                    .as_ref()
                    .err()
                    .is_some_and(|e| e == PICTURE_LIMIT_MESSAGE)
                {
                    json!(PICTURE_LIMIT_MESSAGE)
                } else {
                    json!(
                        "Chat could not complete. Check the host's AI connection, context, or use a still JPEG, PNG or WebP up to 25 MiB and 50 megapixels."
                    )
                };
            }
            s["done"] = json!(true);
            s["stopped"] = json!(self.cancel.load(Ordering::Relaxed));
        }
        self.done.store(true, Ordering::Relaxed);
    }
}
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<String, Arc<Job>>>);
impl Jobs {
    pub fn create(&self, owner: String, account: String, scope: String) -> Res<(String, Arc<Job>)> {
        let mut map = self.0.lock().map_err(err)?;
        map.retain(|_, j| {
            !j.done.load(Ordering::Relaxed) || j.created.elapsed() < Duration::from_secs(600)
        });
        if map.len() >= 64 {
            if let Some(oldest) = map
                .iter()
                .filter(|(_, j)| j.done.load(Ordering::Relaxed))
                .min_by_key(|(_, j)| j.created)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            } else {
                return Err("Chat reply cache is full; try again later".into());
            }
        }
        let id = crate::server_accounts::token()?;
        let job = Arc::new(Job {
            owner,
            account,
            scope,
            created: Instant::now(),
            control: Arc::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            done: AtomicBool::new(false),
            state: Mutex::new(
                json!({"id":id,"text":"","reasoning":"","finish":"","error":null,"done":false,"stopped":false,"omitted":0}),
            ),
        });
        map.insert(id.clone(), job.clone());
        Ok((id, job))
    }
    pub fn get(&self, id: &str, owner: &str, scope: &str) -> Option<Arc<Job>> {
        let job = self.0.lock().ok()?.get(id)?.clone();
        if job.owner != owner || job.created.elapsed() > Duration::from_secs(600) {
            return None;
        }
        if job.scope != scope {
            job.stop();
            return None;
        }
        Some(job)
    }
    pub fn stop_owner(&self, owner: Option<&str>) {
        if let Ok(map) = self.0.lock() {
            for job in map.values() {
                if owner.is_none_or(|o| job.owner == o) {
                    job.stop();
                }
            }
        }
    }
}
fn metadata(
    config: &Configuration,
    control: Arc<StreamControl>,
) -> Res<(Client, String, usize, bool, usize)> {
    let c = &config.controls;
    let client = Client::new_chat(c["server"].as_str().unwrap_or(""))?;
    let rows = client.chat_get("/v1/models?autoload=false", control.clone())?;
    let rows = rows["data"].as_array().ok_or("No model metadata")?;
    let chosen = c["model"].as_str().unwrap_or("");
    let row = if chosen.is_empty() {
        rows.iter()
            .find(|r| r["status"]["value"] == "loaded")
            .or_else(|| if rows.len() == 1 { rows.first() } else { None })
    } else {
        rows.iter().find(|r| r["id"] == chosen)
    }
    .ok_or("Select the already loaded AI model")?;
    let model = row["id"]
        .as_str()
        .filter(|s| s.len() <= 4096)
        .ok_or("Invalid model metadata")?
        .to_string();
    let route = format!(
        "/props?autoload=false&model={}",
        url::form_urlencoded::byte_serialize(model.as_bytes()).collect::<String>()
    );
    let props = client.chat_get(&route, control)?;
    let context = props["default_generation_settings"]["n_ctx"]
        .as_u64()
        .or_else(|| props["n_ctx"].as_u64())
        .or_else(|| row["meta"]["n_ctx"].as_u64())
        .filter(|n| *n > 0 && *n <= 1048576)
        .ok_or("AI context unavailable")? as usize;
    let limit = props["default_generation_settings"]["params"]["max_tokens"]
        .as_u64()
        .or_else(|| props["default_generation_settings"]["params"]["n_predict"].as_u64())
        .unwrap_or(1024)
        .min(131072) as usize;
    Ok((
        client,
        model,
        context,
        props["modalities"]["vision"].as_bool().unwrap_or(false),
        limit,
    ))
}
pub fn check(config: &Configuration) -> Res<String> {
    config.validate()?;
    let control = Arc::new(StreamControl::default());
    let done = Arc::new(AtomicBool::new(false));
    let monitor = done.clone();
    let stopping = control.clone();
    std::thread::spawn(move || {
        for _ in 0..30 {
            if monitor.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        stopping.stop();
    });
    let result = metadata(config, control).map(|(_, model, context, vision, _)| {
        format!(
            "Connected: {model} · context {context} · vision {}",
            if vision { "yes" } else { "no" }
        )
    });
    done.store(true, Ordering::Relaxed);
    result
}
type PictureReader<'a> = dyn Fn(&Value,&AtomicBool)->Res<(Vec<u8>,String)> + 'a;
fn photo(
    photo: &Photo,
    read_image: &PictureReader<'_>,
    cancel: &AtomicBool,
    remaining: &mut usize,
) -> Res<Value> {
    let bytes = if let Some(data) = &photo.data_url {
        let (prefix, encoded) = data.split_once(',').ok_or("Invalid picture data URL")?;
        if ![
            "data:image/png;base64",
            "data:image/jpeg;base64",
            "data:image/webp;base64",
        ]
        .contains(&prefix)
        {
            return Err("Unsupported picture data URL".into());
        }
        let validated = crate::public_upload::validate_cancellable(encoded, cancel)?;
        base64::engine::general_purpose::STANDARD
            .decode(validated.base64)
            .map_err(err)?
    } else {
        let (bytes, _) = read_image(&json!({"path":photo.path,"page":photo.page,"large":true}),cancel)?;
        bytes
    };
    // Tiny catalog paths can expand into large previews. Bound their combined
    // size before retaining/encoding another prepared picture.
    if bytes.len() > *remaining {
        return Err(PICTURE_LIMIT_MESSAGE.into());
    }
    *remaining -= bytes.len();
    Ok(
        json!({"type":"image_url","image_url":{"url":format!("data:{};base64,{}",crate::previews::content_type(&bytes),base64::engine::general_purpose::STANDARD.encode(bytes))}}),
    )
}
pub fn run(
    job: &Job,
    input: Input,
    service: &ReadService,
    roots: &[PathBuf],
    level: crate::folder_labels::ContentLevel,
    config: &Configuration,
) -> Res<()> {
    run_with_images(job,input,config,&|v,cancel|{
        let mut scoped=v.clone();
        scoped["allowed_roots"]=json!(roots);
        scoped["content_level"]=json!(level as u8);
        service.call("/v1/image",&scoped,cancel)
    })
}

pub(crate) fn run_with_images(job:&Job,input:Input,config:&Configuration,read_image:&PictureReader<'_>)->Res<()> {
    config.validate()?;
    if !config.web_enabled
        || config.controls["server"]
            .as_str()
            .unwrap_or("")
            .trim()
            .is_empty()
    {
        return Err("Chat disabled".into());
    }
    // Decode/authorize every supplied photo before any request to the model.
    let mut messages = Vec::new();
    let mut pictures_remaining = PICTURE_BUDGET;
    for row in input.messages {
        if job.cancel.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        let mut content = vec![json!({"type":"text","text":row.text})];
        for p in row.attachments {
            content.push(photo(
                &p,
                read_image,
                &job.cancel,
                &mut pictures_remaining,
            )?);
        }
        messages.push(json!({"role":row.role,"content":if content.len()==1{content.remove(0)["text"].take()}else{json!(content)}}));
    }
    let (client, model, context, vision, reply) = metadata(config, job.control.clone())?;
    let c = &config.controls;
    let instructions = &config.profiles[config.profile].instructions;
    let limit = c["reply_limit"].as_u64().unwrap_or(0) as usize;
    let budget = context
        .saturating_sub(if limit > 0 { limit } else { reply.max(1024) })
        .saturating_sub(instructions.len() + 128);
    let mut used = 0;
    let mut start = messages.len();
    for (i, m) in messages.iter().enumerate().rev() {
        let cost = if let Some(text) = m["content"].as_str() {
            text.len()
        } else {
            m["content"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    if p["type"] == "text" {
                        p["text"].as_str().unwrap_or("").len()
                    } else {
                        4096
                    }
                })
                .sum()
        };
        if used + cost + 64 > budget {
            break;
        }
        used += cost + 64;
        start = i;
    }
    if start == messages.len() {
        return Err("Message does not fit the configured context".into());
    }
    while start < messages.len() && messages[start]["role"] != "user" {
        start += 1;
    }
    job.state.lock().map_err(err)?["omitted"] = json!(start);
    messages.drain(..start);
    if !instructions.is_empty() {
        messages.insert(0, json!({"role":"system","content":instructions}));
    }
    let photos = messages.iter().any(|m| m["content"].is_array());
    let custom = c["custom"].as_bool().unwrap_or(false);
    if photos && (!vision || custom) {
        return Err("Configured template cannot accept photos".into());
    }
    let mut payload = json!({"model":model,"stream":c["stream"],"autoload":false,"chat_template_kwargs":{"enable_thinking":c["thinking"]},"reasoning_format":"deepseek","stop":serde_json::from_str::<Value>(c["stops"].as_str().unwrap()).map_err(err)?});
    if c["model_sampling"] != true {
        for key in crate::chat_config::SAMPLING_KEYS {
            payload[*key] = c[*key].clone();
        }
    }
    if limit > 0 {
        payload["max_tokens"] = json!(limit);
    }
    if c["thinking"] == false {
        payload["reasoning_effort"] = json!("none");
    }
    let route = if custom {
        let mut prompt = String::new();
        for m in &messages {
            let role = m["role"].as_str().unwrap();
            prompt.push_str(c[format!("{role}_start")].as_str().unwrap());
            prompt.push_str(m["content"].as_str().ok_or("Invalid custom content")?);
            prompt.push_str(c[format!("{role}_end")].as_str().unwrap());
        }
        prompt.push_str(
            c["assistant_gen"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(c["assistant_start"].as_str().unwrap()),
        );
        payload["prompt"] = json!(prompt);
        "/v1/completions"
    } else {
        payload["messages"] = json!(messages);
        "/v1/chat/completions"
    };
    let mut pending = Vec::new();
    let mut total = 0;
    let mut raw = if custom
        && c["assistant_gen"]
            .as_str()
            .is_some_and(|s| s.ends_with("<|channel>thought"))
    {
        "<|channel>thought".into()
    } else {
        String::new()
    };
    let mut thought = String::new();
    let mut finish = String::new();
    let mut saw = false;
    let mut apply = |v: &Value, stream: bool| -> Res<()> {
        if v.get("error").is_some() {
            return Err("AI response error".into());
        }
        let choice = &v["choices"][0];
        let chunk = if stream {
            &choice["delta"]
        } else {
            &choice["message"]
        };
        raw.push_str(
            chunk["content"]
                .as_str()
                .or_else(|| choice["text"].as_str())
                .unwrap_or(""),
        );
        thought.push_str(chunk["reasoning_content"].as_str().unwrap_or(""));
        if raw.len() + thought.len() > OUTPUT {
            return Err("Chat output exceeds the limit".into());
        }
        if let Some(value) = choice["finish_reason"].as_str() {
            finish = value.chars().take(128).collect();
        }
        let reply = crate::chat::split_reply(&raw, &thought);
        let mut s = job.state.lock().map_err(err)?;
        s["text"] = json!(reply.text);
        s["reasoning"] = json!(reply.reasoning);
        s["finish"] = json!(finish);
        Ok(())
    };
    let streaming = c["stream"].as_bool().unwrap_or(false);
    client.stream(route, &payload, job.control.clone(), |block| {
        if job.cancel.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        total += block.len();
        if total > 4 * 1024 * 1024 {
            return Err("Chat response exceeds the limit".into());
        }
        pending.extend_from_slice(block);
        if !streaming {
            return Ok(());
        }
        if pending.len() > OUTPUT {
            return Err("Malformed chat stream".into());
        }
        while let Some(at) = pending.iter().position(|b| *b == b'\n') {
            let line = pending.drain(..=at).collect::<Vec<_>>();
            let line = std::str::from_utf8(&line).map_err(err)?.trim();
            if let Some(data) = line.strip_prefix("data:") {
                let data = data.trim();
                if data == "[DONE]" {
                    continue;
                }
                apply(&serde_json::from_str::<Value>(data).map_err(err)?, true)?;
                saw = true;
            }
        }
        Ok(())
    })?;
    if streaming {
        if !saw {
            return Err("Invalid chat stream".into());
        }
    } else {
        apply(
            &serde_json::from_slice::<Value>(&pending).map_err(err)?,
            false,
        )?;
    }
    Ok(())
}
