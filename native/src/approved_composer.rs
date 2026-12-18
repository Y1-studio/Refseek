//! Search layout translated from the approved theme-one HTML, not a new layout.
use super::*;
use crate::{approved_ui as skin,search::{ImageCue,TextCue}};
impl App {
    fn approved_trace(ui:&egui::Ui,section:&str,limit:f32){if std::env::args().any(|a|a=="--cobalt-ui-check"){crate::debug_event!("approved_layout",serde_json::json!({"section":section,"right":ui.min_rect().right(),"limit":limit}));}}

    pub(super) fn sync_composer(&mut self){
        for text in self.wants.drain(..).filter(|s|!s.trim().is_empty()){if self.composition.wants.len()<20{self.composition.wants.push(TextCue{text,weight:1.});}else{self.error=Some("Want pool is full; remove a tag first".into());}}
        for(negative,path)in[(false,self.q.image.take()),(true,self.q.ignore_image.take())]{if let Some(path)=path{let list=if negative{&mut self.composition.negative}else{&mut self.composition.positive};if !list.iter().any(|c|c.path.as_ref()==Some(&path))&&list.len()<12{list.push(ImageCue{path:Some(path),aspect:if negative{"similarity".into()}else{self.q.aspect.clone()},method:self.q.method.clone(),..Default::default()});self.reference_at[negative as usize]=list.len()-1;}}}
        if self.composition.removes.is_empty()&&!self.q.negative.trim().is_empty(){self.composition.negative_text_strength=self.q.negative_weight;self.composition.removes=self.q.negative.lines().filter(|s|!s.trim().is_empty()).take(20).map(|s|TextCue{text:s.into(),weight:1.}).collect();self.q.negative.clear();}
    }
    fn cue_input(ui:&mut egui::Ui,value:&mut String,hint:&str,plus:Option<Color32>,separated:bool)->bool{
        let id=ui.make_persistent_id(hint);if separated&&ui.memory(|m|m.has_focus(id)){ui.input_mut(|i|{for event in &mut i.events{if let egui::Event::Paste(text)=event{*text=text.replace(['\r','\n'],",");}}});}
        let height=skin::size(ui)*1.45+14.;let(rect,_)=ui.allocate_exact_size(egui::vec2(ui.available_width(),height),egui::Sense::hover());let pin=skin::pinboard(ui);ui.painter().rect_filled(rect,skin::control_radius(ui),if pin {skin::face(ui)} else {skin::paper(ui)});if !pin {ui.painter().rect_stroke(rect,0.,egui::Stroke::new(1.,skin::ink(ui)),egui::StrokeKind::Inside);}let mut edit=rect.shrink2(egui::vec2(8.,5.6));if plus.is_some(){edit.max.x-=30.;}let response=ui.put(edit,egui::TextEdit::singleline(value).id(id).font(skin::input_font(ui)).frame(egui::Frame::NONE).horizontal_align(egui::Align::Min).vertical_align(egui::Align::Center).margin(0.).desired_width(edit.width()));if value.is_empty(){skin::placeholder(ui,edit,hint);}let enter=response.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter));let clicked=plus.is_some_and(|color|{let add=egui::Rect::from_min_max(egui::pos2(rect.right()-36.,rect.top()),rect.max);ui.put(add,egui::Button::new(RichText::new("+").color(color)).frame(false)).on_hover_text("Add this phrase").clicked()});enter||clicked
    }
    fn cue_tag(ui:&mut egui::Ui,item:&mut TextCue,negative:bool,index:usize)->bool{
        let color=if negative{skin::remove(ui)}else{skin::want(ui)};let font=skin::input_font(ui);let n=font.size;
        let number_width=(n*3.+12.).max(60.);let controls=number_width+44.;let max=(ui.max_rect().width()-2.).max(controls+40.);
        let natural=ui.painter().layout_no_wrap(item.text.clone(),font.clone(),color).size().x+controls;
        let width=natural.min(max);let galley=ui.painter().layout(item.text.clone(),font.clone(),color,(width-controls).max(35.));
        let height=(galley.size().y+12.).max(n*1.5+12.);let(rect,_)=ui.allocate_exact_size(egui::vec2(width,height),egui::Sense::hover());
        ui.painter().rect_filled(rect,0.,if negative{if ui.visuals().dark_mode{Color32::from_rgb(87,63,75)}else{Color32::from_rgb(244,223,235)}}else{if ui.visuals().dark_mode{Color32::from_rgb(40,75,66)}else{Color32::from_rgb(225,238,232)}});
        let remove_rect=egui::Rect::from_min_max(rect.min+egui::vec2(4.,4.),egui::pos2(rect.left()+24.,rect.bottom()-4.));
        let mut child=ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let remove=child.put(remove_rect,egui::Button::new(RichText::new("-").color(color)).frame(false)).on_hover_text("Remove this phrase").clicked();
        let number=egui::Rect::from_min_max(egui::pos2(rect.left()+28.,rect.top()+4.),egui::pos2(rect.left()+28.+number_width,rect.bottom()-4.));
        ui.painter().rect_filled(number,0.,skin::paper(ui));ui.painter().rect_stroke(number,0.,egui::Stroke::new(1.,color),egui::StrokeKind::Inside);
        let id=ui.id().with(("cue-percent",negative,index,&item.text));let mut draft=if ui.memory(|m|m.has_focus(id)){ui.ctx().data(|d|d.get_temp::<String>(id)).unwrap_or_default()}else{format!("{:.0}",item.weight*100.)};
        let edit_rect=egui::Rect::from_min_max(number.min+egui::vec2(3.,1.),egui::pos2(number.right()-n*0.75-4.,number.bottom()-1.));
        let response=child.put(edit_rect,egui::TextEdit::singleline(&mut draft).id(id).font(font.clone()).text_color(color).horizontal_align(egui::Align::Center).vertical_align(egui::Align::Center).margin(0.).frame(egui::Frame::NONE).desired_width(edit_rect.width()));
        if response.changed(){if let Ok(value)=draft.parse::<f64>(){if value.is_finite(){item.weight=value.clamp(0.,200.)/100.;}}}ui.ctx().data_mut(|d|d.insert_temp(id,draft));
        ui.painter().text(egui::pos2(number.right()-n*0.4-3.,number.center().y),egui::Align2::CENTER_CENTER,"%",font,color);
        ui.painter().galley(egui::pos2(number.right()+8.,rect.center().y-galley.size().y/2.),galley,color);
        if std::env::args().any(|a|a=="--cobalt-ui-check"){ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("cue-percent-contained"),d.get_temp::<bool>(egui::Id::new("cue-percent-contained")).unwrap_or(true)&&rect.contains_rect(number)&&number.contains_rect(response.rect)));}
        remove
    }
    pub(super) fn add_cue(&mut self,negative:bool){
        if negative {
            let mut additions=Vec::<TextCue>::new();
            for text in self.remove_draft.split([',','\r','\n']).map(str::trim).filter(|s|!s.is_empty()) {
                if !self.composition.removes.iter().chain(additions.iter()).any(|v|v.text.to_lowercase()==text.to_lowercase()) {
                    additions.push(TextCue{text:text.into(),weight:1.});
                }
            }
            if self.composition.removes.len()+additions.len()>20{self.error=Some("Maximum 20 negative tags; shorten the draft or remove a tag first.".into());return;}
            self.composition.removes.extend(additions);self.remove_draft.clear();return;
        }
        let text=self.want_draft.trim().to_string();if text.is_empty(){return;}
        if self.composition.wants.len()>=20{self.error=Some("Maximum 20 tags per group".into());return;}
        if self.composition.wants.iter().any(|v|v.text.eq_ignore_ascii_case(&text))||self.q.text.trim().eq_ignore_ascii_case(&text){self.error=Some("That phrase is already included".into());return;}
        self.composition.wants.push(TextCue{text,weight:1.});self.want_draft.clear();
    }
    fn search_query(&mut self, ui: &mut egui::Ui) {
        let compact = skin::compact_window(ui.ctx());
        skin::text(ui, "Describe what you want to find", if compact { 0.7 } else { 0.9 });
        ui.add_space(if compact { 2. } else { 6. });
        if Self::cue_input(ui,&mut self.q.text,"For example, warm window light",None,false) {self.do_search();}
        ui.add_space(if compact { 3. } else { 10. });
    }

    fn search_terms(&mut self, ui: &mut egui::Ui) {
        let count = self.composition.wants.len() + self.composition.removes.len();
        let title = if count == 0 { "Search terms".to_owned() } else { format!("Search terms · {count}") };
        egui::CollapsingHeader::new(title).id_salt("native-search-terms")
            .default_open(self.gui.interface == "pixel-sidebar").show(ui,|ui| {
            for negative in [false,true] {
                let (label,hint,color) = if negative {("Negative","Add something to reduce…",skin::remove(ui))}
                    else {("Want","Add something you want…",skin::want(ui))};
                skin::text(ui,label,0.86);
                ui.add_space(4.);
                let submitted = Self::cue_input(ui,if negative {&mut self.remove_draft} else {&mut self.want_draft},hint,Some(color),negative);
                if submitted {self.add_cue(negative);}
                let right_edge = ui.max_rect().right();
                ui.horizontal_wrapped(|ui| {
                    skin::text(ui,"Strength",0.76);
                    let value = if negative {&mut self.composition.negative_text_strength} else {&mut self.composition.want_strength};
                    let percent_width = ui.painter().layout_no_wrap(
                        "200%".into(), egui::FontId::proportional(skin::size(ui) * 0.76), skin::ink(ui),
                    ).size().x;
                    let length = (right_edge - ui.next_widget_position().x - percent_width - ui.spacing().item_spacing.x - 2.)
                        .clamp(56.,180.);
                    skin::rail(ui,value,false,length,2.,color,if negative {"Negative strength"} else {"Want strength"});
                    skin::text(ui,&format!("{:.0}%",*value*100.),0.76);
                });
                let list = if negative {&mut self.composition.removes} else {&mut self.composition.wants};
                let mut deleted = None;
                ui.horizontal_wrapped(|ui| {for (i,term) in list.iter_mut().enumerate() {
                    if Self::cue_tag(ui,term,negative,i) {deleted=Some(i);}
                }});
                if let Some(i)=deleted {list.remove(i);}
                ui.add_space(6.);
            }
        });
    }

    pub(super) fn chat_banner(&mut self, ui: &mut egui::Ui) {
        if self.tab != 0 || self.chat_ad_dismissed || !self.gui.show_chat_ad {return;}
        if self.chat_ad.is_none() {
            if let Ok(bitmap) = image::load_from_memory(include_bytes!("../resources/ui/mascot.png")) {
                let rgba=bitmap.to_rgba8();
                self.chat_ad=Some(ui.ctx().load_texture("photo-chat-mascot",egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize,rgba.height() as usize],rgba.as_raw()),egui::TextureOptions::NEAREST));
            }
        }
        let pin=skin::pinboard(ui);
        let height=skin::size(ui)*1.8+8.;
        let width=(skin::size(ui)*17.).min(ui.max_rect().width().max(1.));
        let (rect,_)=ui.allocate_exact_size(egui::vec2(width,height),egui::Sense::hover());
        if self.o.gui_smoke {ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("search-banner-rect"),rect));}
        let close_rect=egui::Rect::from_min_max(egui::pos2(rect.right()-height,rect.top()),rect.max);
        let open_rect=egui::Rect::from_min_max(rect.min,egui::pos2(close_rect.left(),rect.bottom()));
        let open=ui.interact(open_rect,ui.id().with("open-chat-banner"),egui::Sense::click());
        let close=ui.interact(close_rect,ui.id().with("dismiss-chat-banner"),egui::Sense::click());
        let color=if pin {skin::ink(ui)} else {skin::INK};
        ui.painter().rect_filled(rect,if pin {8.} else {0.},if pin {skin::face(ui)} else {Color32::from_rgb(255,241,117)});
        if let Some(img)=&self.chat_ad {
            let ratio=img.size_vec2().x/img.size_vec2().y;
            let size=egui::vec2((height-4.)*ratio,height-4.);
            ui.painter().image(img.id(),egui::Rect::from_min_size(rect.min+egui::vec2(3.,2.),size),
                egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
        }
        let x=rect.left()+height+2.;
        let caption=ui.painter().with_clip_rect(open_rect.intersect(ui.clip_rect()));
        caption.text(egui::pos2(x,rect.center().y),egui::Align2::LEFT_BOTTOM,"Can’t name that pose?",egui::FontId::proportional(skin::size(ui)*0.76),color);
        caption.text(egui::pos2(x,rect.center().y),egui::Align2::LEFT_TOP,"Get the words!",egui::FontId::proportional(skin::size(ui)*0.76),if pin {ui.visuals().hyperlink_color} else {skin::BLUE});
        ui.painter().text(close_rect.center(),egui::Align2::CENTER_CENTER,"×",egui::FontId::proportional(skin::size(ui)),color);
        for (response,label) in [(&open,"Get the words! Open Photo Chat"),(&close,"Dismiss Photo Chat banner")] {
            response.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,true,label));
            if response.has_focus() {ui.painter().rect_stroke(response.rect.shrink(1.),2.,egui::Stroke::new(2.,skin::BLUE),egui::StrokeKind::Inside);}
        }
        if open.on_hover_text("Open Photo Chat").clicked() {self.chat.open=true;self.chat.popped=false;}
        if close.on_hover_text("Hide banner").clicked() {self.chat_ad_dismissed=true;self.gui.show_chat_ad=false;}
    }
    pub(super) fn open_reference_preview(&mut self,negative:bool){let slot=negative as usize;let list=if negative{&self.composition.negative}else{&self.composition.positive};if let Some(path)=list.get(self.reference_at[slot].min(list.len().saturating_sub(1))).and_then(|c|c.path.clone()){self.preview=Some(path);}}
    pub(super) fn approved_stack(&mut self,ui:&mut egui::Ui,negative:bool){
        let slot=negative as usize;let list=if negative{&self.composition.negative}else{&self.composition.positive};let len=list.len();let at=self.reference_at[slot].min(len.saturating_sub(1));self.reference_at[slot]=at;let current=list.get(at).cloned();let color=if negative{skin::remove(ui)}else{skin::want(ui)};
        let frame=egui::Frame::new().fill(skin::paper(ui)).stroke(egui::Stroke::new(1.,skin::ink(ui))).inner_margin(10.).show(ui,|ui|{
            ui.horizontal_wrapped(|ui|{skin::text(ui,if negative{"Negative references"}else{"Positive references"},0.84);ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{skin::text(ui,&format!("{len} {}",if len==1{"image"}else{"images"}),0.75);});});ui.add_space(8.);
            if len>0 {
            if len>1{ui.add_space(5.);}
            ui.horizontal(|ui|{ui.spacing_mut().item_spacing.x=9.6;let width=(ui.available_width()-73.6).max(40.);let(rect,response)=ui.allocate_exact_size(egui::vec2(width,92.),egui::Sense::click());if len>1{for d in [3.,6.]{ui.painter().rect_filled(rect.translate(egui::vec2(d,-d)),0.,skin::paper(ui));ui.painter().rect_stroke(rect.translate(egui::vec2(d,-d)),0.,egui::Stroke::new(1.,skin::EDGE),egui::StrokeKind::Inside);}}ui.painter().rect_filled(rect,0.,skin::soft(ui));ui.painter().rect_stroke(rect,0.,egui::Stroke::new(1.,skin::EDGE),egui::StrokeKind::Inside);let mut hovered=response.hovered();let mut clicked=response.clicked();if let Some(path)=current.as_ref().and_then(|c|c.path.as_ref()){let mut image_ui=ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(4.)).layout(egui::Layout::top_down(egui::Align::Center)));image_ui.set_clip_rect(ui.clip_rect().intersect(rect.shrink(1.)));let image=self.contained_picture(&mut image_ui,path,egui::vec2(width-8.,82.),false);hovered|=image.hovered();clicked|=image.clicked();}else{ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,"No images",egui::FontId::proportional(skin::size(ui)*0.75),skin::EDGE);}if clicked{self.open_reference_preview(negative);}if hovered&&len>1{let delta=ui.input(|i|i.smooth_scroll_delta.y);if delta.abs()>1.{self.reference_at[slot]=if delta<0.{(at+1)%len}else{(at+len-1)%len};}}
                ui.vertical_centered(|ui|{ui.set_width(64.);skin::rail_label(ui,"Strength");ui.add_space(3.);ui.add_enabled_ui(len>0,|ui|{let list=if negative{&mut self.composition.negative}else{&mut self.composition.positive};let mut empty=1.;let gain=list.get_mut(at).map(|cue|&mut cue.weight).unwrap_or(&mut empty);skin::rail(ui,gain,true,64.,2.,color,"Selected image strength");});});
            });ui.add_space(8.8);
            let width=ui.available_width();ui.horizontal(|ui|{let prev=skin::pager(ui,false,len>1);let next_width=skin::pager_width(ui);let middle=(width-prev.rect.width()-next_width-2.*ui.spacing().item_spacing.x).max(10.);let(rect,_)=ui.allocate_exact_size(egui::vec2(middle,22.),egui::Sense::hover());ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,format!("{} / {len}",if len==0{0}else{at+1}),egui::FontId::proportional(skin::size(ui)*0.75),skin::ink(ui));let next=skin::pager(ui,true,len>1);if len>1&&prev.clicked(){self.reference_at[slot]=(at+len-1)%len;}if len>1&&next.clicked(){self.reference_at[slot]=(at+1)%len;}});ui.add_space(7.2);
            }
            ui.horizontal_wrapped(|ui|{let add=skin::button(ui,"+ Add local images",false,len<12,true);if len<12&&add.clicked(){if let Some(path)=platform::choose(false){let list=if negative{&mut self.composition.negative}else{&mut self.composition.positive};if !list.iter().any(|c|c.path.as_ref()==Some(&path)){list.push(ImageCue{path:Some(path),..Default::default()});self.reference_at[slot]=list.len()-1;}}}
                if len>0 && skin::button(ui,"Preview",false,true,true).clicked(){self.open_reference_preview(negative);}
                if len>0&&skin::ghost(ui,"Remove current",skin::ink(ui),true).clicked(){let list=if negative{&mut self.composition.negative}else{&mut self.composition.positive};list.remove(at);self.reference_at[slot]=at.min(list.len().saturating_sub(1));}
            });
            if !negative{if let Some(cue)=self.composition.positive.get_mut(self.reference_at[0]){ui.add_space(5.);ui.style_mut().override_font_id=Some(egui::FontId::proportional(skin::size(ui)*0.75));ui.spacing_mut().button_padding=egui::vec2(4.,3.);ui.visuals_mut().widgets.inactive.bg_fill=skin::paper(ui);ui.visuals_mut().widgets.inactive.weak_bg_fill=skin::paper(ui);if self.o.gui_smoke&&std::env::args().any(|a|a=="--aspect-menu-check"){egui::Popup::open_id(ui.ctx(),ui.make_persistent_id(egui::Id::new("selected-reference-aspect")).with("popup"));}egui::ComboBox::from_id_salt("selected-reference-aspect").width((ui.available_width()-20.).min(200.).max(80.)).height(skin::size(ui)*24.+24.).truncate().selected_text(match cue.aspect.as_str(){"similarity"=>"Similarity","pose"=>"Pose similarity",s=>s}).show_ui(ui,|ui|{let mut visible=0u32;for(id,label)in[("similarity","Similarity"),("pose","Pose similarity"),("subject","Subject"),("style","Style"),("viewpoint","Viewpoint"),("composition","Composition"),("color","Color"),("lighting","Lighting")]{let option=ui.selectable_value(&mut cue.aspect,id.into(),label);if ui.is_rect_visible(option.rect){visible+=1;}}if self.o.gui_smoke{ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("aspect-visible-options"),visible));}});}}
        });ui.painter().rect_filled(egui::Rect::from_min_size(frame.response.rect.min,egui::vec2(3.,frame.response.rect.height())),0.,color);
        let list=if negative{&self.composition.negative}else{&self.composition.positive};let path=list.get(self.reference_at[slot]).and_then(|c|c.path.clone());if negative{self.q.ignore_image=path;}else{self.q.image=path;}
    }
    fn approved_references(&mut self,ui:&mut egui::Ui){
        let trace_limit=ui.max_rect().right();
        skin::text(ui,"Reference balance",0.8);ui.add_space(4.8);ui.horizontal(|ui|{ui.spacing_mut().item_spacing.x=8.;skin::text(ui,"Words",0.78);let right=ui.painter().layout_no_wrap("References".into(),egui::FontId::proportional(skin::size(ui)*0.78),skin::ink(ui)).size().x;let width=(ui.available_width()-right-8.).max(30.);ui.add_enabled_ui((!self.q.text.trim().is_empty()||!self.composition.wants.is_empty()||!self.want_draft.trim().is_empty())&&!self.composition.positive.is_empty(),|ui|{skin::rail(ui,&mut self.q.image_weight,false,width,1.,skin::BLUE,"Reference balance");});skin::text(ui,"References",0.78);});ui.add_space(10.);Self::approved_trace(ui,"balance",trace_limit);self.approved_stack(ui,false);Self::approved_trace(ui,"positive-stack",trace_limit);ui.add_space(12.8);self.approved_stack(ui,true);Self::approved_trace(ui,"negative-stack",trace_limit);
    }
    fn reference_section(&mut self,ui:&mut egui::Ui) {
        let (positive,negative)=(self.composition.positive.len(),self.composition.negative.len());
        let title=if positive+negative==0 {"Image references".into()} else if ui.available_width()<skin::size(ui)*23. {format!("References +{positive} -{negative}")} else {format!("Image references +{positive} -{negative}")};
        egui::CollapsingHeader::new(title).id_salt("native-image-references").default_open(true).show(ui,|ui| {
            self.approved_references(ui);
            ui.add_space(8.);
            if skin::button(ui,"Paste reference",false,true,true).clicked(){self.paste_reference();}
        });
        ui.separator();
        self.advanced_section(ui);
    }

    pub(super) fn composer_ui(&mut self,ui:&mut egui::Ui) {
        self.sync_composer();
        ui.heading("Find your next reference.");
        ui.add_space(12.);
        let pin=skin::pinboard(ui);
        // Keep room for disclosure indentation at high Windows and app zoom.
        let inset=if ui.available_width()<500. {3} else {14};
        egui::Frame::new().fill(skin::paper(ui)).inner_margin(egui::Margin::symmetric(inset,14))
            .stroke(egui::Stroke::new(1.,if pin {ui.visuals().widgets.noninteractive.bg_stroke.color} else {skin::EDGE}))
            .corner_radius(if pin {12.} else {0.}).show(ui,|ui| {
                self.search_query(ui);
                self.search_actions(ui);
                ui.separator();
                let filter=egui::CollapsingHeader::new("Filter")
                    .id_salt("native-all-filters").default_open(true).show(ui,|ui| {
                        let width=ui.available_width();
                        if width>=750. && self.gui.text_size<20. {
                            let right=(width*0.34).max(310.);
                            ui.horizontal_top(|ui|{
                                ui.allocate_ui_with_layout(egui::vec2(width-right-16.,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
                                    self.search_terms(ui); self.search_options(ui);
                                });
                                ui.allocate_ui_with_layout(egui::vec2(right,0.),egui::Layout::top_down(egui::Align::Min),|ui|self.reference_section(ui));
                            });
                        } else {
                            self.search_terms(ui); self.search_options(ui); self.reference_section(ui);
                        }
                        ui.add_space(8.);
                        ui.horizontal_wrapped(|ui|{
                            self.layout_buttons(ui);
                            if skin::button(ui,"Videos",false,true,true).clicked(){self.open_media(false);}
                            if skin::button(ui,"Courses",false,true,true).clicked(){self.open_media(true);}
                        });
                    });
                if self.o.gui_smoke {
                    ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("filter-disclosure-check"),(filter.header_response.id,filter.header_response.rect,filter.body_response.is_some())));
                }
            });
        ui.add_space(12.);
        self.result_caption(ui);
        ui.add_space(12.);
    }

    pub(super) fn sidebar_search_ui(&mut self, ui: &mut egui::Ui) {
        self.sync_composer();
        let width = ui.available_width();
        let text_size = skin::size(ui);
        let gap = ui.spacing().item_spacing.x;
        let button_width = |label: &str, size: f32| {
            ui.painter().layout_no_wrap(label.into(), egui::FontId::proportional(size), skin::ink(ui)).size().x
                + size * 1.2 + 2.
        };
        let mut actions_width = button_width("Search library", text_size) + button_width("Clear", text_size) + gap + 8.;
        if self.searching {
            actions_width += button_width("Cancel", text_size * 0.82) + ui.spacing().interact_size.y + 2. * gap;
        }
        if width >= actions_width + skin::size(ui) * 16. {
            ui.horizontal(|ui| {
                let query_width = width - actions_width - gap;
                ui.allocate_ui_with_layout(egui::vec2(query_width, 0.), egui::Layout::top_down(egui::Align::Min), |ui| {
                    if Self::cue_input(ui, &mut self.q.text, "For example, warm window light", None, false) {
                        self.do_search();
                    }
                });
                ui.allocate_ui_with_layout(egui::vec2(actions_width, 0.), egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.search_actions(ui);
                });
            });
        } else {
            self.search_query(ui);
            self.search_actions(ui);
        }
        if self.o.gui_smoke && std::env::args().any(|arg| arg == "--cobalt-short-ui-check") {
            let bottom = ui.min_rect().bottom();
            let visible_bottom = ui.clip_rect().bottom();
            self.layout_checks.insert("search-controls".into(), serde_json::json!({
                "controls_bottom": bottom,
                "visible_bottom": visible_bottom,
                "vertical_overflow": bottom > visible_bottom + 1.,
            }));
        }
        self.chat_banner(ui);
        ui.separator();

        if width >= (skin::size(ui) * 52.).max(820.) {
            let sidebar_width = (width * 0.24).clamp(skin::size(ui) * 19., 420.);
            let right_edge = ui.max_rect().right();
            ui.horizontal_top(|ui| {
                let filters = ui.allocate_ui_with_layout(egui::vec2(sidebar_width, 0.), egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.sidebar_filters(ui);
                });
                ui.add_space(8.);
                let result_width = (right_edge - ui.next_widget_position().x - 2.).max(1.);
                let results = ui.allocate_ui_with_layout(egui::vec2(result_width, 0.), egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.sidebar_results(ui);
                });
                let filters = filters.response.rect;
                let results = results.response.rect;
                if self.o.gui_smoke {
                    self.layout_checks.insert("search-sidebar".into(), serde_json::json!({
                        "results_right": results.right(),
                        "available_right": right_edge,
                        "horizontal_overflow": results.right() > right_edge + 1.,
                    }));
                }
                ui.painter().vline((filters.right() + results.left()) / 2.,
                    filters.top()..=filters.bottom().max(results.bottom()), ui.visuals().widgets.noninteractive.bg_stroke);
            });
        } else {
            self.sidebar_filters(ui);
            ui.separator();
            self.sidebar_results(ui);
        }
    }

    fn sidebar_filters(&mut self, ui: &mut egui::Ui) {
        ui.heading("Refine search");
        egui::CollapsingHeader::new("Filter").id_salt("native-all-filters").default_open(true).show(ui, |ui| {
            self.search_terms(ui);
            self.search_options(ui);
            self.reference_section(ui);
            ui.horizontal_wrapped(|ui| {
                if skin::button(ui, "Videos", false, true, true).clicked() { self.open_media(false); }
                if skin::button(ui, "Courses", false, true, true).clicked() { self.open_media(true); }
            });
        });
    }

    fn sidebar_results(&mut self, ui: &mut egui::Ui) {
        let layout_buttons = |ui: &mut egui::Ui| {
            if skin::button(ui, "Pinterest", !self.gallery_classic, true, true).clicked() { self.gallery_classic = false; }
            if skin::button(ui, "Classic", self.gallery_classic, true, true).clicked() { self.gallery_classic = true; }
        };
        if ui.available_width() >= skin::size(ui) * 21. {
            ui.horizontal(|ui| {
                ui.heading("Results");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), layout_buttons);
            });
        } else {
            ui.heading("Results");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), layout_buttons);
        }
        ui.separator();
        skin::text(ui, &format!("{} results · same ranking in either layout", self.hits.len()), 0.75);
        self.results_ui(ui);
    }

    fn result_caption(&self,ui:&mut egui::Ui) {
        skin::text(ui,"Explore a direction",1.);
        skin::text(ui,&format!("{} results · same ranking in either layout",self.hits.len()),0.75);
    }

    fn layout_buttons(&mut self,ui:&mut egui::Ui) {
        if skin::button(ui,"Classic grid",self.gallery_classic,true,false).clicked(){self.gallery_classic=true;}
        if skin::button(ui,"Pinterest",!self.gallery_classic,true,false).clicked(){self.gallery_classic=false;}
    }

    pub(super) fn result_layout_ui(&mut self,ui:&mut egui::Ui){
        let limit=ui.max_rect().right();let wide=ui.available_width()>650.&&self.gui.text_size<20.;
        if wide{let n=skin::size(ui);let controls=n*21.*0.75+2.*(n*1.2+2.)+10.4;let left=(ui.available_width()-controls-16.).max(40.);let row=ui.horizontal_top(|ui|{ui.allocate_ui_with_layout(egui::vec2(left,46.4),egui::Layout::top_down(egui::Align::Min),|ui|{ui.set_min_width(left);self.result_caption(ui)});ui.allocate_ui_with_layout(egui::vec2(controls,46.4),egui::Layout::right_to_left(egui::Align::Min),|ui|{if skin::button(ui,"Pinterest",self.gallery_classic==false,true,false).clicked(){self.gallery_classic=false;}if skin::button(ui,"Classic grid",self.gallery_classic,true,false).clicked(){self.gallery_classic=true;}});});if self.o.gui_smoke{self.layout_checks.insert("result-toolbar".into(),serde_json::json!({"height":row.response.rect.height(),"vertical_overflow":row.response.rect.height()>70.}));}}

        else{self.result_caption(ui);ui.add_space(8.);ui.horizontal_wrapped(|ui|self.layout_buttons(ui));}Self::approved_trace(ui,"toolbar",limit);if self.o.gui_smoke{let inside=ui.ctx().data(|d|d.get_temp::<bool>(egui::Id::new("cue-percent-contained"))).unwrap_or(true);self.layout_checks.insert("influence-fields".into(),serde_json::json!({"horizontal_overflow":!inside,"vertical_overflow":!inside}));}ui.add_space(16.);

    }
    fn advanced_section(&mut self,ui:&mut egui::Ui) {
        egui::Frame::new().fill(skin::paper(ui)).stroke(egui::Stroke::new(1.,skin::EDGE)).inner_margin(11.).show(ui,|ui|{ui.set_min_width((ui.available_width()-2.).max(40.));egui::CollapsingHeader::new("Aspects & advanced").id_salt("refine-results").show(ui,|ui|{ui.spacing_mut().item_spacing.y=8.;if !self.composition.wants.is_empty(){ui.add_enabled_ui(self.composition.positive.is_empty(),|ui|{egui::ComboBox::from_id_salt("combine-wants").width(ui.available_width().min(250.)).truncate().selected_text(if self.q.combine_max{"Match any"}else{"Match all"}).show_ui(ui,|ui|{ui.selectable_value(&mut self.q.combine_max,false,"Match all");ui.selectable_value(&mut self.q.combine_max,true,"Match any");});});}ui.label("Aspect emphasis");skin::numeric_slider(ui,&mut self.q.strength,0.,1.,0.01,100.,"%","Aspect emphasis");egui::ComboBox::from_id_salt("style-method").selected_text(match self.q.method.as_str(){"current"=>"Current style","baseline"=>"Baseline",_=>"Contrastive Style"}).show_ui(ui,|ui|{for(id,label)in[("contrastive","Contrastive Style"),("current","Current style"),("baseline","Baseline")]{ui.selectable_value(&mut self.q.method,id.into(),label);}});for cue in &mut self.composition.positive{if cue.aspect=="style"{cue.method=self.q.method.clone();}}});});
    }

    fn search_options(&mut self, ui:&mut egui::Ui) {
        let limit=ui.max_rect().right();
        ui.separator();
        // Older native queries used "image" to mean both stills and GIFs.
        if self.q.kinds.remove("image") {self.q.kinds.extend(["still".into(),"gif".into()]);}
        let file_types = [("still","Images"),("gif","GIFs"),("text","Text files"),
            ("document","Books / PDFs"),("audio","Audio"),("video","Video scenes")];
        egui::CollapsingHeader::new("Search file types").id_salt("native-file-types").default_open(true).show(ui,|ui| {
            if self.gui.sidebar_layout() {
                let width = ui.available_width();
                let cols = if width >= skin::size(ui) * 16. { 2 } else { 1 };
                let col_width = (width - (cols - 1) as f32 * ui.spacing().item_spacing.x) / cols as f32;
                let types = egui::Grid::new("gelatin-file-types").num_columns(cols)
                    .min_col_width(skin::size(ui) * 7.).max_col_width(col_width).show(ui, |ui| {
                    let style = ui.style_mut();
                    style.wrap_mode = Some(egui::TextWrapMode::Wrap);
                    let checkbox_styles = (self.gui.interface == "pixel-sidebar").then(|| {
                        let visuals = &mut style.visuals;
                        // egui uses the foreground stroke for both the checkmark and the label.
                        visuals.override_text_color = Some(visuals.text_color());
                        let unchecked = visuals.widgets.clone();
                        let mut checked = unchecked.clone();
                        for widget in [&mut checked.inactive, &mut checked.hovered, &mut checked.active] {
                            widget.bg_fill = skin::BLUE;
                            widget.fg_stroke.color = Color32::WHITE;
                        }
                        checked.inactive.bg_stroke.color = skin::BLUE;
                        (unchecked, checked)
                    });
                    for (index, (id, label)) in file_types.into_iter().enumerate() {
                        let mut selected = self.q.kinds.contains(id);
                        if let Some((unchecked, checked)) = &checkbox_styles {
                            ui.style_mut().visuals.widgets = if selected { checked } else { unchecked }.clone();
                        }
                        if ui.checkbox(&mut selected, label).changed() {
                            if selected { self.q.kinds.insert(id.into()); } else { self.q.kinds.remove(id); }
                            ui.ctx().request_repaint();
                        }
                        if (index + 1) % cols == 0 { ui.end_row(); }
                    }
                });
                if self.o.gui_smoke {
                    ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("search-types-rect"),types.response.rect));
                }
                return;
            }
            let types=ui.horizontal_wrapped(|ui|{
                ui.spacing_mut().item_spacing=egui::vec2(8.,7.);
                for (id,label) in file_types {
                    let selected=self.q.kinds.contains(id);
                    if skin::file_type(ui,label,selected).clicked() {
                        if selected {self.q.kinds.remove(id);} else {self.q.kinds.insert(id.into());}
                    }
                }
            });
            if self.o.gui_smoke {ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("search-types-rect"),types.response.rect));}
        });
        ui.add_space(12.);self.folder_summary_ui(ui);Self::approved_trace(ui,"scope",limit);ui.add_space(16.);
        if self.composition.wants.iter().any(|w|self.composition.removes.iter().any(|n|n.text.eq_ignore_ascii_case(&w.text))){ui.colored_label(skin::remove(ui),"The same phrase is in Want and Negative; their effects can offset.");}
        if self.has_folder_filters() && skin::button(ui,"Search all folders",false,true,true).clicked(){self.search_all_folders();}
    }

    fn search_actions(&mut self,ui:&mut egui::Ui) {
        ui.horizontal_wrapped(|ui|{let enabled=self.ready&&!self.searching&&!self.folder_map.busy;if skin::primary(ui,"Search library",enabled).clicked()&&enabled{self.do_search();}if skin::button(ui,"Clear",false,enabled,false).clicked() && enabled {
            self.q.text.clear();self.q.negative.clear();self.q.image=None;self.q.ignore_image=None;
            self.composition=Default::default();self.wants.clear();self.want_draft.clear();self.remove_draft.clear();
            self.reference_at=[0,0];self.hits.clear();self.page=0;self.gallery_layout=None;self.result_scope=None;
        }if self.searching{ui.spinner();if skin::button(ui,"Cancel",false,true,true).clicked(){self.search_cancel.store(true,Ordering::Relaxed);}}});ui.add_space(6.);
    }

}
