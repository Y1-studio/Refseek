//! On-demand Desktop media and course views share the native catalog/API policy.
use super::*;
use crate::native_media::{Player,Proxy,Command as Playback};
use serde_json::{Value,json};
struct Scrub { origin:f64, x:f32, target:f64, fine:bool }
pub(super) struct Media {
    pub active:bool,pub courses:bool,pub course:Option<Value>,pub reveal:bool,pub hwnd:usize,pub visible:bool,
    data:Value,pending:Option<mpsc::Receiver<Res<Value>>>,append:bool,offset:usize,
    player:Option<Player>,proxy:Option<Proxy>,selected:Option<Value>,rect:Option<[i32;4]>,volume:f64,rate:f64,pub fullscreen:bool,
    download:Option<mpsc::Receiver<Res<String>>>,notice:String,policy_tick:Instant,scrub:Option<Scrub>,
}
impl Default for Media{fn default()->Self{Self{active:false,courses:false,course:None,reveal:false,hwnd:0,visible:false,data:json!({}),pending:None,append:false,offset:0,player:None,proxy:None,selected:None,rect:None,volume:0.8,rate:1.,fullscreen:false,download:None,notice:String::new(),policy_tick:Instant::now(),scrub:None}}}
impl Media{
    pub fn stop(&mut self){self.player=None;self.proxy=None;self.selected=None;self.rect=None;self.scrub=None;}
    pub fn player_open(&self) -> bool { self.selected.is_some() }
}
fn natural(path:&str)->String{let mut out=String::new();let mut digits=String::new();for c in path.to_lowercase().chars().chain(Some('\0')){if c.is_ascii_digit(){digits.push(c);}else{if !digits.is_empty(){out.push_str(&format!("{:0>20}",digits));digits.clear();}out.push(c);}}out}
fn icon(ui:&egui::Ui,rect:egui::Rect,course:bool,spicy:bool){let p=ui.painter();let size=rect.size();let cell=(size.x.min(size.y)/32.).max(1.);let origin=rect.min;let r=|x:f32,y:f32,w:f32,h:f32|egui::Rect::from_min_size(origin+egui::vec2(x*cell,y*cell),egui::vec2(w*cell,h*cell));
    if course{for(x,y,w,h,c)in[(1.,7.,30.,21.,Color32::from_rgb(32,28,27)),(2.,8.,10.,4.,Color32::from_rgb(255,241,163)),(2.,11.,28.,15.,Color32::from_rgb(178,129,28)),(4.,15.,26.,12.,Color32::from_rgb(255,220,102))]{p.rect_filled(r(x,y,w,h),0.,c);}}
    let center=origin+egui::vec2(if course{25.}else{16.},if course{24.}else{16.})*cell;let radius=if course{7.}else{13.}*cell;
    for(dx,dy,c)in[(0.,0.,Color32::from_rgb(22,29,52)),(0.,-1.,Color32::from_rgb(217,230,255))]{p.circle_filled(center+egui::vec2(dx,dy)*cell,radius,c);}p.circle_filled(center,radius*0.27,Color32::from_rgb(22,29,52));p.circle_filled(center,radius*0.12,Color32::from_rgb(255,253,243));
    if spicy{crate::folder_labels::flame(ui,r(0.,0.,13.,16.));}
}
impl App {
    pub(super) fn open_media(&mut self,courses:bool){self.media.stop();self.media.active=true;self.media.courses=courses;self.media.course=None;self.tab=0;self.media_request(false);}
    fn media_request(&mut self,append:bool){
        if append && self.media.pending.is_some(){return;}let mut value=json!({"content_level":self.gui.content_level() as u8,"limit":200,"offset":if append{self.media.offset}else{0}});if let Some(course)=&self.media.course{value["course"]=course["path"].clone();}
        let(tx,rx)=mpsc::channel();self.media.pending=Some(rx);self.media.append=append;self.media.notice.clear();
        if let Some(remote)=self.o.remote.clone(){remote.client.content_level.store(self.gui.content_level() as u8,Ordering::Relaxed);thread::spawn(move||{let _=tx.send(remote.client.request("/refseek/v1/media",&value));});}else{let _=self.tx.send(Command::Media(value,tx));}
    }
    pub(super) fn media_poll(&mut self){
        if let Some(result)=self.media.pending.as_ref().and_then(|r|match r.try_recv(){Ok(v)=>Some(v),Err(mpsc::TryRecvError::Empty)=>None,Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Media worker disconnected".into()))}){self.media.pending=None;match result{Ok(mut data)=>{let count=data["items"].as_array().map_or(0,Vec::len);if self.media.append{let mut old=self.media.data["items"].as_array().cloned().unwrap_or_default();old.extend(data["items"].as_array().cloned().unwrap_or_default());data["items"]=json!(old);self.media.offset+=count;}else{self.media.offset=count;}if let Some(items)=data["items"].as_array_mut(){items.sort_by_key(|i|natural(i["path"].as_str().unwrap_or("")));}self.media.data=data;},Err(e)=>self.media.notice=e}}
        if let Some(result)=self.media.download.as_ref().and_then(|r|r.try_recv().ok()){self.media.download=None;self.media.notice=result.unwrap_or_else(|e|e);}
        if self.o.remote.is_none() && self.media.policy_tick.elapsed() > Duration::from_secs(1) {
            self.media.policy_tick = Instant::now();
            if let Some(path) = self.media.selected.as_ref().and_then(|item| item["path"].as_str()) {
                let library = self.o.readonly_source.as_deref().unwrap_or(&self.o.data);
                let hidden = crate::folder_labels::load(library)
                    .map(|labels| labels.content_level(Path::new(path)) > self.gui.content_level())
                    .unwrap_or(true);
                if hidden {
                    self.media.stop();
                    self.media_request(false);
                    self.media.notice = "This folder is hidden by your content visibility setting.".into();
                }
            }
        }
    }
    pub(super) fn media_fullscreen_ui(&mut self,ui:&mut egui::Ui){if ui.input(|i|i.key_pressed(egui::Key::Escape))||self.media.selected.is_none(){self.media.fullscreen=false;ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));ui.ctx().request_repaint();return;}self.video_player_ui(ui);}
    pub(super) fn media_end_frame(&mut self,ctx:&egui::Context){if !self.media.visible&&self.media.rect.take().is_some(){self.media.scrub=None;if let Some(p)=&self.media.player{p.hide();}}if self.media.pending.is_some()||self.media.player.is_some()||self.media.download.is_some(){ctx.request_repaint_after(Duration::from_millis(100));}}
    fn media_toolbar(&mut self,ui:&mut egui::Ui){ui.horizontal_wrapped(|ui|{if ui.button("Back to search").clicked(){self.media.stop();self.media.active=false;self.media.course=None;self.tab=0;}if ui.button("Videos").clicked(){self.open_media(false);}if ui.button("Courses").clicked(){self.open_media(true);}if ui.add_enabled(self.media.pending.is_none(),egui::Button::new("Refresh")).clicked(){self.media_request(false);}if self.media.pending.is_some(){ui.spinner();}});if !self.media.notice.is_empty(){ui.label(&self.media.notice);}}
    pub(super) fn media_collection_ui(&mut self,ui:&mut egui::Ui){
        self.media_toolbar(ui);if self.media.selected.is_some(){self.video_player_ui(ui);return;}
        ui.heading(if self.media.courses{"Courses"}else{"Videos"});let rows=self.media.data[if self.media.courses{"courses"}else{"items"}].as_array().cloned().unwrap_or_default();if rows.is_empty()&&self.media.pending.is_none(){ui.label(if self.media.courses{"Mark a folder as Course and scan it to show its contents here."}else{"Scan a folder containing videos. Media loads only when you select a video."});}
        let width=ui.available_width();let columns=((width/230.).floor() as usize).max(1);let cell=(width/columns as f32-12.).max(100.);let row_count=rows.len().div_ceil(columns);let course=self.media.courses;
        egui::ScrollArea::vertical().id_salt("media-collection").show_rows(ui,160.,row_count,|ui,range|{for row in range{ui.horizontal_top(|ui|{for item in rows.iter().skip(row*columns).take(columns){let text=format!("\n\n{}{}",item["name"].as_str().unwrap_or("Media"),if item["degenerate"]==true{" · Degenerate"}else if item["spicy"]==true{" · Spicy"}else{""});let response=ui.add_sized([cell,145.],egui::Button::new(text).wrap());let art=egui::Rect::from_min_size(response.rect.min+egui::vec2(12.,8.),egui::vec2(54.,54.));icon(ui,art,course,item["spicy"]==true||item["degenerate"]==true);if item["spicy"]==true||item["degenerate"]==true{ui.painter().rect_stroke(response.rect,0.,egui::Stroke::new(2.,Color32::from_rgb(255,112,0)),egui::StrokeKind::Inside);}if course{if response.double_clicked()||response.has_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter)){self.media_open_course(item.clone(),ui.ctx());}}else if response.clicked(){self.media_select(item.clone());}}});}});
        if self.media.data["more"]==true&&ui.button("Load more").clicked(){self.media_request(true);}
    }
    fn media_open_course(&mut self,course:Value,ctx:&egui::Context){self.media.stop();let path=PathBuf::from(course["path"].as_str().unwrap_or(""));for parent in path.ancestors(){self.expanded_folders.insert(key(parent));}ctx.data_mut(|d|d.insert_temp(egui::Id::new("folder-table-selection"),key(&path)));self.media.course=Some(course);self.media.active=true;self.media.reveal=true;self.tab=3;self.media_request(false);}
    pub(super) fn play_video_hit(&mut self,hit:&Hit,mut item:Value){
        self.media.active=true;
        self.media.course=None;
        self.media.courses=false;
        self.tab=0;
        item["path"]=json!(hit.path);
        item["name"]=json!(hit.path.file_name().unwrap_or_default().to_string_lossy());
        item["kind"]=json!("video");
        item["mime"]=json!(crate::media::mime(&hit.path));
        self.media_select(item);
    }
    fn media_select(&mut self,item:Value){
        self.media.stop();if self.media.hwnd==0{self.media.notice="The native playback window is not ready".into();return;}
        let id=item["id"].as_str().unwrap_or("").to_string();let size=item["size"].as_u64().unwrap_or(0);
        let(source,held)=if let Some(remote)=&self.o.remote{match Proxy::new(remote.client.clone(),id.clone(),size,item["mime"].as_str().unwrap_or("application/octet-stream").into()){Ok(proxy)=>{let url=proxy.url.clone();self.media.proxy=Some(proxy);(url,None)},Err(e)=>{self.media.notice=e;return;}}}else{let path=PathBuf::from(item["path"].as_str().unwrap_or(""));let modified=item["modified"].as_str().and_then(|v|v.parse().ok()).unwrap_or(0);(display_path(&path),Some(crate::media::Item{path,size,modified,kind:item["kind"].as_str().unwrap_or("video").into()}))};
        let player = match Player::new(self.media.hwnd) {
            Ok(player) => player,
            Err(error) => { self.media.stop(); self.media.notice = format!("Could not open the video window: {error}"); return; }
        };
        let (account,library)=if self.o.remote.is_some(){(self.remote_user.to_ascii_lowercase(),self.media.data["library_id"].as_str().unwrap_or("").to_owned())}else{
            let library=self.o.readonly_source.as_deref().unwrap_or(&self.o.data);
            ("local".into(),hash(key(library).as_bytes()))
        };
        let progress_key=format!("{account}:{library}:{id}");
        let resume_saved=item["start_ms"].as_u64().is_none();
        player.send(Playback::Open(source,self.o.home.join("data/media-progress.json"),progress_key,held,resume_saved));player.send(Playback::Volume(self.media.volume));player.send(Playback::Rate(self.media.rate));self.media.selected=Some(item);self.media.player=Some(player);
    }
    fn media_download(&mut self,item:Value){if self.media.download.is_some(){return;}let Some(folder)=platform::choose(true)else{return;};let target=match crate::media::download_target(&folder,item["name"].as_str().unwrap_or("")){Ok(path)=>path,Err(e)=>{self.media.notice=e;return;}};let nonce=match crate::server_accounts::token(){Ok(n)=>n,Err(e)=>{self.media.notice=e;return;}};let partial=folder.join(format!(".refseek-{nonce}.partial"));let remote=self.o.remote.clone();let(tx,rx)=mpsc::channel();self.media.download=Some(rx);thread::spawn(move||{let mut created=false;let result=(||->Res<String>{use std::io::{Read,Write};if target.exists(){return Err("A file with that name already exists".into());}let mut output=std::fs::OpenOptions::new().write(true).create_new(true).open(&partial).map_err(err)?;created=true;let size=item["size"].as_u64().ok_or("Missing file size")?;if let Some(remote)=remote{let mut at=0;while at<size{let(bytes,_)=remote.client.raw("POST","/refseek/v1/media_chunk",Some(&json!({"id":item["id"],"offset":at,"length":(size-at).min(2*1024*1024)})))?;if bytes.is_empty()||bytes.len()as u64>size-at{return Err("Download interrupted".into());}output.write_all(&bytes).map_err(err)?;at+=bytes.len() as u64;}}else{let source=crate::media::Item{path:PathBuf::from(item["path"].as_str().ok_or("Missing path")?),size,modified:item["modified"].as_str().and_then(|v|v.parse().ok()).ok_or("Missing file date")?,kind:String::new()};let mut input=crate::media::open(&source)?;let mut b=[0;65536];loop{let n=input.read(&mut b).map_err(err)?;if n==0{break;}output.write_all(&b[..n]).map_err(err)?;}}output.sync_all().map_err(err)?;drop(output);crate::platform::publish_download(&partial,&target)?;Ok(format!("Saved {}",display_path(&target)))})();if result.is_err()&&created{let _=std::fs::remove_file(&partial);}let _=tx.send(result);});}
    pub(super) fn course_ui(&mut self,ui:&mut egui::Ui){
        let Some(course)=self.media.course.clone()else{return;};let wide=ui.available_width()>1000.;
        let heading=|app:&mut Self,ui:&mut egui::Ui|{app.media_toolbar(ui);ui.heading("Map · Course");let path=display_path(std::path::Path::new(course["path"].as_str().unwrap_or("")));ui.add(egui::Label::new(&path).truncate()).on_hover_text(path);};
        if wide{heading(self,ui);let left=ui.available_width()*0.28;let height=ui.available_height().max(180.);ui.horizontal_top(|ui|{ui.allocate_ui_with_layout(egui::vec2(left,height),egui::Layout::top_down(egui::Align::Min),|ui|{self.course_location_ui(ui,height);});ui.allocate_ui_with_layout(egui::vec2((ui.available_width()-10.).max(100.),height),egui::Layout::top_down(egui::Align::Min),|ui|{egui::ScrollArea::vertical().id_salt("course-content").max_height(height).show(ui,|ui|self.course_contents_ui(ui));});});}
        else{egui::ScrollArea::vertical().id_salt("course-stacked").max_width(ui.available_width()).auto_shrink([false,true]).show(ui,|ui|{heading(self,ui);self.media_width_check(ui,"heading");egui::CollapsingHeader::new("Course location").id_salt("course-location-small").show(ui,|ui|self.course_location_ui(ui,180.));self.media_width_check(ui,"location");self.course_contents_ui(ui);self.media_width_check(ui,"contents");});}
    }
    fn course_location_ui(&self,ui:&mut egui::Ui,height:f32){
        let Some(course)=self.media.course.as_ref()else{return;};let path=PathBuf::from(course["path"].as_str().unwrap_or(""));let rows=self.folder_tree.folders.iter().filter(|f|under(&path,&f.path)||under(&f.path,&path)).collect::<Vec<_>>();
        ui.label("Course location — read only");let row_height=self.gui.text_size*1.6+8.;egui::ScrollArea::vertical().id_salt("course-location-tree").max_width(ui.available_width()).max_height(height).auto_shrink([false,true]).show_rows(ui,row_height,rows.len(),|ui,range|{for at in range{let row=rows[at];let selected=key(&row.path)==key(&path);let title=row.path.file_name().unwrap_or_default().to_string_lossy();let text=if selected{format!("> {title}")}else{title.to_string()};ui.add_sized([ui.available_width(),row_height],egui::Label::new(egui::RichText::new(text).color(if selected{crate::approved_ui::BLUE}else{ui.visuals().text_color()})).truncate()).on_hover_text(display_path(&row.path));}});
    }
    fn media_width_check(&mut self,ui:&egui::Ui,name:&str){if self.o.gui_smoke{self.diagnostic_evidence["course_widths"][name]=json!({"min":ui.min_rect().max.x,"max":ui.max_rect().max.x});}}
    fn course_contents_ui(&mut self,ui:&mut egui::Ui){self.video_player_ui(ui);self.media_width_check(ui,"player");let items=self.media.data["items"].as_array().cloned().unwrap_or_default();let base=self.media.course.as_ref().and_then(|c|c["path"].as_str()).unwrap_or("").to_string();ui.heading("Playlist");egui::ScrollArea::vertical().id_salt("course-playlist").max_height(230.).show_rows(ui,38.,items.len(),|ui,range|{for i in range{let item=&items[i];let path=item["path"].as_str().unwrap_or("");let text=path.get(base.len()+1..).unwrap_or(item["name"].as_str().unwrap_or("File"));ui.horizontal_wrapped(|ui|{if item["kind"]=="video"{let selected=self.media.selected.as_ref().is_some_and(|s|s["id"]==item["id"]);if ui.selectable_label(selected,text).clicked(){self.media_select(item.clone());}}else{ui.label(text);if item["preview"]==true&&ui.small_button("Preview").clicked(){self.media.stop();let path=PathBuf::from(path);if crate::pdf::is_pdf(&path){self.pdf_preview=Some(PdfPreview{path,page:1,pages:1,zoom:1.});}else{self.preview=Some(path);}}if ui.small_button("Download").clicked(){self.media_download(item.clone());}}});}});if self.media.data["more"]==true&&ui.button("Load more course files").clicked(){self.media_request(true);}}
    fn video_player_ui(&mut self,ui:&mut egui::Ui){
        use crate::approved_ui::{button_width, centered_row};
        let Some(item)=self.media.selected.clone()else{ui.label("Choose a video from the playlist to load it. Progress is saved on this device.");return;};ui.add(egui::Label::new(item["name"].as_str().unwrap_or("Video")).truncate());
        let status = self.media.player.as_ref().and_then(Player::snapshot)
            .unwrap_or(crate::native_media::Status { paused: true, ..Default::default() });
        let width = ui.available_width();
        let height = if self.media.fullscreen {
            (ui.available_height() - (self.gui.text_size * 17.).max(220.)).max(80.)
        } else if self.gui.scale >= 1.5 || self.gui.text_size >= 20. {
            (width * 9. / 16.).clamp(80., 120.)
        } else {
            (width * 9. / 16.).min(ui.available_height().max(220.) * 0.65).max(160.)
        };
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0., Color32::BLACK);
        let ready = status.duration > 0. && status.error.is_none();
        self.media.visible = ready && ui.clip_rect().contains_rect(rect) && !self.server.manager_open
            && self.pending_spicy_warning.is_none() && self.preview.is_none() && self.pdf_preview.is_none();
        if !ready && status.error.is_none() {
            let center = rect.center();
            egui::Spinner::new().color(Color32::WHITE).paint_at(ui,
                egui::Rect::from_center_size(center - egui::vec2(0., 15.), egui::vec2(22., 22.)));
            ui.painter().text(center + egui::vec2(0., 12.), egui::Align2::CENTER_TOP,
                "Opening video…", egui::TextStyle::Body.resolve(ui.style()), Color32::WHITE);
            if self.o.gui_smoke { self.diagnostic_evidence["opening_feedback_visible"] = true.into(); }
        }
        let scale = ui.ctx().pixels_per_point();
        let physical = [(rect.min.x * scale) as i32, (rect.min.y * scale) as i32,
            (rect.width() * scale) as i32, (rect.height() * scale) as i32];
        if self.media.visible && self.media.rect != Some(physical) {
            if let Some(player) = &self.media.player { player.place(physical); }
            self.media.rect = Some(physical);
        }

        let gap = ui.spacing().item_spacing.x;
        let center = rect.center().x;
        if let Some(player) = &self.media.player {
            let play_width = button_width(ui, "Pause");
            let mute_width = button_width(ui, "Unmute");
            let speed_width = (self.gui.text_size * 4.).max(70.);
            let transport = centered_row(ui, play_width + mute_width + speed_width + 2. * gap, |ui| {
                let play = egui::Button::new(if status.paused { "Play" } else { "Pause" }).min_size(egui::vec2(play_width, 0.));
                if ui.add_enabled(ready && self.media.scrub.is_none(), play).clicked() {
                    player.send(if status.paused { Playback::Play } else { Playback::Pause });
                }
                let mute = egui::Button::new(if self.media.volume == 0. { "Unmute" } else { "Mute" }).min_size(egui::vec2(mute_width, 0.));
                if ui.add(mute).clicked() {
                    self.media.volume = if self.media.volume == 0. { 0.8 } else { 0. };
                    player.send(Playback::Volume(self.media.volume));
                }
                let before = self.media.rate;
                egui::ComboBox::from_id_salt("video-speed").width(speed_width).selected_text(format!("{}×", self.media.rate))
                    .show_ui(ui, |ui| {
                        for rate in [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.] {
                            ui.selectable_value(&mut self.media.rate, rate, format!("{rate}×"));
                        }
                    });
                if before != self.media.rate { player.send(Playback::Rate(self.media.rate)); }
            });
            if self.o.gui_smoke {
                self.diagnostic_evidence["transport_center_delta"] = json!(transport.response.rect.center().x - center);
            }
        }
        let full = if self.media.fullscreen { "Exit fullscreen" } else { "Fullscreen" };
        let actions = centered_row(ui, button_width(ui, full) + button_width(ui, "Download original") + gap, |ui| {
            if ui.button(full).clicked() {
                self.media.fullscreen = !self.media.fullscreen;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.media.fullscreen));
            }
            if ui.button("Download original").clicked() { self.media_download(item.clone()); }
        });
        if self.o.gui_smoke {
            self.diagnostic_evidence["actions_center_delta"] = json!(actions.response.rect.center().x - center);
        }
        ui.vertical_centered(|ui| {
            if let Some(player) = &self.media.player {
                let width = ui.available_width().min(360.);
                let time_before = self.media.scrub.as_ref().map(|drag|drag.target).or(status.seek_target).unwrap_or(status.time);
                let seek_label = ui.label(format!("{} / {}", clock(time_before), clock(status.duration)));
                let (press, release, pointer, focused, shift) = ui.input(|input| (
                    input.pointer.button_pressed(egui::PointerButton::Primary),
                    input.pointer.button_released(egui::PointerButton::Primary),
                    input.pointer.interact_pos(), input.focused, input.modifiers.shift,
                ));
                let fine_time = self.media.scrub.as_ref().filter(|drag| drag.fine).and_then(|drag| {
                    pointer.map(|pos| (drag.origin + f64::from(pos.x - drag.x) / 30.).clamp(0., status.duration))
                });
                let mut time = fine_time.unwrap_or(time_before);
                let seek = centered_row(ui, width, |ui| {
                    ui.spacing_mut().slider_width = width;
                    let slider = egui::Slider::from_get_set(0.0..=status.duration.max(0.1), |value| {
                        if let Some(value) = value { time = fine_time.unwrap_or(value); }
                        time
                    }).show_value(false).smart_aim(false).min_decimals(3);
                    ui.add_enabled(ready, slider).labelled_by(seek_label.id)
                }).inner;
                if ready && press && (seek.is_pointer_button_down_on() || seek.clicked()) && let Some(pos) = pointer {
                    let fine = status.paused && shift;
                    self.media.scrub = Some(Scrub {origin:time_before,x:pos.x,target:time_before,fine});
                    if fine { time = time_before; }
                    player.send(Playback::BeginScrub);
                }
                if let Some(drag) = self.media.scrub.as_mut() {
                    if !focused || !ready || ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                        self.media.scrub = None;
                        player.send(Playback::CancelScrub);
                    } else if release || seek.drag_stopped() {
                        self.media.scrub = None;
                        player.send(Playback::EndScrub(time));
                    } else if (time - drag.target).abs() >= 0.001 {
                        drag.target = time;
                        player.send(Playback::Scrub(time));
                    }
                    ui.ctx().request_repaint();
                } else if seek.changed() {
                    player.send(Playback::Seek(time));
                }
                if let Some(ms) = item["start_ms"].as_u64()
                    && ui.add_enabled(ready && self.media.scrub.is_none(), egui::Button::new(format!("Jump to match · {}", clock(ms as f64 / 1000.)))).clicked()
                {
                    player.send(Playback::Seek(ms as f64 / 1000.));
                }
                if status.seek_failed {
                    ui.label("Could not seek to that position.");
                    if ui.button("Retry seek").clicked() { player.send(Playback::RetrySeek); }
                }
                let volume = ui.label("Volume");
                let volume = centered_row(ui, width, |ui| {
                    ui.spacing_mut().slider_width = width;
                    ui.add(egui::Slider::new(&mut self.media.volume, 0.0..=1.).show_value(false))
                        .labelled_by(volume.id)
                }).inner;
                if volume.changed() {
                    player.send(Playback::Volume(self.media.volume));
                }
                if self.o.gui_smoke {
                    self.diagnostic_evidence["seek_center_delta"] = json!(seek.rect.center().x - center);
                    self.diagnostic_evidence["volume_center_delta"] = json!(volume.rect.center().x - center);
                }
            }
        });
        if let Some(error) = status.error { ui.label(error); }
        if self.media.course.is_some() {
            let videos = self.media.data["items"].as_array().into_iter().flatten()
                .filter(|entry| entry["kind"] == "video").cloned().collect::<Vec<_>>();
            if let Some(at) = videos.iter().position(|entry| entry["id"] == item["id"]) {
                let width = button_width(ui, "Previous video") + button_width(ui, "Next video") + gap;
                centered_row(ui, width, |ui| {
                    if ui.add_enabled(at > 0, egui::Button::new("Previous video")).clicked() {
                        self.media_select(videos[at - 1].clone());
                    }
                    if ui.add_enabled(at + 1 < videos.len(), egui::Button::new("Next video")).clicked() {
                        self.media_select(videos[at + 1].clone());
                    }
                });
            }
        }
    }
}
fn clock(t:f64)->String{let t=t.max(0.)as u64;if t>=3600{format!("{}:{:02}:{:02}",t/3600,t/60%60,t%60)}else{format!("{}:{:02}",t/60,t%60)}}

