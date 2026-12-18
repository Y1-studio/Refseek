//! Desktop-owned AI configuration, compatible with the Browser launcher file.
use crate::util::*;
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

/// Omit these request overrides to inherit the loaded model server's samplers.
pub const SAMPLING_KEYS: &[&str] = &["temperature", "top_p", "top_k", "min_p",
    "repeat_penalty", "repeat_last_n", "seed", "frequency_penalty", "presence_penalty"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub instructions: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Configuration {
    pub controls: Value,
    pub profiles: Vec<Profile>,
    pub profile: usize,
    pub web_enabled: bool,
}
impl Default for Configuration {
    fn default() -> Self {
        let mut controls = serde_json::to_value(crate::chat::Controls::default()).unwrap();
        controls["server"] = json!("");
        Self{controls,profiles:vec![Profile{name:"Default".into(),instructions:"Describe photos and help compose reference-search prompts. Respond conversationally.".into()}],profile:0,web_enabled:false}
    }
}
pub fn path(home: &Path) -> PathBuf {
    home.join("data/chat/configuration.json")
}
impl Configuration {
    pub fn validate(&self) -> Res<()> {
        let defaults = Self::default();
        let object = self.controls.as_object().ok_or("Expected AI controls")?;
        if object.len() != defaults.controls.as_object().unwrap().len() {
            return Err("Unknown or missing AI setting".into());
        }
        for (key, default) in defaults.controls.as_object().unwrap() {
            let value = &self.controls[key];
            if default.is_boolean() && !value.is_boolean()
                || default.is_string() && value.as_str().is_none_or(|s| s.len() > 65536)
                || default.is_number() && value.as_f64().is_none_or(|n| !n.is_finite())
            {
                return Err(format!("Invalid {key}"));
            }
        }
        for (key, low, high, integer) in [
            ("temperature", 0., 5., false),
            ("top_p", 0., 1., false),
            ("min_p", 0., 1., false),
            ("top_k", 0., 100000., true),
            ("repeat_penalty", 0., 10., false),
            ("repeat_last_n", -1., 1048576., true),
            ("seed", -1., 2147483647., true),
            ("frequency_penalty", -2., 2., false),
            ("presence_penalty", -2., 2., false),
            ("reply_limit", 0., 131072., true),
        ] {
            let n = self.controls[key]
                .as_f64()
                .ok_or("Invalid numeric AI setting")?;
            if n < low || n > high || integer && n.fract() != 0. {
                return Err(format!("{key} must be between {low} and {high}"));
            }
        }
        let endpoint = self.controls["server"].as_str().unwrap().trim();
        if !endpoint.is_empty() {
            crate::network::Client::new_chat(endpoint)?;
        }
        let stops: Vec<String> = serde_json::from_str(self.controls["stops"].as_str().unwrap())
            .map_err(|_| "Stop sequences must be a JSON string array")?;
        if stops.len() > 64 || stops.iter().any(|s| s.len() > 4096) {
            return Err("Stop sequences exceed the limit".into());
        }
        if self.profiles.is_empty()
            || self.profiles.len() > 50
            || self.profile >= self.profiles.len()
            || self
                .profiles
                .iter()
                .any(|p| p.name.len() > 100 || p.instructions.len() > 65536)
        {
            return Err("Invalid AI profile".into());
        }
        Ok(())
    }
    pub fn load(home: &Path) -> Res<Self> {
        let p = path(home);
        if !p.exists() {
            return Ok(Self::default());
        }
        let bytes = std::fs::read(p).map_err(err)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("AI configuration exceeds the limit".into());
        }
        let mut value: Value = serde_json::from_slice(&bytes).map_err(err)?;
        // Fill old launcher controls without discarding explicit settings.
        let defaults = Self::default();
        if let Some(controls) = value["controls"].as_object_mut() {
            for (k, v) in defaults.controls.as_object().unwrap() {
                controls.entry(k.clone()).or_insert(v.clone());
            }
        }
        let config: Self = serde_json::from_value(value).map_err(err)?;
        config.validate()?;
        Ok(config)
    }
    pub fn save(&self, home: &Path) -> Res<()> {
        self.validate()?;
        save_json(&path(home), self)
    }
}

