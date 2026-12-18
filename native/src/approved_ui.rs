//! Native rendering tokens measured from crt-themes-offline.html, theme 01.
use eframe::egui::{self,Color32,Vec2,Rect,FontId};
pub const PAPER:Color32=Color32::from_rgb(255,253,243);
pub const FACE:Color32=Color32::from_rgb(231,237,255);
pub const SOFT:Color32=Color32::from_rgb(217,225,255);
pub const INK:Color32=Color32::from_rgb(17,19,43);
pub const EDGE:Color32=Color32::from_rgb(108,119,168);
pub const BLUE:Color32=Color32::from_rgb(23,59,255);
pub const CYAN:Color32=Color32::from_rgb(134,217,255);
pub const WANT:Color32=Color32::from_rgb(23,106,85);
pub const REMOVE:Color32=Color32::from_rgb(171,37,89);
// The selected light palette matches the reference; the existing Dark setting stays readable.
pub fn paper(ui:&egui::Ui)->Color32{if pinboard(ui) {return ui.visuals().panel_fill;} if ui.visuals().dark_mode{Color32::from_rgb(32,42,76)}else{PAPER}}
pub fn face(ui:&egui::Ui)->Color32{if pinboard(ui) {return ui.visuals().extreme_bg_color;} if ui.visuals().dark_mode{Color32::from_rgb(40,54,83)}else{FACE}}
pub fn soft(ui:&egui::Ui)->Color32{if ui.visuals().dark_mode{Color32::from_rgb(17,19,43)}else{SOFT}}
pub fn ink(ui:&egui::Ui)->Color32{if ui.visuals().dark_mode{PAPER}else{INK}}
pub fn want(ui:&egui::Ui)->Color32{if ui.visuals().dark_mode{Color32::from_rgb(158,217,190)}else{WANT}}
pub fn remove(ui:&egui::Ui)->Color32{if ui.visuals().dark_mode{Color32::from_rgb(243,178,211)}else{REMOVE}}
pub fn size(ui:&egui::Ui)->f32{egui::TextStyle::Body.resolve(ui.style()).size}
pub fn compact_window(ctx: &egui::Context) -> bool {
    let bounds = ctx.content_rect();
    bounds.width() < 530. || bounds.height() < 350.
}
pub fn input(ui:&mut egui::Ui,value:&mut String,hint:&str,password:bool)->egui::Response{
    let height=size(ui)*1.45+14.;let width=ui.available_width();
    let response=ui.add_sized([width,height],egui::TextEdit::singleline(value).font(input_font(ui)).password(password).horizontal_align(egui::Align::Min).vertical_align(egui::Align::Center).margin(egui::vec2(8.,6.)));
    if value.is_empty(){placeholder(ui,response.rect.shrink2(Vec2::new(8.,0.)),hint);}response
}
pub fn input_font(ui:&egui::Ui)->FontId{if ui.ctx().data(|d|d.get_temp::<bool>(egui::Id::new("pixel-input-font"))).unwrap_or(false){FontId::new(size(ui),egui::FontFamily::Name("refseek-pixel-input".into()))}else{egui::TextStyle::Body.resolve(ui.style())}}
pub fn placeholder(ui:&egui::Ui,rect:Rect,text:&str){
    let color=ui.visuals().weak_text_color();let mut job=egui::text::LayoutJob::simple_singleline(text.into(),input_font(ui),color);job.wrap.max_width=rect.width().max(1.);job.wrap.max_rows=1;job.wrap.overflow_character=Some('…');let galley=ui.painter().layout_job(job);ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)).galley(egui::pos2(rect.left(),rect.center().y-galley.size().y/2.),galley,color);
}
pub fn scroll_chrome<R>(ui:&egui::Ui,out:&egui::scroll_area::ScrollAreaOutput<R>){
    if !ui.ctx().data(|d|d.get_temp::<bool>(egui::Id::new("pixel-input-font"))).unwrap_or(false){return;}
    let width=ui.spacing().scroll.bar_width;let track=Rect::from_min_size(egui::pos2(out.inner_rect.right()+ui.spacing().scroll.bar_inner_margin,out.inner_rect.top()),Vec2::new(width,out.inner_rect.height()));
    if !track.is_positive(){return;}let painter=ui.painter().with_clip_rect(ui.clip_rect());let edge=Color32::from_rgb(108,119,168);painter.rect_filled(track,0.,soft(ui));painter.rect_stroke(track,0.,egui::Stroke::new(1.,edge),egui::StrokeKind::Inside);
    if out.content_size.y>out.inner_rect.height()+1.{let h=(track.height()*out.inner_rect.height()/out.content_size.y).clamp(ui.spacing().scroll.handle_min_length.min(track.height()),track.height());let range=(out.content_size.y-out.inner_rect.height()).max(1.);let y=track.top()+(track.height()-h)*(out.state.offset.y/range).clamp(0.,1.);let thumb=Rect::from_min_size(egui::pos2(track.left(),y),Vec2::new(width,h)).shrink(1.);painter.rect_filled(thumb,0.,face(ui));painter.rect_stroke(thumb,0.,egui::Stroke::new(1.,ink(ui)),egui::StrokeKind::Inside);painter.line_segment([thumb.left_top()+Vec2::new(1.,1.),thumb.right_top()+Vec2::new(-1.,1.)],egui::Stroke::new(1.,Color32::WHITE));painter.line_segment([thumb.left_top()+Vec2::new(1.,1.),thumb.left_bottom()+Vec2::new(1.,-1.)],egui::Stroke::new(1.,Color32::WHITE));}
}
pub fn text(ui:&mut egui::Ui,label:&str,factor:f32){let n=size(ui)*factor;ui.add(egui::Label::new(egui::RichText::new(label).size(n).line_height(Some(n*1.45))).wrap());}
pub fn rail_label(ui:&mut egui::Ui,label:&str){let n=(size(ui)*0.7).min(12.5);let(rect,_)=ui.allocate_exact_size(Vec2::new(64.,n*1.45),egui::Sense::hover());ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,label,FontId::proportional(n),ink(ui));}
pub fn pinboard(ui: &egui::Ui) -> bool {
    ui.ctx().data(|data| data.get_temp::<bool>(egui::Id::new("pixel-input-font"))) == Some(false)
}