impl App {
    pub(super) fn video_result_check(&mut self, ctx: &egui::Context) -> Res<()> {
        if let Some(error) = self.error.clone() { return Err(error); }
        if Instant::now() > self.smoke_deadline { return Err("Video result diagnostic timed out".into()); }
        if self.smoke_stage == 0 && self.ready {
            self.gui.interface = "cobalt-gelatin".into();
            self.gui.crt = false;
            self.gui.gelatin_crt = false;
            self.gui.apply(ctx);
            self.q.text = "warm light".into();
            self.q.kinds = ["video".into()].into_iter().collect();
            self.do_search();
            self.smoke_stage = 1;
        }
        if self.smoke_stage == 1 && !self.searching {
            let hit = self.hits.iter().find(|hit| hit.video.as_ref()
                .and_then(|video| video["start_ms"].as_u64()).is_some_and(|ms| ms >= 1000))
                .ok_or("No indexed scene at a nonzero timestamp")?.clone();
            let video = hit.video.as_ref().unwrap();
            let scene = PictureKind::video_scene(video).ok_or("Missing indexed video metadata")?;
            let key = (hit.path.clone(), None, scene);
            if self.failed_pictures.contains(&key) {
                return Err(self.picture_errors.get(&key).cloned().unwrap_or_else(|| "Video thumbnail failed".into()));
            }
            if !self.texture_used.contains_key(&key) { return Ok(()); }
            if self.screenshot_at.is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.screenshot_at = Some(Instant::now());
            }
            if let Some(image) = ctx.input(|input| input.events.iter().find_map(|event| {
                if let egui::Event::Screenshot { image, .. } = event { Some(image.clone()) } else { None }
            })) {
                let screenshot = self.o.report.with_extension("png");
                let pixels = image.pixels.iter().flat_map(|p| p.to_array()).collect::<Vec<_>>();
                image::save_buffer(&screenshot, &pixels, image.size[0] as u32, image.size[1] as u32, image::ColorType::Rgba8).map_err(err)?;
                self.diagnostic_evidence["screenshot"] = json!(screenshot);
                self.diagnostic_evidence["thumbnail_rendered"] = true.into();
                self.diagnostic_evidence["matched_seconds"] = json!(video["start_ms"].as_u64().unwrap() as f64 / 1000.);
                let started = Instant::now();
                self.play_video_hit(&hit, video.clone());
                self.diagnostic_evidence["select_ms"] = json!(started.elapsed().as_secs_f64() * 1000.);
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("video-check-started"), started);
                    d.insert_temp(egui::Id::new("video-check-frame"), Instant::now());
                });
                self.smoke_stage = 2;
                return Ok(());
            }
        }
        if matches!(self.smoke_stage, 2 | 3 | 7) {
            if self.smoke_stage == 2 {
                let now = Instant::now();
                let gap = ctx.data_mut(|d| {
                    let frame = d.get_temp_mut_or::<Instant>(egui::Id::new("video-check-frame"), now);
                    now.duration_since(std::mem::replace(frame, now)).as_secs_f64() * 1000.
                });
                let longest = self.diagnostic_evidence["max_opening_frame_gap_ms"].as_f64().unwrap_or(0.);
                self.diagnostic_evidence["max_opening_frame_gap_ms"] = json!(longest.max(gap));
            }
            let player = self.media.player.as_ref().ok_or("Video player did not open")?;
            let Some(status) = player.snapshot() else { return Ok(()); };
            if let Some(error) = status.error { return Err(error); }
            let start = self.diagnostic_evidence["matched_seconds"].as_f64().unwrap();
            if self.smoke_stage == 2 && self.media.visible && status.duration > start && status.time < 0.1 && status.paused {
                self.diagnostic_evidence["opened_seconds"] = json!(status.time);
                if let Some(started) = ctx.data(|d| d.get_temp::<Instant>(egui::Id::new("video-check-started"))) {
                    self.diagnostic_evidence["ready_ms"] = json!(started.elapsed().as_secs_f64() * 1000.);
                }
                player.send(Playback::Seek(start));
                self.smoke_stage = 7;
            } else if self.smoke_stage == 7 && status.seek_target.is_none() && (status.time - start).abs() < 0.25 {
                self.diagnostic_evidence["jumped_seconds"] = json!(status.time);
                player.send(Playback::Volume(0.));
                player.send(Playback::Play);
                self.smoke_stage = 3;
            } else if self.smoke_stage == 3 && status.time > start + 0.3 {
                self.diagnostic_evidence["played_seconds"] = json!(status.time);
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.smoke_stage = 4;
            }
        } else if self.smoke_stage == 4 {
            if let Some(image) = ctx.input(|input| input.events.iter().find_map(|event| {
                if let egui::Event::Screenshot { image, .. } = event { Some(image.clone()) } else { None }
            })) {
                let screenshot = self.o.report.with_extension("player.png");
                let pixels = image.pixels.iter().flat_map(|p| p.to_array()).collect::<Vec<_>>();
                image::save_buffer(&screenshot, &pixels, image.size[0] as u32, image.size[1] as u32, image::ColorType::Rgba8).map_err(err)?;
                self.diagnostic_evidence["player_screenshot"] = json!(screenshot);
                self.media.stop();
                self.media.active = false;
                self.smoke_stage = 5;
            }
        } else if self.smoke_stage == 5 && !self.media.player_open() && self.tab == 0 && !self.hits.is_empty() {
            self.diagnostic_evidence["returned_to_search"] = true.into();
            self.diagnostic_evidence["crt_off"] = (!self.gui.crt_enabled()).into();
            self.diagnostic_evidence["version"] = env!("CARGO_PKG_VERSION").into();
            self.diagnostic_evidence["passed"] = true.into();
            save_json(&self.o.report, &self.diagnostic_evidence)?;
            self.smoke_stage = 6;
            self.stop();
        }
        Ok(())
    }

    pub(super) fn media_gui_check(&mut self,ctx:&egui::Context)->Res<()>{
        if self.error.is_some(){return Err(self.error.clone().unwrap());}
        if Instant::now()>self.smoke_deadline{return Err("DEV media/account GUI check timed out".into());}
        let warning=std::env::args().any(|a|a=="--spicy-warning-check");let accounts=warning||std::env::args().any(|a|a=="--account-popup-check");
        if self.smoke_stage==0&&self.ready{
            self.gui.crt=false;self.gui.apply(ctx);
            if accounts{self.tab=if warning{3}else{4};self.server.manager_open=!warning;if warning{self.gui.show_spicy=false;self.pending_spicy_warning=Some((crate::folder_labels::ContentLevel::Spicy,crate::spicy_warning::load(&self.o.home)?));}self.smoke_stage=3;self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));}
            else{self.open_media(true);self.smoke_stage=1;}
        }
        if self.smoke_stage==1&&self.media.pending.is_none(){let course=self.media.data["courses"].as_array().and_then(|v|v.first()).cloned().ok_or("No scanned DEV course fixture")?;self.media_open_course(course,ctx);self.smoke_stage=2;}
        if self.smoke_stage==2&&self.media.pending.is_none(){let item=self.media.data["items"].as_array().into_iter().flatten().find(|i|i["kind"]=="video").cloned().ok_or("No DEV course video")?;self.media_select(item);if let Some(p)=&self.media.player{p.send(Playback::Volume(0.));p.send(Playback::Play);}self.smoke_stage=3;}
        if self.smoke_stage==3&&!accounts&&self.screenshot_at.is_none(){if let Some(player)=&self.media.player{let status=player.status.lock().map_err(err)?.clone();if let Some(error)=status.error{return Err(error);}if status.time>0.3{player.send(Playback::Pause);self.diagnostic_evidence=json!({"native_played":true,"duration":status.duration,"position":status.time});self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));}}}
        if self.screenshot_at.is_some_and(|at|Instant::now()>at){self.screenshot_at=None;ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));}
        for event in ctx.input(|i|i.events.clone()){if let egui::Event::Screenshot{image,..}=event{
            let stage=self.smoke_stage;let path=self.o.report.with_extension(if stage==3{"png"}else{"large.png"});let raw=image.pixels.iter().flat_map(|p|p.to_array()).collect::<Vec<_>>();image::save_buffer(&path,&raw,image.size[0]as u32,image.size[1]as u32,image::ColorType::Rgba8).map_err(err)?;
            self.diagnostic_evidence[if stage==3{"screenshot"}else{"large_screenshot"}]=json!(path);self.diagnostic_evidence["layout"]=json!(self.layout_checks);self.diagnostic_evidence["crt_off"]=json!(!self.gui.crt);
            if stage==3{self.gui.scale=2.;self.gui.text_size=22.;self.gui.apply(ctx);self.smoke_stage=4;self.screenshot_at=Some(Instant::now()+Duration::from_secs(1));}
            else{let overflow=self.layout_checks.values().any(|v|v["horizontal_overflow"]==true);self.diagnostic_evidence["passed"]=json!(!overflow);self.diagnostic_evidence["version"]=json!(env!("CARGO_PKG_VERSION"));save_json(&self.o.report,&self.diagnostic_evidence)?;self.smoke_stage=5;if !std::env::args().any(|a|a=="--keep-media-check-open"){self.stop();}}
        }}Ok(())
    }
}