pub struct Editor {
    pub value: Configuration,
    pub notice: String,
    section: usize,
    check: Option<mpsc::Receiver<Res<String>>>,
}
impl Editor {
    pub fn new(home: &Path) -> Self {
        match Configuration::load(home) {
            Ok(value) => Self {
                value,
                notice: String::new(),
                section: 0,
                check: None,
            },
            Err(e) => Self {
                value: Configuration::default(),
                notice: e,
                section: 0,
                check: None,
            },
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, home: &Path) {
        egui::CollapsingHeader::new("AI chat settings").id_salt("server-ai-settings").default_open(std::env::args().any(|a|a=="--ai-config-check")).show(ui,|ui|{
            ui.label("Only this Desktop and the local Browser launcher can change AI settings. Web users can send conversations only.");
            ui.checkbox(&mut self.value.web_enabled,"Allow signed-in web users to use chat");
            ui.horizontal_wrapped(|ui|{for(i,label)in["Connection","Sampling","Templates","Profiles"].iter().enumerate(){ui.selectable_value(&mut self.section,i,*label);}});
            if self.section==3 {
                egui::ComboBox::from_id_salt("server-ai-profile").selected_text(&self.value.profiles[self.value.profile].name).show_ui(ui,|ui|{for(i,p)in self.value.profiles.iter().enumerate(){ui.selectable_value(&mut self.value.profile,i,&p.name);}});
                let p=&mut self.value.profiles[self.value.profile];ui.label("Profile name");ui.text_edit_singleline(&mut p.name);ui.label("Context instructions");ui.add(egui::TextEdit::multiline(&mut p.instructions).desired_width(f32::INFINITY).desired_rows(5));
                ui.horizontal_wrapped(|ui|{if ui.add_enabled(self.value.profiles.len()<50,egui::Button::new("New profile")).clicked(){self.value.profiles.push(Profile{name:"New profile".into(),instructions:String::new()});self.value.profile=self.value.profiles.len()-1;}if ui.add_enabled(self.value.profiles.len()>1,egui::Button::new("Remove profile")).clicked(){self.value.profiles.remove(self.value.profile);self.value.profile=self.value.profile.min(self.value.profiles.len()-1);}});
            }else{
                if self.section==0 || self.section==2 {
                    ui.label("Completion API");
                    let mut custom=self.value.controls["custom"].as_bool().unwrap_or(false);
                    ui.radio_value(&mut custom,false,"Chat completions — model's built-in template");
                    ui.radio_value(&mut custom,true,"Text completions — custom template");
                    self.value.controls["custom"]=json!(custom);
                    ui.small("Chat completions supports photos with a vision model. Custom template fields apply only to text completions.");
                }
                if self.section==1 {
                    let mut model_sampling=self.value.controls["model_sampling"].as_bool().unwrap_or(false);
                    ui.checkbox(&mut model_sampling,"Use model sampling settings");
                    self.value.controls["model_sampling"]=json!(model_sampling);
                    ui.small("Uses the loaded model server's sampling defaults by sending no sampling overrides. Your custom values are kept. Stops, thinking and reply limit remain separate controls.");
                    if ui.add_enabled(!model_sampling,egui::Button::new("Reset custom defaults: 1.0 / 0.95 / 64")).clicked(){
                        self.value.controls["temperature"]=json!(1.0);self.value.controls["top_p"]=json!(0.95);self.value.controls["top_k"]=json!(64);
                    }
                }
                let keys:&[&str]=match self.section{0=>&["server","model","stream","thinking","reply_limit"],1=>&["temperature","top_p","top_k","min_p","repeat_penalty","repeat_last_n","seed","frequency_penalty","presence_penalty","stops"],_=>&["template","system_start","system_end","user_start","user_end","assistant_start","assistant_end","assistant_gen"]};
                for key in keys {let enabled=if self.section==2{self.value.controls["custom"]==true}else{!SAMPLING_KEYS.contains(key)||self.value.controls["model_sampling"]!=true};ui.add_enabled_ui(enabled,|ui|{let value=&mut self.value.controls[*key];let label=key.replace('_'," ");if let Some(mut v)=value.as_bool(){if ui.checkbox(&mut v,label).changed(){*value=json!(v);}}else{ui.label(label);if let Some(s)=value.as_str(){let mut text=s.to_string();let response=if self.section==2{ui.add(egui::TextEdit::multiline(&mut text).desired_width(f32::INFINITY).desired_rows(2))}else{ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY))};if response.changed(){*value=json!(text);}}else{let mut n=value.as_f64().unwrap_or_default();if ui.add(egui::DragValue::new(&mut n).speed(0.05)).changed(){*value=if ["reply_limit","top_k","repeat_last_n","seed"].contains(key){json!(n.round() as i64)}else{json!(n)};}}}});}
            }
            if let Some(rx)=&self.check{if let Ok(result)=rx.try_recv(){self.notice=result.unwrap_or_else(|_|"Cannot reach the configured AI server. Check the address and already loaded model.".into());self.check=None;}}
            ui.horizontal_wrapped(|ui|{
                if ui.button("Save AI settings").clicked(){self.notice=match self.value.save(home){Ok(())=>"AI settings saved. New chat requests use this setup; existing replies keep their setup.".into(),Err(e)=>e};}
                if ui.button("Reload AI settings").clicked(){match Configuration::load(home){Ok(v)=>{self.value=v;self.notice="Reloaded shared AI configuration".into();},Err(e)=>self.notice=e}}
                if ui.add_enabled(self.check.is_none(),egui::Button::new("Check AI connection")).clicked(){match self.value.validate(){Err(e)=>self.notice=e,Ok(())=>{let config=self.value.clone();let(tx,rx)=mpsc::channel();self.check=Some(rx);std::thread::spawn(move||{let result=crate::server_chat::check(&config);let _=tx.send(result);});}}}
            });if !self.notice.is_empty(){ui.add(egui::Label::new(&self.notice).wrap());}
            ui.small("Use an already loaded model. Reply limit 0 uses the host limit. Custom text templates cannot carry image attachments. No model loading, tools or file operations are exposed to web users.");
        });
    }
}