pub fn control_radius(ui: &egui::Ui) -> f32 {
    if ui.ctx().data(|data| data.get_temp::<bool>(egui::Id::new("cobalt-gelatin"))) == Some(true) {
        5.
    } else if pinboard(ui) {
        8.
    } else {
        0.
    }
}

fn action(ui: &mut egui::Ui, label: &str, selected: bool, enabled: bool, small: bool, filter: bool, primary: bool) -> egui::Response {
    let pin = pinboard(ui);
    let strong = primary || (selected && (filter || pin));
    let fg = if strong {Color32::WHITE} else if selected {INK} else {ink(ui)};
    let n = size(ui) * if small {0.82} else {1.};
    let galley = ui.painter().layout_no_wrap(label.into(),FontId::proportional(n),fg);
    let mark = if filter {n} else {0.};
    let desired = galley.size() + Vec2::new(n * 1.2 + 2. + mark, n * 0.7 + 2.);
    let (rect, response) = ui.allocate_exact_size(desired, if enabled {egui::Sense::click()} else {egui::Sense::hover()});
    let active = enabled && response.hovered();
    let fill = if strong {BLUE} else if selected {CYAN} else if active {soft(ui)} else {face(ui)};
    let radius = control_radius(ui);
    let painter = ui.painter();
    if !pin && enabled && !response.is_pointer_button_down_on() {
        painter.rect_filled(rect.translate(Vec2::splat(2.)),radius,ink(ui));
    }
    painter.rect_filled(rect,radius,if enabled {fill} else {soft(ui)});
    if !pin {painter.rect_stroke(rect,radius,egui::Stroke::new(1.,ink(ui)),egui::StrokeKind::Inside);}
    if response.has_focus() {
        painter.rect_stroke(rect.expand(2.),radius,egui::Stroke::new(2.,if ui.visuals().dark_mode {CYAN} else {BLUE}),egui::StrokeKind::Outside);
    }
    let pos = rect.center() - galley.size()/2. + Vec2::new(mark/2.,0.);
    if filter && selected {
        let c = egui::pos2(pos.x-mark*0.65,rect.center().y);
        painter.add(egui::Shape::line(vec![c+Vec2::new(-n*0.29,0.), c+Vec2::new(-n*0.08,n*0.20), c+Vec2::new(n*0.30,-n*0.23)], egui::Stroke::new(2.,Color32::WHITE)));
    }
    painter.galley(pos,galley,if enabled {fg} else {EDGE});
    response.widget_info(|| if filter {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox,enabled,selected,label)
    } else { egui::WidgetInfo::labeled(egui::WidgetType::Button,enabled,label) });
    response
}

