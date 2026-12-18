//! Opt-in native screenshots using existing UI code, without models or a library writer.
use super::*;

const TIMER_AUDIT_SCENES: [&str; 10] = [
    "timer-closed", "timer-every", "timer-daily", "timer-off", "timer-mode-menu",
    "timer-hour-menu-start", "timer-hour-menu-end", "timer-invalid", "timer-active",
    "timer-max-interval",
];

const TIMER_AUDIT_RECTS: &[&str] = &[
    "header", "clock", "clock-clip", "popup", "actions", "mode", "hour", "save", "cancel", "menu",
    "countdown", "next", "interval",
];

fn timer_audit_dimensions(variant: usize) -> (f32, f32, f32, f32) {
    let width = if variant % 2 == 0 { 1280. } else { 900. };
    let height = if variant % 4 < 2 { 900. } else { 650. };
    let (scale, text) = [(1., 16.), (2., 22.), (0.75, 12.)][variant / 4];
    (width, height, scale, text)
}

fn timer_audit_layout(
    ctx: &egui::Context,
    variant: usize,
    state: usize,
    screenshot_size: [usize; 2],
) -> (bool, serde_json::Value) {
    let viewport = ctx.content_rect();
    let bounds = |name| ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new(format!("index-schedule-{name}"))));
    let to_json = |rect: egui::Rect| [rect.left(), rect.top(), rect.right(), rect.bottom()];
    let in_view = |name| bounds(name).is_some_and(|rect| rect.is_positive() && viewport.contains_rect(rect));
    let in_popup = |name| match (bounds("popup"), bounds(name)) {
        (Some(popup), Some(rect)) => popup.contains_rect(rect) && in_view(name),
        _ => false,
    };
    let disjoint = |left, right| match (bounds(left), bounds(right)) {
        (Some(left), Some(right)) => !left.intersects(right),
        _ => false,
    };
    let active = ctx.data(|data| data.get_temp::<bool>(egui::Id::new("index-schedule-active")));
    let validation = ctx.data(|data| data.get_temp::<bool>(egui::Id::new("index-schedule-validation")));
    let hour_count = ctx.data(|data| data.get_temp::<usize>(egui::Id::new("index-schedule-hour-presented")));
    let (width, height, _, _) = timer_audit_dimensions(variant);
    let matches_size = screenshot_size.iter().zip([width, height])
        .all(|(actual, expected)| (*actual as f32 - expected).abs() <= 1.);

    let clock_visible = match (bounds("clock-clip"), bounds("clock")) {
        (Some(clip), Some(clock)) => clip.contains_rect(clock),
        _ => false,
    };
    let mut passed = matches_size && in_view("clock") && clock_visible && bounds("actions").is_some();
    if matches!(state, 0 | 8) {
        passed &= bounds("popup").is_none() && bounds("menu").is_none() && active == Some(state == 8);
    } else {
        passed &= in_view("popup") && disjoint("popup", "actions") && disjoint("popup", "clock");
        passed &= ["mode", "save", "cancel"].into_iter().all(in_popup) && disjoint("save", "cancel");
        match state {
            1 | 7 | 9 => {
                passed &= in_popup("interval") && disjoint("interval", "mode");
                passed &= bounds("hour").is_none();
            }
            2 | 4..=6 => {
                passed &= in_popup("hour") && disjoint("hour", "mode");
                passed &= bounds("interval").is_none();
            }
            3 => passed &= bounds("hour").is_none() && bounds("interval").is_none(),
            _ => {}
        }
        if matches!(state, 1 | 2 | 4..=6 | 9) {
            passed &= in_popup("countdown") && in_popup("next") && disjoint("countdown", "next");
        } else {
            passed &= bounds("countdown").is_none() && bounds("next").is_none();
        }
        if matches!(state, 4..=6) {
            passed &= in_view("menu");
        } else {
            passed &= bounds("menu").is_none();
        }
        if matches!(state, 5 | 6) {
            passed &= hour_count == Some(24);
        }
        if state == 7 {
            passed &= validation == Some(true);
        }
    }
    let mut details = TIMER_AUDIT_RECTS.iter().map(|&name| (name.into(), serde_json::json!(bounds(name).map(to_json))))
        .collect::<serde_json::Map<_, _>>();
    details.insert("viewport".into(), serde_json::json!(to_json(viewport)));
    details.insert("pixel_size".into(), serde_json::json!(screenshot_size));
    details.insert("hour_count".into(), serde_json::json!(hour_count));
    details.insert("active".into(), serde_json::json!(active));
    details.insert("validation".into(), serde_json::json!(validation));
    details.insert("passed".into(), passed.into());
    (passed, details.into())
}