/// Opt-in settings/persistence diagnostic, with no model or network requests.
pub fn manual(home: &Path) -> Res<Value> {
    if !home.components().any(|p| p.as_os_str() == "verification") || path(home).exists() {
        return Err("AI configuration check requires a fresh verification home".into());
    }
    let mut value = Configuration::default();
    if value.web_enabled {
        return Err("Web chat must default to disabled".into());
    }
    value.web_enabled = true;
    value.controls["server"] = json!("http://127.0.0.1:52000/model");
    value.controls["model"] = json!("fixture-model");
    value.controls["stream"] = json!(false);
    value.controls["thinking"] = json!(true);
    value.controls["reply_limit"] = json!(2048);
    value.controls["custom"] = json!(true);
    value.controls["model_sampling"] = json!(true);
    value.controls["temperature"] = json!(0.25);
    value.controls["top_p"] = json!(0.8);
    value.controls["top_k"] = json!(17);
    value.controls["min_p"] = json!(0.03);
    value.controls["repeat_penalty"] = json!(1.2);
    value.controls["repeat_last_n"] = json!(128);
    value.controls["seed"] = json!(42);
    value.controls["frequency_penalty"] = json!(-0.5);
    value.controls["presence_penalty"] = json!(0.5);
    value.controls["stops"] = json!("[\"END\",\"\\nSTOP\"]");
    for key in [
        "template",
        "system_start",
        "system_end",
        "user_start",
        "user_end",
        "assistant_start",
        "assistant_end",
        "assistant_gen",
    ] {
        value.controls[key] = json!(format!("{key}:\nquoted \"text\""));
    }
    value.profiles.push(Profile {
        name: "Course helper".into(),
        instructions: "Host-only profile\nwith explicit context.".into(),
    });
    value.profile = 1;
    value.save(home)?;
    if serde_json::to_value(Configuration::load(home)?).map_err(err)?
        != serde_json::to_value(&value).map_err(err)?
    {
        return Err("AI setting roundtrip changed values".into());
    }
    let before = file_hash(&path(home))?;
    let ctx = egui::Context::default();
    let mut editor = Editor::new(home);
    let mut pages = vec![];
    for section in 0..4 {
        editor.section = section;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 1000.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| editor.ui(ui, home));
            },
        );
        if output.shapes.is_empty() {
            return Err("AI settings page did not render".into());
        }
        pages.push(section);
    }
    if before != file_hash(&path(home))? {
        return Err("Rendering AI settings wrote configuration".into());
    }
    let mut rejected = 0;
    for endpoint in [
        "file:///private",
        "http://public.example",
        "https://user:password@example.com",
        "https://example.com/?key=secret",
    ] {
        let mut invalid = value.clone();
        invalid.controls["server"] = json!(endpoint);
        if invalid.validate().is_ok() {
            return Err("Unsafe AI endpoint accepted".into());
        }
        rejected += 1;
    }
    let mut invalid = value.clone();
    invalid.controls["temperature"] = json!(6);
    if invalid.validate().is_ok() {
        return Err("Invalid sampling accepted".into());
    }
    rejected += 1;
    let mut invalid = value.clone();
    invalid.controls["allowed_roots"] = json!([]);
    if invalid.validate().is_ok() {
        return Err("Unknown AI control accepted".into());
    }
    rejected += 1;
    Ok(
        json!({"passed":true,"settings_roundtrip":true,"pages":pages,"rendering_does_not_save":true,"invalid_cases":rejected,"configuration":value}),
    )
}