pub fn file_type(ui:&mut egui::Ui,label:&str,selected:bool)->egui::Response {
    action(ui,label,selected,true,true,true,false)
}
pub fn button(ui:&mut egui::Ui,label:&str,selected:bool,enabled:bool,small:bool)->egui::Response {
    action(ui,label,selected,enabled,small,false,false)
}
/// Fixed CRT treatment: one saved on/off control, with keyboard and screen-reader support.
pub fn crt_switch(ui:&mut egui::Ui,on:&mut bool)->egui::Response{
    let n=size(ui)*0.75;let font=FontId::proportional(n);
    let label=ui.painter().layout_no_wrap("CRT".into(),font.clone(),ink(ui));
    let track_width=n*4.8;let height=n*1.8+6.;
    let mut response=ui.add(egui::Button::new("").frame(false).min_size(Vec2::new(label.size().x+track_width+18.,height)));
    if response.clicked(){*on=!*on;response.mark_changed();}
    let rect = response.rect;
    let track = Rect::from_center_size(egui::pos2(rect.right() - track_width / 2., rect.center().y), Vec2::new(track_width, height - 4.));
    let painter = ui.painter();
    let label_top = track.center().y - label.mesh_bounds.center().y;
    painter.galley(egui::pos2(rect.left(), label_top), label, ink(ui));
    painter.rect_filled(track.translate(Vec2::splat(2.)),2.,ink(ui));
    painter.rect_filled(track,2.,if *on{Color32::from_rgb(15,55,50)}else{soft(ui)});
    painter.rect_stroke(track,2.,egui::Stroke::new(1.,ink(ui)),egui::StrokeKind::Inside);
    let accent = if ui.visuals().dark_mode { CYAN } else { BLUE };
    let thumb_width = n * 0.85;
    let thumb_x = if *on { track.right() - thumb_width - 3. } else { track.left() + 3. };
    let thumb = Rect::from_min_size(egui::pos2(thumb_x, track.top() + 3.), Vec2::new(thumb_width, track.height() - 6.));
    painter.rect_filled(thumb, 1., accent);
    painter.rect_stroke(thumb, 1., egui::Stroke::new(1., ink(ui)), egui::StrokeKind::Inside);
    let color = if *on { Color32::from_rgb(157, 255, 196) } else { ink(ui) };
    let state = painter.layout_no_wrap(if *on { "ON" } else { "OFF" }.into(), font, color);
    let painted_center = state.mesh_bounds.center();
    painter.galley(track.center() - painted_center.to_vec2(), state, color);
    if response.has_focus() {
        painter.rect_stroke(rect.expand(2.), 2., egui::Stroke::new(2., accent), egui::StrokeKind::Outside);
    }
    response.widget_info(||egui::WidgetInfo::selected(egui::WidgetType::Checkbox,ui.is_enabled(),*on,"CRT filter"));
    if std::env::args().any(|a|a=="--cobalt-ui-check"){ui.ctx().data_mut(|d|{d.insert_temp(egui::Id::new("crt-switch-rect"),rect);d.insert_temp(egui::Id::new("crt-switch-id"),response.id);});}
    response.on_hover_text("Turn the CRT filter on or off")
}
pub fn ghost(ui:&mut egui::Ui,label:&str,color:Color32,enabled:bool)->egui::Response{
    let n=size(ui)*0.75;let galley=ui.painter().layout_no_wrap(label.into(),FontId::proportional(n),if enabled{color}else{EDGE.gamma_multiply(0.5)});let(rect,response)=ui.allocate_exact_size(galley.size()+Vec2::new(5.,4.),egui::Sense::click());if enabled&&response.hovered(){ui.painter().rect_filled(rect,0.,soft(ui));}ui.painter().galley(rect.center()-galley.size()/2.,galley,color);response
}
pub fn rail(ui:&mut egui::Ui,value:&mut f64,vertical:bool,length:f32,max:f64,color:Color32,label:&str){
    if std::env::args().any(|a|a=="--reliability-ui-check"){let start=ui.next_widget_position();ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new(("rail-check",label)),Rect::from_min_size(start,if vertical{Vec2::new(24.,length)}else{Vec2::new(length,22.)})));}
    let size=if vertical{Vec2::new(24.,length)}else{Vec2::new(length,22.)};let(rect,response)=ui.allocate_exact_size(size,egui::Sense::click_and_drag());if response.clicked()||response.dragged(){response.request_focus();if let Some(p)=response.interact_pointer_pos(){let t=if vertical{(rect.bottom()-7.-p.y)/(rect.height()-14.)}else{(p.x-9.-rect.left())/(rect.width()-18.)};*value=(t as f64).clamp(0.,1.)*max;}}
    if ui.is_enabled()&&response.has_focus(){let delta=ui.input(|i|i.num_presses(egui::Key::ArrowUp) as f64+i.num_presses(egui::Key::ArrowRight) as f64-i.num_presses(egui::Key::ArrowDown) as f64-i.num_presses(egui::Key::ArrowLeft) as f64);*value=(*value+delta*0.01).clamp(0.,max);}
    let color=if ui.is_enabled(){color}else{EDGE.gamma_multiply(0.35)};let t=(*value/max) as f32;let track=if vertical{Rect::from_center_size(rect.center(),Vec2::new(10.,length-14.))}else{Rect::from_center_size(rect.center(),Vec2::new((length-18.).max(1.),10.))};let rounded=pinboard(ui);let radius=if rounded {5.} else {0.};ui.painter().rect_filled(track,radius,soft(ui));let mut fill=track;if vertical{fill.min.y=track.bottom()-track.height()*t;}else{fill.max.x=track.left()+track.width()*t;}ui.painter().rect_filled(fill,radius,color);let center=if vertical{egui::pos2(track.center().x,track.bottom()-track.height()*t)}else{egui::pos2(track.left()+track.width()*t,track.center().y)};if rounded {ui.painter().circle(center,9.,paper(ui),egui::Stroke::new(1.,EDGE));} else {let thumb=Rect::from_center_size(center,if vertical{Vec2::new(22.,14.)}else{Vec2::new(18.,22.)});ui.painter().rect_filled(thumb.translate(Vec2::splat(1.)),0.,ink(ui));ui.painter().rect_filled(thumb,0.,face(ui));ui.painter().rect_stroke(thumb,0.,egui::Stroke::new(1.,ink(ui)),egui::StrokeKind::Inside);}
    number_bubble(ui,&response,value,0.,max,0.01,100.,"%",label);
}
#[derive(Clone,Default)]
struct NumberBubble { keyboard:bool, focus:bool, editing:bool, draft:String, original:f64, rect:Option<Rect>, visible:bool }
fn number_bubble(ui:&mut egui::Ui,response:&egui::Response,value:&mut f64,min:f64,max:f64,step:f64,multiplier:f64,suffix:&str,label:&str){
    let id=response.id.with("number-bubble");let mut state=ui.ctx().data(|d|d.get_temp::<NumberBubble>(id)).unwrap_or_default();
    let pointer=ui.input(|i|i.pointer.hover_pos());let over=pointer.is_some_and(|p|state.visible&&state.rect.is_some_and(|r|r.expand(3.).contains(p)));
    let touch=ui.input(|i|i.events.iter().any(|e|matches!(e,egui::Event::Touch{..})));
    let open=ui.is_enabled()&&(response.double_clicked()||response.clicked()&&touch||response.has_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter)));
    if open {state.focus=true;state.editing=true;state.draft=format!("{:.0}",*value*multiplier);state.original=*value;}
    if ui.input(|i|i.pointer.any_pressed()){state.keyboard=false;}
    if response.has_focus()&&ui.input(|i|i.events.iter().any(|e|matches!(e,egui::Event::Key{pressed:true,..}))){state.keyboard=true;}
    let show=ui.is_enabled()&&(state.editing||response.hovered()||response.dragged()||response.has_focus()&&state.keyboard||over);
    if show {
        let screen=ui.ctx().content_rect();let width=(size(ui)*7.).max(100.).min(screen.width());
        let pos=egui::pos2(response.rect.center().x-width/2.,response.rect.top()-size(ui)*2.2).clamp(screen.min,egui::pos2((screen.right()-width).max(screen.left()),(screen.bottom()-50.).max(screen.top())));
        let area=egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(),|ui|{
            egui::Frame::new().fill(paper(ui)).stroke(egui::Stroke::new(1.,ink(ui))).inner_margin(5.).show(ui,|ui|{ui.set_width(width);ui.horizontal(|ui|{
                if state.editing {
                    let edit=ui.add(egui::TextEdit::singleline(&mut state.draft).desired_width(width-30.).hint_text(label));if state.focus{edit.request_focus();state.focus=false;}
                    let cancel=ui.input(|i|i.key_pressed(egui::Key::Escape));
                    if cancel||edit.lost_focus()||ui.input(|i|i.key_pressed(egui::Key::Enter))&&!open{
                        if cancel{*value=state.original;}else if let Ok(v)=state.draft.trim().parse::<f64>(){let v=v/multiplier;let units=(v-min)/step;if v.is_finite()&&v>=min&&v<=max&&(units-units.round()).abs()<0.00001{*value=v;}}
                        state.editing=false;response.surrender_focus();
                    }
                }else if ui.button(format!("{:.0}",*value*multiplier)).clicked(){state.editing=true;state.draft=format!("{:.0}",*value*multiplier);state.original=*value;state.focus=true;}
                ui.label(suffix);
            });});
        });state.rect=Some(area.response.rect);
    }
    state.visible=show;ui.ctx().data_mut(|d|d.insert_temp(id,state));
}
pub fn numeric_slider(ui:&mut egui::Ui,value:&mut f64,min:f64,max:f64,step:f64,multiplier:f64,suffix:&str,label:&str){
    let response = ui.scope(|ui| {
        let dark = ui.visuals().dark_mode;
        ui.visuals_mut().widgets.inactive.bg_fill = if dark {
            Color32::from_rgb(138, 159, 198)
        } else {
            Color32::from_rgb(97, 116, 186)
        };
        if dark {
            ui.visuals_mut().widgets.inactive.fg_stroke.color = PAPER;
        }
        ui.add(egui::Slider::new(value, min..=max).step_by(step).show_value(false))
    }).inner;
    number_bubble(ui, &response, value, min, max, step, multiplier, suffix, label);
}
pub fn numeric_slider_f32(ui:&mut egui::Ui,value:&mut f32,min:f64,max:f64,step:f64,multiplier:f64,suffix:&str,label:&str){let mut v=*value as f64;numeric_slider(ui,&mut v,min,max,step,multiplier,suffix,label);*value=v as f32;}
pub fn numeric_manual_check()->Result<(),String>{
    let ctx=egui::Context::default();let mut value=0.5;
    let draw=|value:&mut f64,events:Vec<egui::Event>|{let _=ctx.run(egui::RawInput{screen_rect:Some(Rect::from_min_size(egui::Pos2::ZERO,Vec2::new(640.,480.))),events,..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|{ui.add_space(100.);let response=ui.add(egui::Slider::new(value,0.0..=2.0).show_value(false));ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("numeric-check-id"),response.id));number_bubble(ui,&response,value,0.,2.,0.01,100.,"%","Strength");});});};
    let key=|key,modifiers|egui::Event::Key{key,physical_key:None,pressed:true,repeat:false,modifiers};
    draw(&mut value,vec![]);let id=ctx.data(|d|d.get_temp::<egui::Id>(egui::Id::new("numeric-check-id"))).unwrap();
    for (text,expected) in [("137",1.37),("999",1.37)] {
        ctx.memory_mut(|m|m.request_focus(id));draw(&mut value,vec![key(egui::Key::Enter,egui::Modifiers::NONE)]);draw(&mut value,vec![]);
        draw(&mut value,vec![key(egui::Key::A,egui::Modifiers{ctrl:true,command:true,..Default::default()}),egui::Event::Text(text.into())]);
        draw(&mut value,vec![key(egui::Key::Enter,egui::Modifiers::NONE)]);draw(&mut value,vec![]);
        if (value-expected).abs()>0.00001{return Err(format!("Numeric entry {text} produced {value}, expected {expected}"));}
    }
    Ok(())
}
pub fn header(ui:&mut egui::Ui,version:&str){
    let(rect,_)=ui.allocate_exact_size(Vec2::new(ui.available_width(),36.),egui::Sense::hover());let pin = pinboard(ui);
    let text = if pin {ink(ui)} else {Color32::WHITE};
    ui.painter().rect_filled(rect,0.,if pin {paper(ui)} else {BLUE});
    let origin=rect.min+Vec2::new(10.,7.5);for(y,row)in include_str!("../resources/ui/wordmark.txt").lines().enumerate(){for(x,c)in row.bytes().enumerate(){if c==b'#'{ui.painter().rect_filled(Rect::from_min_size(origin+Vec2::new(x as f32*3.,y as f32*3.),Vec2::splat(3.)),0.,text);}}}

    if rect.width()>600.{let meta=ui.painter().layout_no_wrap(version.into(),FontId::proportional(12.),text);ui.painter().galley(egui::pos2(rect.right()-10.-meta.size().x,rect.center().y-meta.size().y/2.),meta,text);}
}
pub fn pager_width(ui:&egui::Ui)->f32{size(ui)*0.75*4.*0.75+22.}
pub fn centered_row<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let width = width.min(ui.available_width()).max(0.);
    ui.vertical_centered(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(width, ui.spacing().interact_size.y),
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), add)
    }).inner
}
pub fn button_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    (ui.painter().layout_no_wrap(label.into(), font, ink(ui)).size().x + 2. * ui.spacing().button_padding.x)
        .max(ui.spacing().interact_size.x)
}
pub fn page_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let n = size(ui);
    ui.painter().layout_no_wrap(label.into(), FontId::proportional(n), ink(ui)).size().x + n * 1.2 + 26.
}
pub fn page_button(ui:&mut egui::Ui,label:&str,next:bool,enabled:bool)->egui::Response{
    let n=size(ui);let color=if enabled{ink(ui)}else{EDGE.gamma_multiply(0.6)};let galley=ui.painter().layout_no_wrap(label.into(),FontId::proportional(n),color);let(rect,response)=ui.allocate_exact_size(galley.size()+Vec2::new(n*1.2+26.,n*0.7+2.),if enabled{egui::Sense::click()}else{egui::Sense::hover()});if enabled{ui.painter().rect_filled(rect.translate(Vec2::splat(2.)),0.,ink(ui));}ui.painter().rect_filled(rect,0.,face(ui));ui.painter().rect_stroke(rect,0.,egui::Stroke::new(1.,if enabled{ink(ui)}else{EDGE}),egui::StrokeKind::Inside);let center=egui::pos2(rect.left()+17.,rect.center().y);let d=if next{1.}else{-1.};ui.painter().line_segment([center+Vec2::new(-d*4.,-5.),center+Vec2::new(d*4.,0.)],egui::Stroke::new(1.5,color));ui.painter().line_segment([center+Vec2::new(d*4.,0.),center+Vec2::new(-d*4.,5.)],egui::Stroke::new(1.5,color));ui.painter().galley(egui::pos2(rect.left()+32.,rect.center().y-galley.size().y/2.),galley,color);response
}
pub fn pager(ui:&mut egui::Ui,forward:bool,enabled:bool)->egui::Response{
    let(rect,response)=ui.allocate_exact_size(Vec2::new(pager_width(ui),22.),if enabled{egui::Sense::click()}else{egui::Sense::hover()});let color=if enabled{ink(ui)}else{EDGE.gamma_multiply(0.55)};let x=if forward{rect.right()-7.}else{rect.left()+5.};let y=rect.center().y;let side=if forward{-4.}else{4.};ui.painter().line_segment([egui::pos2(x+side,y-4.),egui::pos2(x,y)],egui::Stroke::new(1.,color));ui.painter().line_segment([egui::pos2(x,y),egui::pos2(x+side,y+4.)],egui::Stroke::new(1.,color));let galley=ui.painter().layout_no_wrap(if forward{"Next"}else{"Prev"}.into(),FontId::proportional(size(ui)*0.75),color);ui.painter().galley(egui::pos2(if forward{rect.left()}else{rect.left()+14.},y-galley.size().y/2.),galley,color);response
}
pub fn picture_button(ui:&mut egui::Ui,color:Color32,enabled:bool)->egui::Response{
    let(rect,response)=ui.allocate_exact_size(Vec2::new(32.,24.),if enabled{egui::Sense::click()}else{egui::Sense::hover()});let y=rect.center().y;ui.painter().line_segment([egui::pos2(rect.left(),y),egui::pos2(rect.left()+8.,y)],egui::Stroke::new(1.,color));ui.painter().line_segment([egui::pos2(rect.left()+4.,y-4.),egui::pos2(rect.left()+4.,y+4.)],egui::Stroke::new(1.,color));let icon=Rect::from_min_size(egui::pos2(rect.left()+12.,y-7.),Vec2::new(20.,14.));ui.painter().rect_stroke(icon,0.,egui::Stroke::new(2.,color),egui::StrokeKind::Inside);ui.painter().rect_filled(Rect::from_min_size(icon.min+Vec2::new(3.,3.),Vec2::splat(3.)),0.,color);ui.painter().line_segment([icon.min+Vec2::new(4.,11.),icon.min+Vec2::new(10.,5.)],egui::Stroke::new(2.,color));ui.painter().line_segment([icon.min+Vec2::new(10.,5.),icon.min+Vec2::new(16.,11.)],egui::Stroke::new(2.,color));response.on_hover_text("Add reference images")
}
pub fn primary(ui:&mut egui::Ui,label:&str,enabled:bool)->egui::Response{
    action(ui,label,false,enabled,false,false,true)
}