impl App {
    fn reliability_controls_check(&mut self)->Res<serde_json::Value>{
        let ctx=egui::Context::default();let saved=self.composition.clone();let at=self.reference_at;
        let result=(||->Res<serde_json::Value>{
            for negative in [false,true]{
                self.composition=crate::search::Composition::default();
                let list=if negative{&mut self.composition.negative}else{&mut self.composition.positive};
                list.extend([crate::search::ImageCue::default(),crate::search::ImageCue::default()]);self.reference_at=[0,0];
                let draw=|app:&mut Self,events:Vec<egui::Event>|{let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(500.,500.))),events,..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|{app.approved_stack(ui,negative);});});};
                draw(self,vec![]);draw(self,vec![]);
                let rect=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new(("rail-check","Selected image strength")))).ok_or("Missing strength rail")?;
                let pos=egui::pos2(rect.center().x,rect.top()+7.);
                for pressed in [true,false]{draw(self,vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
                let list=if negative{&self.composition.negative}else{&self.composition.positive};
                if (list[0].weight-2.).abs()>0.001||list[1].weight!=1.||self.composition.positive_strength!=1.||self.composition.negative_strength!=1.{return Err("Strength changed another image or stack multiplier".into());}
                self.reference_at[negative as usize]=1;draw(self,vec![]);
                let list=if negative{&self.composition.negative}else{&self.composition.positive};if list[0].weight!=2.||list[1].weight!=1.{return Err("Image navigation lost individual strengths".into());}
            }
            let texture=egui::TextureId::Managed(731);let output=ctx.run(egui::RawInput::default(),|ctx|{
                crate::crt::begin_frame(ctx);egui::CentralPanel::default().show(ctx,|ui|{let r=egui::Rect::from_min_size(egui::pos2(20.,20.),egui::vec2(30.,30.));crate::crt::preserve_image(ui,r,texture);ui.painter().rect_filled(r,0.,Color32::RED);});crate::crt::crt(ctx,false);
            });
            let images=output.shapes.iter().filter(|s|matches!(&s.shape,egui::Shape::Mesh(m) if m.texture_id==texture)).count();if images!=1{return Err("CRT-off image was missing or replayed".into());}
            Ok(serde_json::json!({"passed":true,"positive_and_negative_independent_strength":true,"navigation_preserves_values":true,"crt_off_original_image_order":true}))
        })();self.composition=saved;self.reference_at=at;result
    }
    fn metadata_lookup_check(&self)->Res<serde_json::Value>{
        let mut lib=Library::open(&self.o.home.join("name-lookup-fixture"))?;
        let base=self.o.home.join("offline-learning");let allowed=base.join("allowed");let hidden=base.join("private");
        let record=|path:PathBuf,page|crate::store::Record{video_ms:None, path,hash:"fixture".into(),size:1,modified:0,kind:"document".into(),snippet:String::new(),chunk:0,pdf:Some(crate::pdf::Location{page,pages:2,visual:true}),vector:Arc::from(vec![0.;768]),search_vector:Arc::from(vec![0.;768])};
        lib.roots.push(crate::store::Root{media:Default::default(),info:RootInfo::default(),records:vec![record(allowed.join("Course One.PDF"),2),record(allowed.join("Course One.PDF"),1),record(allowed.join("Lesson Two.pdf"),1),record(hidden.join("secret.pdf"),1)]});
        let stop=AtomicBool::new(false);let mut q=Query{name_query:Some("COURSE pdf".into()),permission_roots:Some(vec![allowed.clone()]),..Default::default()};
        let hits=crate::search::name_lookup(&lib,&q,&stop)?;if hits.len()!=1||hits[0].pdf.as_ref().map(|p|p.page)!=Some(1){return Err("Metadata lookup did not preserve AND, case or PDF deduplication".into());}
        q.name_query=Some("pdf".into());if crate::search::name_lookup(&lib,&q,&stop)?.len()!=2{return Err("Metadata lookup leaked a denied record".into());}
        q.roots=vec![allowed.clone()];q.excluded_roots=vec![allowed.clone()];if !crate::search::name_lookup(&lib,&q,&stop)?.is_empty(){return Err("Name lookup ignored equal-depth Skip".into());}
        q.excluded_roots.clear();q.only_folder=Some(hidden);if !crate::search::name_lookup(&lib,&q,&stop)?.is_empty(){return Err("Exact folder broadened name lookup permissions".into());}
        q.only_folder=None;q.kinds.clear();if !crate::search::name_lookup(&lib,&q,&stop)?.is_empty(){return Err("Name lookup ignored type filters".into());}
        stop.store(true,Ordering::Relaxed);if crate::search::name_lookup(&lib,&q,&stop).is_ok(){return Err("Name lookup ignored cancellation".into());}
        Ok(serde_json::json!({"passed":true,"offline_metadata_only":true,"permission_before_match":true,"case_and_terms_pdf_dedup":true,"scope_types_cancel":true}))
    }
    fn negative_query_check(&mut self)->Res<serde_json::Value>{
        let(tx,rx)=mpsc::channel();let original=std::mem::replace(&mut self.search_tx,tx);
        let saved=(self.q.clone(),self.composition.clone(),self.remove_draft.clone(),self.want_draft.clone(),self.ready,self.searching,self.pending_scope.clone(),self.error.clone(),self.status.clone());
        self.q=Query::default();self.composition=crate::search::Composition::default();self.composition.removes.push(crate::search::TextCue{text:"anime".into(),weight:0.65});self.remove_draft="nude, raised arms".into();self.want_draft.clear();self.ready=true;self.searching=false;
        self.do_search();let result=(||->Res<()>{let SearchTask::Images(q)=rx.try_recv().map_err(err)? else{return Err("Unexpected name task".into());};if q.negative!="nude, raised arms"||q.negative_weight!=0.5||q.composition.as_ref().unwrap().removes.len()!=1||self.remove_draft!="nude, raised arms"||!self.has_search_input(){return Err("Negative bar was discarded, split, or changed tags".into());}Ok(())})();
        self.search_tx=original;(self.q,self.composition,self.remove_draft,self.want_draft,self.ready,self.searching,self.pending_scope,self.error,self.status)=saved;
        result.map(|_|serde_json::json!({"passed":true,"negative_only_submits":true,"draft_retained_as_one_query":true,"tag_weight_unchanged":true}))
    }
    fn crt_controls_check(&self)->Res<serde_json::Value>{
        let transitions=crate::crt::manual_transition_check()?;
        let mut settings:GuiSettings=serde_json::from_value(serde_json::json!({"design_version":2,"theme":"dark","text_size":22.})).map_err(err)?;
        if !settings.crt{return Err("Existing preferences must restore CRT by default".into());}
        let path=self.o.home.join("crt-preferences.json");crate::preferences::merge(&path,"unrelated",serde_json::json!({"preserved":true}))?;
        settings.crt=false;settings.save(&path)?;let loaded=GuiSettings::load(&path);
        if loaded!=settings||read_json::<serde_json::Value>(&path)?["unrelated"]["preserved"]!=true{return Err("CRT preference round trip changed another setting".into());}
        let ctx=egui::Context::default();settings.apply(&ctx);let mut on=true;
        let draw=|on:&mut bool,events:Vec<egui::Event>|{let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(500.,300.))),events,..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|{crate::approved_ui::crt_switch(ui,on);});});};
        draw(&mut on,vec![]);draw(&mut on,vec![]);let rect=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new("crt-switch-rect"))).ok_or("Missing CRT switch")?;let pos=rect.center();
        for pressed in [true,false]{draw(&mut on,vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
        if on{return Err("CRT switch pointer activation failed".into());}
        let id=ctx.data(|d|d.get_temp::<egui::Id>(egui::Id::new("crt-switch-id"))).ok_or("Missing CRT switch focus ID")?;ctx.memory_mut(|m|m.request_focus(id));
        for pressed in [true,false]{draw(&mut on,vec![egui::Event::Key{key:egui::Key::Space,physical_key:None,pressed,repeat:false,modifiers:egui::Modifiers::NONE}]);}
        if !on{return Err("CRT switch keyboard activation failed".into());}
        Ok(serde_json::json!({"passed":true,"missing_preference_defaults_on":true,"off_preference_survives_reload":true,"other_settings_preserved":true,"actual_pointer_and_space_activation":true,"transitions":transitions}))
    }
    fn asynchronous_paste_check(&mut self,ctx:&egui::Context)->Res<serde_json::Value>{
        let saved=self.q.image.clone();self.q.image=None;let image=image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64,40,image::Rgba([27,79,121,133])));let expected=image.to_rgba8();let(tx,rx)=mpsc::channel();
        self.prepare_paste(move||{rx.recv().map_err(err)?;Ok(image)});
        if self.paste_result.is_none()||self.q.image.is_some(){return Err("Reference paste did not return while its decoder was waiting".into());}
        tx.send(()).map_err(err)?;let deadline=Instant::now()+Duration::from_secs(10);
        while self.paste_result.is_some()&&Instant::now()<deadline{self.poll(ctx);std::thread::sleep(Duration::from_millis(2));}
        let path=self.q.image.clone().ok_or("Asynchronous reference paste did not complete")?;let pixels=crate::rpc::decoded(&path)?.to_rgba8();self.q.image=saved;
        if pixels!=expected{return Err("Asynchronous paste changed full image pixels or alpha".into());}
        Ok(serde_json::json!({"passed":true,"ui_returns_before_clipboard_decode":true,"full_saved_pixels_and_alpha_exact":true,"system_clipboard_untouched":true}))
    }
    fn reference_gap_check(&mut self)->Res<serde_json::Value>{
        let ctx=egui::Context::default();self.gui.apply(&ctx);let saved=(self.q.clone(),self.composition.clone(),self.reference_at,self.chat_ad.take(),self.chat_ad_dismissed,self.tab,self.gui.show_chat_ad);self.chat_ad_dismissed=false;self.gui.show_chat_ad=true;self.tab=0;
        let references=self.composition.positive.clone();let mut rows=vec![];
        let result=(||->Res<()>{for count in [0,1,2]{self.composition.positive=references.iter().take(count).cloned().collect();self.q.image=None;self.q.ignore_image=None;
            for _ in 0..2{let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1280.,1400.))),..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|{ui.horizontal_wrapped(|ui|self.chat_banner(ui));ui.separator();self.composer_ui(ui);});});}
            let types=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new("search-types-rect"))).ok_or("Missing file-type row")?;let banner=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new("search-banner-rect"))).ok_or("Missing banner")?;
            rows.push((count,types.top(),types.top()-banner.bottom()));
        }if rows.iter().any(|(_,top,gap)|(*top-rows[0].1).abs()>1.||*gap<0.){return Err(format!("Reference addition moved file-type controls or overlapped the header banner: {rows:?}"));}Ok(())})();
        (self.q,self.composition,self.reference_at,self.chat_ad,self.chat_ad_dismissed,self.tab,self.gui.show_chat_ad)=saved;result.map(|_|serde_json::json!({"passed":true,"reference_counts_and_row_top_and_gap":rows}))
    }
    fn filter_disclosure_check(&mut self)->Res<()> {
        let ctx=egui::Context::default();
        self.gui.apply(&ctx);
        let id=egui::Id::new("filter-disclosure-check");
        let mut frame=0;
        let mut draw=|events:Vec<egui::Event>| {
            frame+=1;
            let input=egui::RawInput{time:Some(frame as f64*0.5),events,screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1250.,1600.))),..Default::default()};
            let _=ctx.run(input,|ctx|{egui::CentralPanel::default().show(ctx,|ui|self.composer_ui(ui));});
        };
        let state=||ctx.data(|d|d.get_temp::<(egui::Id,egui::Rect,bool)>(id)).ok_or("Missing Filter disclosure");
        draw(vec![]);draw(vec![]);
        for expected in [false,true] {
            let (_,rect,open)=state()?;
            if open==expected{return Err("Filter started in an unexpected state".into());}
            let pos=rect.center();
            for pressed in [true,false] {
                draw(vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);
            }
            draw(vec![]);draw(vec![]);
            if state()?.2!=expected{return Err("Filter did not toggle from a pointer click".into());}
        }
        Ok(())
    }
    fn folder_table_interaction_check(&mut self)->Res<serde_json::Value>{
        let ctx=egui::Context::default();self.gui.apply(&ctx);
        let saved=(self.scope.clone(),self.excluded_scope.clone(),self.q.only_folder.clone(),self.expanded_folders.clone());
        self.scope.clear();self.excluded_scope.clear();self.q.only_folder=None;self.expanded_folders.clear();
        let root=self.folder_tree.keys[*self.folder_tree.roots.first().ok_or("Folder table fixture has no root")?].clone();
        let draw=|app:&mut Self,events:Vec<egui::Event>|{let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1100.,800.))),events,..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|app.folder_table_ui(ui,700.));});};
        let click=|app:&mut Self,kind:&str|->Res<()>{
            let rect=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new(("folder-table-control",kind,&root)))).ok_or_else(||format!("Missing folder table {kind} control"))?;let pos=rect.center();
            for pressed in [true,false]{draw(app,vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}Ok(())
        };
        let result=(||->Res<()>{
            draw(self,vec![]);draw(self,vec![]);
            click(self,"include")?;if !self.scope.contains(&root)||self.excluded_scope.contains(&root){return Err("Folder Include checkbox did not apply its rule".into());}
            click(self,"skip")?;if self.scope.contains(&root)||!self.excluded_scope.contains(&root){return Err("Folder Skip checkbox did not replace Include".into());}
            click(self,"skip")?;if self.has_folder_filters(){return Err("Clearing the folder rule did not restore all folders".into());}
            click(self,"expand")?;if !self.expanded_folders.contains(&root){return Err("Folder table did not expand its root".into());}
            click(self,"expand")?;if self.expanded_folders.contains(&root){return Err("Folder table did not collapse its root".into());}
            if ctx.data(|d|d.get_temp::<bool>(egui::Id::new("folder-toggles-contained")))!=Some(true){return Err("A folder expander overlaps another row or its icon".into());}Ok(())
        })();
        (self.scope,self.excluded_scope,self.q.only_folder,self.expanded_folders)=saved;
        result.map(|_|serde_json::json!({"passed":true,"actual_pointer_clicks":true,"include_skip_mutually_exclusive":true,"cleared_rule_restores_all":true,"expand_collapse":true}))
    }
    fn negative_entry_check(&mut self)->Res<serde_json::Value>{
        let saved=self.composition.removes.clone();let mut cases=Vec::new();
        for draft in ["drawn, anime, nude","drawn,anime,nude,","nude,raised arms,anime",", nude,, raised arms, ,anime,","nude\r\nraised arms\nanime"] {
            self.composition.removes.clear();self.remove_draft=draft.into();self.add_cue(true);
            let expected=if draft.starts_with("drawn"){vec!["drawn","anime","nude"]}else{vec!["nude","raised arms","anime"]};
            if self.composition.removes.iter().map(|v|v.text.as_str()).collect::<Vec<_>>()!=expected||self.composition.removes.iter().any(|v|v.weight!=1.)||!self.remove_draft.is_empty(){return Err(format!("Negative phrase entry failed: {draft}"));}
            cases.push(serde_json::json!({"draft":draft,"tags":self.composition.removes}));
        }
        self.composition.removes[0].weight=0.65;self.remove_draft="NUDE, nude, anime, ,".into();self.add_cue(true);
        if self.composition.removes.len()!=3||self.composition.removes[0].weight!=0.65{return Err("Duplicate negatives changed tags or existing influence".into());}
        self.remove_draft=" , , ".into();self.add_cue(true);if !self.remove_draft.is_empty()||self.composition.removes.len()!=3{return Err("Empty negative segments were not ignored".into());}
        self.composition.removes=(0..19).map(|i|crate::search::TextCue{text:format!("tag {i}"),weight:1.}).collect();
        self.remove_draft="extra one, extra two".into();self.add_cue(true);
        if self.composition.removes.len()!=19||self.remove_draft!="extra one, extra two"||self.error.is_none(){return Err("Negative overflow changed the draft or existing tags".into());}
        self.error=None;self.remove_draft="extra one".into();self.add_cue(true);if self.composition.removes.len()!=20||!self.remove_draft.is_empty(){return Err("Final negative tag slot failed".into());}
        self.remove_draft.clear();self.composition.removes=saved;
        Ok(serde_json::json!({"passed":true,"cases":cases,"duplicates_keep_influence":true,"empty_segments_ignored":true,"overflow_is_atomic":true,"twenty_tags_supported":true}))
    }
    fn cobalt_prepare_scene(&mut self,ctx:&egui::Context,index:usize){
        let server_check=std::env::args().any(|a|a=="--server-ui-check");let names_check=server_check||std::env::args().any(|a|a=="--name-lookup-ui-check");
        let timer_audit = std::env::args().any(|a| a == "--index-schedule-audit");
        let timer_check = timer_audit || std::env::args().any(|a| a == "--index-schedule-ui-check");
        let variant=if timer_audit {index/TIMER_AUDIT_SCENES.len()} else if timer_check {index/2} else if names_check{index}else{index/9};let scene=if timer_check {1} else if names_check{7}else{index%9};let large=variant>=2;
        let capture=std::env::args().any(|a|a=="--crt-capture");
        let (width, height, scale, text) = if timer_audit {
            ctx.data_mut(|data| {
                for name in TIMER_AUDIT_RECTS {
                    data.remove::<egui::Rect>(egui::Id::new(format!("index-schedule-{name}")));
                }
                data.remove::<bool>(egui::Id::new("index-schedule-active"));
                data.remove::<bool>(egui::Id::new("index-schedule-validation"));
                data.remove::<usize>(egui::Id::new("index-schedule-hour-presented"));
                data.insert_temp(egui::Id::new("index-schedule-audit-state"), (index % TIMER_AUDIT_SCENES.len()) as u8);
            });
            timer_audit_dimensions(variant)
        } else {
            let short = std::env::args().any(|arg| arg == "--cobalt-short-ui-check");
            let height = if short { 650. } else if capture { 1100. } else { 900. };
            (if variant%2==0 {1280.} else {900.}, height, if large {2.} else {1.}, if large {22.} else {16.})
        };
        let gelatin = std::env::args().any(|a| a == "--gelatin-ui-check");
        let pixel_sidebar = std::env::args().any(|a| a == "--pixel-sidebar-ui-check");
        self.gui.interface = if pixel_sidebar { GuiSettings::default().interface }
            else if gelatin { "cobalt-gelatin".into() }
            else if std::env::args().any(|a|a=="--pinboard-ui-check") { "cobalt-pinboard".into() }
            else { "pixel".into() };
        self.gui.crt=!std::env::args().any(|a|a=="--crt-off-ui-check");self.gui.scale=scale;self.gui.text_size=text;self.gui.theme=if std::env::args().any(|a|a=="--cobalt-dark-ui-check"){"dark"}else{"light"}.into();self.gui.apply(ctx);let pixels=ctx.pixels_per_point();ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(900./pixels,650./pixels)));ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(width/pixels,height/pixels)));
        if gelatin {
            self.diagnostic_evidence["gelatin_crt_enabled"] = self.gui.crt_enabled().into();
        }
        if pixel_sidebar {
            self.diagnostic_evidence["theme"] = self.gui.interface.clone().into();
            self.diagnostic_evidence["crt_enabled"] = self.gui.crt_enabled().into();
        }
        self.tab=if server_check{self.server.config.public_url="https://refseek-test.example".into();self.server.config.lan=std::env::args().any(|a|a=="--server-lan-ui-check");4}else{match scene{1=>1,2=>2,7=>3,_=>0}};self.chat.open=scene==3;self.chat.popped=false;self.preview=None;self.pdf_preview=None;self.gallery_classic=scene==4;self.gui.show_names=scene!=8||variant%2==0;self.gallery_layout=None;self.chat_ad_dismissed=std::env::args().any(|a|a=="--ad-dismissed-check"||a=="--ad-dismissed-empty-check");if std::env::args().any(|a|a=="--ad-dismissed-empty-check"){self.composition.positive.clear();self.composition.negative.clear();self.q.image=None;self.q.ignore_image=None;}
        self.names.active=names_check;
        if names_check{self.names.draft="pdf".into();self.names.applied="pdf".into();self.names.hits=self.hits.iter().filter(|h|h.pdf.as_ref().is_some_and(|p|p.page==1)).cloned().collect();self.names.visible.clear();for hit in &self.names.hits{for parent in hit.path.ancestors().skip(1){self.names.visible.insert(key(parent));}}let root=self.o.home.clone();self.folder_tree=FolderTree::new(vec![SearchFolder{path:root.clone(),files:4,depth:0},SearchFolder{path:root.join("verification"),files:1,depth:1}]);self.names.scope=Some(self.folder_selection());}
        if server_check && std::env::args().any(|a|a=="--server-account-ui-check") { self.server.new_account_for_check(); }
        if names_check && std::env::args().any(|arg| arg == "--map-label-ui-check") {
            if let Some(&root) = self.folder_tree.roots.first() {
                ctx.data_mut(|data| {
                    data.insert_temp(egui::Id::new("folder-table-selection"), self.folder_tree.keys[root].clone());
                    data.insert_temp(egui::Id::new("map-label-capture-scroll"), large);
                });
            }
        }
        if scene==7{self.expanded_folders=self.folder_tree.roots.iter().map(|i|self.folder_tree.keys[*i].clone()).collect();}
        if scene==5{self.preview=self.hits.iter().find(|h|h.kind=="image").map(|h|h.path.clone());}
        if scene==6{if let Some(hit)=self.hits.iter().find(|h|h.pdf.is_some()).cloned(){self.open_pdf(&hit);}}
        if scene==7&&std::env::args().any(|a|a=="--folder-map-ui-check") {
            let args=std::env::args().collect::<Vec<_>>();
            if let Some(path)=args.iter().position(|a|a=="--folder-map-report").and_then(|i|args.get(i+1)) {
                if let Ok(report)=read_json::<crate::folder_map::Report>(&PathBuf::from(path)) {
                    let base=report.base.clone().unwrap();let mut rows=vec![SearchFolder{path:base.clone(),files:report.files,depth:0}];
                    for folder in &report.folders{if !folder.direct{rows.push(SearchFolder{path:folder.path.clone(),files:folder.files,depth:1});}}
                    self.folder_tree=FolderTree::new(rows);ctx.data_mut(|d|d.insert_temp(egui::Id::new("location-map-selection"),0usize));
                    self.catalog_generation=report.generation.parse().unwrap_or(0);self.folder_map.mode=if report.mode=="search"{2}else{1};
                    self.folder_map.report=Some(report);self.folder_map.result_signature=Some(self.folder_request(ctx).signature());
                }
            }
        }
        self.layout_checks.clear();self.screenshot_at=Some(Instant::now()+Duration::from_millis(700));
    }
    pub(super) fn cobalt_ui_check(&mut self,ctx:&egui::Context){
        if std::env::args().any(|a| a == "--server-account-refresh-check") {
            if let Err(error) = self.account_refresh_ui_check(ctx) {
                let _ = save_json(&self.o.report, &serde_json::json!({"passed":false,"error":error}));
                self.stop();
            }
            return;
        }
        if self.smoke_stage==0 {
            let result=(||->Res<()>{if self.q.kinds.contains("text"){return Err("txtfiles search must default off".into());}let assets=self.o.assets.clone().ok_or("UI check needs --assets")?;let mut images=std::fs::read_dir(assets.join("validation")).map_err(err)?.filter_map(Result::ok).map(|e|e.path()).filter(|p|p.extension().is_some_and(|e|e.eq_ignore_ascii_case("jpg"))).take(6).collect::<Vec<_>>();images.sort();if images.len()<3{return Err("UI fixtures missing".into());}
                self.o.choose_connection=false;self.ready=true;self.busy=false;self.stopped=true;self.assets=Some(assets);self.backend="UI fixture · no model started".into();self.status="Isolated native layout verification".into();self.q.text="figure drawing".into();self.composition.wants=vec![crate::search::TextCue{text:"gesture and movement".into(),weight:0.5}];self.composition.removes=vec![crate::search::TextCue{text:"3D render".into(),weight:1.}];self.composition.positive=images[..2].iter().map(|p|crate::search::ImageCue{path:Some(p.clone()),..Default::default()}).collect();self.composition.negative=vec![crate::search::ImageCue{path:Some(images[2].clone()),..Default::default()}];
                for(index,path)in images.iter().enumerate(){let im=crate::previews::load(path,None,crate::previews::THUMB_SIDE,&self.o.home.join("data/previews"))?.to_rgba8();let color=egui::ColorImage::from_rgba_unmultiplied([im.width() as usize,im.height() as usize],&im);let texture=ctx.load_texture(format!("ui-fixture-{index}"),color,egui::TextureOptions::LINEAR);for large in [false,true]{self.textures.insert((path.clone(),None,large.into()),texture.clone());}self.hits.push(Hit{video:None, path:path.clone(),kind:"image".into(),snippet:String::new(),pdf:None,score:0.9-index as f64*0.02,positive:0.9-index as f64*0.02,penalty:0.});}
                let pdf=self.o.home.join("verification/ui-fixture.pdf");let paper=image::RgbaImage::from_fn(300,420,|x,y|if x<3||x>296||y<3||y>416{image::Rgba([20,30,70,255])}else if y<55{image::Rgba([146,201,238,255])}else{image::Rgba([255,253,243,255])});let color=egui::ColorImage::from_rgba_unmultiplied([300,420],paper.as_raw());let texture=ctx.load_texture("ui-pdf-page",color,egui::TextureOptions::LINEAR);for page in 1..=5{self.textures.insert((pdf.clone(),Some(page),super::PictureKind::Strip),texture.clone());for large in [false,true]{self.textures.insert((pdf.clone(),Some(page),large.into()),texture.clone());}if page<=3{self.hits.push(Hit{video:None, path:pdf.clone(),kind:"document".into(),snippet:String::new(),pdf:Some(crate::pdf::Location{page,pages:5,visual:true}),score:0.7-page as f64*0.02,positive:0.7,penalty:0.});}}self.pdf_pages.insert(pdf,5);
                let mut root=RootInfo::default();root.path=images[0].parent().unwrap().into();root.files=images.len()+1;root.vectors=self.hits.len();self.roots=vec![root];let map_root=self.o.home.join("UI folders");let mut folders=vec![SearchFolder{path:map_root.clone(),files:6000,depth:0}];for(i,name)in ["Draw and gesture references","People","Chinese figure drawing","Force","Morpho - fat and skin folds","Morpho - simplified anatomy","References","Anatomy","Unknown - anime","Unknown - photographs","37","Animals","Bugs","Anime","Armor and weapons","Artstation - AUK","Artstation - graf","Warriors","A-poses","Couple poses","Dynamic poses","On the knee with sword","Static poses","Sword 2","Sword and skulls","T-poses","With the axe","With the rifles","With the stick","With the sword","Couple references","Guns and props","Dress references"].iter().enumerate(){folders.push(SearchFolder{path:map_root.join(name),files:((1800./(i+1) as f64) as usize).max(3),depth:1});}self.folder_tree=FolderTree::new(folders);self.dimension_locked=true;
                let positive=self.composition.positive.clone();let negative=self.composition.negative.clone();let path=positive[0].path.clone().unwrap();self.q.image=Some(path.clone());self.sync_composer();if self.q.image.is_some(){return Err("Legacy reference field was not consumed".into());}self.composition.positive.retain(|c|c.path.as_ref()!=Some(&path));self.sync_composer();if self.composition.positive.iter().any(|c|c.path.as_ref()==Some(&path)){return Err("Removed reference came back".into());}self.composition.positive=positive;
                self.open_reference_preview(false);if self.preview.as_ref()!=self.composition.positive[0].path.as_ref(){return Err("Positive reference did not open viewer".into());}self.open_reference_preview(true);if self.preview.as_ref()!=negative[0].path.as_ref(){return Err("Negative reference did not open viewer".into());}self.preview=None;
                self.chat.attach_action=Some(crate::chat::AttachAction::Reference);self.chat_attachments();if self.chat.attachments.len()!=1||self.chat.error.is_some(){return Err("Selected composer reference did not attach to chat".into());}self.chat.attachments.clear();self.chat.screenshot_fixture();self.chat.open=false;Ok(())})();
            if let Err(e)=result{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}
            if std::env::args().any(|a| a == "--invite-log-ui-check") {
                if let Err(error) = self.server.seed_invite_log_for_check(&self.o.home) {
                    let _ = save_json(&self.o.report, &serde_json::json!({"passed":false,"error":error}));
                    self.stop();
                    return;
                }
            }
            if std::env::args().any(|a|a=="--reliability-ui-check"){if let Err(e)=self.reliability_controls_check(){let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}}
            let metadata=match self.metadata_lookup_check(){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}};
            let negative_query=match self.negative_query_check(){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}};
            let crt=match self.crt_controls_check(){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}};
            let negative_entry=match self.negative_entry_check(){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}};
            let paste=match self.asynchronous_paste_check(ctx){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}};
            if let Err(e)=self.filter_disclosure_check(){let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}
            let gap=match self.reference_gap_check(){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}};

            let server_tree=if std::env::args().any(|a|a=="--server-ui-check"){match self.server_tree_check(){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}}}else{serde_json::Value::Null};
            let server_accounts=if std::env::args().any(|a|a=="--server-ui-check"){match self.server_account_check(){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}}}else{serde_json::Value::Null};
            let folder_table=if std::env::args().any(|a|a=="--folder-table-ui-check"){match self.preview_scope_check().and_then(|_|self.folder_table_interaction_check()){Ok(v)=>v,Err(e)=>{let _=save_json(&self.o.report,&serde_json::json!({"passed":false,"error":e}));self.stop();return;}}}else{serde_json::Value::Null};
            self.diagnostic_evidence=serde_json::json!({"screens":[],"no_model_started":true,"metadata_lookup":metadata,"negative_query":negative_query,"crt_controls":crt,"negative_entry":negative_entry,"filter_pointer_close_and_open":true,"reference_gap":gap,"asynchronous_paste":paste,"folder_table":folder_table,"server_tree":server_tree,"server_accounts":server_accounts,"composer_behavior":{"legacy_reference_consumed":true,"removed_reference_stays_removed":true,"both_references_open_viewer":true,"chat_uses_selected_reference":true}});self.smoke_stage=1;self.cobalt_prepare_scene(ctx,0);return;
        }
        if std::env::args().any(|a|a=="--filter-capture") {
            if let Some((id,_,_))=ctx.data(|d|d.get_temp::<(egui::Id,egui::Rect,bool)>(egui::Id::new("filter-disclosure-check"))) {
                if let Some(mut disclosure)=egui::collapsing_header::CollapsingState::load(ctx,id) {
                    if disclosure.is_open(){disclosure.set_open(false);disclosure.store(ctx);}
                }
            }
        }
        if self.screenshot_at.is_some_and(|t|Instant::now()>=t){self.screenshot_at=None;ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));}
        for event in ctx.input(|i|i.events.clone()){if let egui::Event::Screenshot{image,..}=event{
            let index=self.smoke_stage as usize-1;let server_check=std::env::args().any(|a|a=="--server-ui-check");let names_check=server_check||std::env::args().any(|a|a=="--name-lookup-ui-check");
            let timer_audit = std::env::args().any(|a| a == "--index-schedule-audit");
            let timer_check = timer_audit || std::env::args().any(|a| a == "--index-schedule-ui-check");
            let state = index % TIMER_AUDIT_SCENES.len();
            let variant=if timer_audit {index/TIMER_AUDIT_SCENES.len()} else if timer_check {index/2} else if names_check{index}else{index/9};
            let scene=if timer_audit { TIMER_AUDIT_SCENES[state] } else if timer_check {if index%2==0 {"library-timer-closed"} else {"library-timer-open"}} else if server_check{"server"}else if names_check{"map-names"}else{["search","library","settings","chat","classic","image","pdf","map","pinterest"][index%9]};
            let path=self.o.home.join("verification").join(format!("cobalt-{variant}-{scene}.png"));let _=std::fs::create_dir_all(path.parent().unwrap());let raw=image.pixels.iter().flat_map(|p|p.to_array()).collect::<Vec<_>>();let saved=image::save_buffer(&path,&raw,image.size[0] as u32,image.size[1] as u32,image::ColorType::Rgba8).is_ok();let visible=ctx.data(|d|d.get_temp::<u32>(egui::Id::new("aspect-visible-options"))).unwrap_or(0);self.diagnostic_evidence["aspect_options_visible"]=visible.into();
            let mut timer_passed = true;
            if timer_audit {
                let (ok, details) = timer_audit_layout(ctx, variant, state, image.size);
                timer_passed = ok;
                self.layout_checks.insert("index-timer".into(), details);
            } else if timer_check {
                let viewport = ctx.content_rect();
                let bounds = |name| ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new(name)));
                let header = bounds("index-schedule-header");
                let clock = bounds("index-schedule-clock");
                let popup = bounds("index-schedule-popup");
                let actions = bounds("index-schedule-actions");
                let in_view = |rect: egui::Rect| viewport.contains_rect(rect);
                timer_passed = clock.is_some_and(in_view) && (index%2==0
                    || popup.is_some_and(|rect| in_view(rect) && actions.is_some_and(|actions| !rect.intersects(actions))));
                let to_json = |rect: egui::Rect| [rect.left(),rect.top(),rect.right(),rect.bottom()];
                self.layout_checks.insert("index-timer".into(), serde_json::json!({
                    "header":header.map(to_json),"clock":clock.map(to_json),
                    "popup":if index%2==0 {None} else {popup.map(to_json)},
                    "actions":actions.map(to_json),
                    "viewport":to_json(viewport)
                }));
            }
            let passed=saved&&timer_passed&&self.layout_checks.values().all(|v|v["horizontal_overflow"]!=true&&v["vertical_overflow"]!=true)&&(!std::env::args().any(|a|a=="--aspect-menu-check")||visible==8);
            self.diagnostic_evidence["screens"].as_array_mut().unwrap().push(serde_json::json!({"variant":variant,"scene":scene,"saved":saved,"passed":passed,"layout":self.layout_checks,"screenshot":path,"scale":self.gui.scale,"text":self.gui.text_size}));
            self.smoke_stage+=1;let count=if timer_audit {12*TIMER_AUDIT_SCENES.len()} else if timer_check {8} else if names_check{4}else if std::env::args().any(|a|a=="--crt-capture"||a=="--aspect-menu-check"){1}else{36};if index+1==count{self.diagnostic_evidence["passed"]=serde_json::json!(self.diagnostic_evidence["screens"].as_array().unwrap().iter().all(|r|r["passed"]==true));let _=save_json(&self.o.report,&self.diagnostic_evidence);self.stop();}else{self.cobalt_prepare_scene(ctx,index+1);}
        }}
    }
}
