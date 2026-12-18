//! Existing folder scope controls beside the shared Search result renderer.
use super::*;
use crate::{approved_ui as skin, folder_labels::ContentLevel};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Selection {
    include: Vec<String>,
    skip: Vec<String>,
    only: Option<PathBuf>,
    pdfs: Vec<PathBuf>,
    skipped_pdfs: Vec<PathBuf>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum PreviewSkip {
    Folder(String),
    Pdf(PathBuf),
}

impl PreviewSkip {
    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Folder(a), Self::Folder(b)) => a == b,
            (Self::Pdf(a), Self::Pdf(b)) => same_pdf(a, b),
            _ => false,
        }
    }
}

pub(super) struct PreviewSkipChange {
    target: PreviewSkip,
    previous_folder_include: bool,
    previous_pdf_include: Option<PathBuf>,
    previous_direct: Option<PathBuf>,
}

fn same_pdf(a: &Path, b: &Path) -> bool {
    crate::server_paths::identity(a) == crate::server_paths::identity(b)
}

#[derive(Default)]
pub(super) struct PdfPicker {
    draft: String,
    hits: Vec<Hit>,
    pending: bool,
    ticket: u64,
    status: String,
}

impl PdfPicker {
    pub(super) fn invalidate(&mut self) {
        self.ticket = self.ticket.wrapping_add(1);
        self.pending = false;
        self.hits.clear();
        self.status.clear();
    }

    pub(super) fn complete(&mut self, ticket: u64, result: Res<Vec<Hit>>) {
        if ticket != self.ticket { return; }
        self.pending = false;
        match result {
            Ok(hits) => {
                self.status = if hits.is_empty() { "No indexed PDFs found.".into() } else { String::new() };
                self.hits = hits;
            }
            Err(error) => self.status = error,
        }
    }
}

#[derive(Default)]
pub(super) struct Names {
    pub draft:String,pub applied:String,pub submitted:String,pub active:bool,pub pending:bool,pub discard:bool,
    pub hits:Vec<Hit>,pub page:usize,pub rendering:bool,pub visible:HashSet<String>,pub collapsed:HashSet<String>,
    pub submitted_scope:Option<Selection>,
    pub scope:Option<Selection>,
    pub layout:Option<(usize,usize,u32,bool,Vec<Vec<usize>>)>,
}

#[derive(Default)]
pub(super) struct MapLabelEditor {
    show_hidden: bool,
    draft: Option<MapLabelDraft>,
    pub(super) saving: bool,
}

struct MapLabelDraft {
    path: PathBuf,
    original: Label,
    label: Label,
}

impl App {
    pub(super) fn can_edit_map_labels(&self) -> bool {
        self.o.server && self.o.remote.is_none() && self.o.readonly_source.is_none()
    }

    fn map_label_editor_ui(&mut self, ui: &mut egui::Ui, path: &Path, saved: Label) {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        ui.add(egui::Label::new(RichText::new(name).strong()).truncate())
            .on_hover_text(display_path(path));
        let editor = &mut self.map_label_editor;
        let mut draft = editor.draft.as_ref()
            .filter(|draft| draft.path == *path && draft.original == saved)
            .map_or(saved, |draft| draft.label);
        for (checked, label) in [
            (&mut draft.spicy, "Spicy"),
            (&mut draft.degenerate, "Degenerate"),
            (&mut draft.course, "Course"),
        ] {
            ui.add_enabled(!editor.saving, egui::Checkbox::new(checked, label));
        }
        let can_save = self.ready && !self.busy && !editor.saving && draft != saved;
        let save = ui.add_enabled(can_save, egui::Button::new("Save labels"))
            .on_hover_text("Apply these labels to this folder and its subfolders.")
            .clicked();
        editor.draft = Some(MapLabelDraft { path: path.to_path_buf(), original: saved, label: draft });
        if save {
            match self.tx.send(Command::Labels { path: path.to_path_buf(), label: draft, expected: saved, library_editor: false }) {
                Ok(()) => {
                    editor.saving = true;
                    ui.close();
                }
                Err(_) => self.error = Some("The library worker is unavailable.".into()),
            }
        }
    }

    pub(super) fn with_name_results<R>(&mut self,action:impl FnOnce(&mut Self)->R)->R{
        std::mem::swap(&mut self.hits,&mut self.names.hits);std::mem::swap(&mut self.page,&mut self.names.page);std::mem::swap(&mut self.gallery_layout,&mut self.names.layout);self.names.rendering=true;
        let result=action(self);self.names.rendering=false;std::mem::swap(&mut self.hits,&mut self.names.hits);std::mem::swap(&mut self.page,&mut self.names.page);std::mem::swap(&mut self.gallery_layout,&mut self.names.layout);result
    }
    pub(super) fn lookup_names(&mut self){
        if !self.ready||self.searching||self.folder_map.busy{return;}
        if self.names.draft.trim().is_empty(){self.names.active=false;return;}
        let mut query = Query {
            name_query: Some(self.names.draft.trim().into()),
            roots: self.scope.iter().map(PathBuf::from).collect(),
            excluded_roots: self.excluded_scope.iter().map(PathBuf::from).collect(),
            only_folder: self.q.only_folder.clone(),
            included_pdfs: self.q.included_pdfs.clone(),
            excluded_pdfs: self.q.excluded_pdfs.clone(),
            kinds: self.q.kinds.clone(),
            ignore_useless_pages: self.gui.ignore_useless_pages,
            ..Default::default()
        };
        query.set_content_level(self.gui.content_level());
        self.names.pending=true;self.names.discard=false;self.names.submitted_scope=Some(self.folder_selection());self.names.submitted=self.names.draft.trim().into();self.searching=true;self.error=None;self.search_cancel.store(false,Ordering::Relaxed);self.status="Finding indexed files and folders…".into();
        if self.search_tx.send(SearchTask::Images(query)).is_err(){self.searching=false;self.names.pending=false;self.error=Some("Search worker is unavailable".into());}
    }
    fn name_controls(&mut self,ui:&mut egui::Ui){
        ui.label("Find files and folders");
        let input=skin::input(ui,&mut self.names.draft,"Search indexed names and extensions",false);
        let submit=input.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter));
        ui.horizontal_wrapped(|ui|{
            if skin::button(ui,"Find names",false,self.ready&&!self.searching,false).clicked()||submit{self.lookup_names();}
            if skin::button(ui,"Clear names",false,true,true).clicked(){if self.names.pending{self.search_cancel.store(true,Ordering::Relaxed);self.names.discard=true;}self.names.active=false;self.names.draft.clear();self.preview=None;self.pdf_preview=None;}
            if self.names.pending&&skin::button(ui,"Cancel names",false,true,true).clicked(){self.search_cancel.store(true,Ordering::Relaxed);self.names.discard=true;}
        });
        if self.names.active{ui.small(format!("{} · {}",counted(self.names.hits.len(), "indexed file"),self.names.applied));}
        ui.add_space(8.);
    }
    pub(super) fn folder_table_ui(&mut self,ui:&mut egui::Ui,height:f32){
        let summary = ui.small(format!("{} included · {} skipped",self.scope.len(),self.excluded_scope.len()));
        let labels = if self.o.remote.is_some() {
            Some(Arc::new(self.map_labels.clone()))
        } else {
            let library = self.o.readonly_source.as_deref().unwrap_or(&self.o.data);
            crate::folder_labels::load(library).ok()
        };
        ui.small("Share = % of the parent's indexed files.").on_hover_text("Include and Skip apply to descendants. Deeper rules win; equal-depth Skip wins. With no Include rules, all indexed folders except Skip are searched.");
        if let Some(path)=&self.q.only_folder{ui.add(egui::Label::new(format!("Direct files only: {}",display_path(path))).truncate()).on_hover_text(display_path(path));}
        let can_edit = self.can_edit_map_labels();
        let capture = if can_edit && self.o.gui_smoke {
            ui.ctx().data(|data| data.get_temp::<bool>(egui::Id::new("map-label-capture-scroll")))
        } else {
            None
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("Collapse all").clicked() {
                if self.names.active { self.names.collapsed = self.names.visible.clone(); }
                else { self.expanded_folders.clear(); }
            }
            if ui.button("All folders").clicked() { self.clear_folder_filters(); }
            if can_edit {
                ui.checkbox(&mut self.map_label_editor.show_hidden, "Show hidden folders")
                    .on_hover_text("Show folder names in Map for labeling. Search visibility still follows Settings.");
            }
        });
        let show_hidden = can_edit && self.map_label_editor.show_hidden;
        if self.folder_tree.folders.is_empty(){ui.label("No indexed folders. Add a folder in Library to begin.");return;}
        let sort_id=ui.make_persistent_id("folder-table-sort");
        let(mut column,mut descending)=ui.ctx().data(|d|d.get_temp::<(usize,bool)>(sort_id)).unwrap_or((2,true));
        let n=skin::size(ui);let font=skin::input_font(ui);let row_height=(n*1.55+6.).max(26.);
        let rule_width=|label:&str|ui.painter().layout_no_wrap(label.into(),font.clone(),skin::ink(ui)).size().x+16.;
        let share_width=n*5.5+12.;let files_width=n*5.+12.;let include_width=rule_width("Include");let skip_width=rule_width("Skip");
        let labels_width = if can_edit { rule_width("Labels") + 12. } else { 0. };
        let fixed=share_width+files_width+include_width+skip_width+labels_width;
        let bar_width=ui.spacing().scroll.bar_width+ui.spacing().scroll.bar_inner_margin+4.;
        let min_label_width = n * 4.;
        let min_name_width = (n * if can_edit { 9. } else { 14. })
            .max(43. + row_height + min_label_width + 5.);
        let table_width=ui.available_width().max(fixed+min_name_width+bar_width);
        let name_width=table_width-fixed-bar_width;
        let all_widths=[name_width,share_width,files_width,include_width,skip_width,labels_width];
        let widths = &all_widths[..if can_edit { 6 } else { 5 }];
        let viewport_height=height.min(ui.available_height()).max(row_height*3.);
        egui::ScrollArea::horizontal().id_salt("folder-table-horizontal").max_width(ui.available_width()).auto_shrink([false,true]).max_height(viewport_height).show(ui,|ui|{
            ui.set_min_width(table_width);ui.spacing_mut().item_spacing.y=0.;
            let(header,_)=ui.allocate_exact_size(egui::vec2(table_width-bar_width,row_height),egui::Sense::hover());
            ui.painter().rect_filled(header,0.,skin::face(ui));
            let mut x=header.left();
            for(index,(label,&width))in ["Folder","Share","Files","Include","Skip","Labels"].into_iter().zip(widths).enumerate(){
                let cell=egui::Rect::from_min_size(egui::pos2(x,header.top()),egui::vec2(width,row_height));
                let mut child=ui.new_child(egui::UiBuilder::new().max_rect(cell.shrink2(egui::vec2(5.,2.))));
                let response=child.add(egui::Label::new(RichText::new(label).strong().color(if column==index{if ui.visuals().dark_mode{skin::CYAN}else{skin::BLUE}}else{skin::ink(ui)})).sense(if index<3{egui::Sense::click()}else{egui::Sense::hover()}));
                if column==index{let c=egui::pos2(cell.right()-7.,cell.center().y);let d=if descending{1.}else{-1.};ui.painter().add(egui::Shape::convex_polygon(vec![c+egui::vec2(-3.,-d*2.),c+egui::vec2(3.,-d*2.),c+egui::vec2(0.,d*2.)],skin::ink(ui),egui::Stroke::NONE));}
                if index<3&&response.on_hover_text("Sort sibling folders; click again to reverse").clicked(){if column==index{descending=!descending;}else{column=index;descending=index!=0;}}
                ui.painter().vline(cell.right(),cell.y_range(),egui::Stroke::new(1.,skin::EDGE.gamma_multiply(0.5)));x+=width;
            }
            ui.ctx().data_mut(|d|d.insert_temp(sort_id,(column,descending)));
            let ordered=|indices:&[usize]|{let mut v=indices.to_vec();v.sort_by(|a,b|{let primary=if column==0{self.folder_tree.keys[*a].cmp(&self.folder_tree.keys[*b])}else{self.folder_tree.folders[*a].files.cmp(&self.folder_tree.folders[*b].files)};let primary=if descending{primary.reverse()}else{primary};primary.then(self.folder_tree.keys[*a].cmp(&self.folder_tree.keys[*b]))});v};
            let mut stack=ordered(&self.folder_tree.roots).into_iter().rev().map(|i|(i,0usize)).collect::<Vec<_>>();let mut rows=Vec::new();
            while let Some((i,depth))=stack.pop(){
                let visible=(!self.names.active||self.names.visible.contains(&self.folder_tree.keys[i]))
                    && (self.o.remote.is_some() || labels.as_ref().is_some_and(|labels| {
                        show_hidden || labels.content_level(&self.folder_tree.folders[i].path) <= self.gui.content_level()
                    }));
                if !visible {continue;}
                rows.push((i,depth));if self.names.active&&!self.names.collapsed.contains(&self.folder_tree.keys[i])||!self.names.active&&self.expanded_folders.contains(&self.folder_tree.keys[i]){stack.extend(ordered(&self.folder_tree.children[i]).into_iter().rev().map(|child|(child,depth+1)));}}
            let mut area = egui::ScrollArea::vertical().id_salt("search-folder-tree")
                .max_height((viewport_height-row_height-bar_width).max(row_height*2.))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
            if let Some(PreviewSkip::Folder(target)) = &self.reveal_skip {
                if let Some(position) = rows.iter().position(|(i, _)| self.folder_tree.keys[*i] == *target) {
                    area = area.vertical_scroll_offset(position as f32 * row_height);
                    self.reveal_skip = None;
                }
            }
            let scroll = area.show_rows(ui, row_height, rows.len(), |ui,range|{
                for row in range{
                    let(i,depth)=rows[row];let folder=&self.folder_tree.folders[i];let path=folder.path.clone();let count=folder.files;let k=self.folder_tree.keys[i].clone();
                    let parent_count=self.folder_tree.parents[i].map(|parent|self.folder_tree.folders[parent].files).unwrap_or(count);
                    let share=if parent_count==0{0.}else{count as f64/parent_count as f64};
                    let name=if depth==0{display_path(&path)}else{path.file_name().unwrap_or_default().to_string_lossy().into_owned()};let has_children=!self.folder_tree.children[i].is_empty();
                    let(rect,_)=ui.allocate_exact_size(egui::vec2(table_width-bar_width,row_height),egui::Sense::hover());
                    let level = labels.as_ref().map(|labels| labels.content_level(&path)).unwrap_or_default();
                    let spicy = level != ContentLevel::Standard;
                    let course=labels.as_ref().is_some_and(|l|l.course(&path));
                    let selection=egui::Id::new("folder-table-selection");let selected=ui.ctx().data(|d|d.get_temp::<String>(selection)).as_deref()==Some(k.as_str());
                    ui.painter().rect_filled(rect,0.,if selected || self.is_preview_skip(&PreviewSkip::Folder(k.clone())){skin::soft(ui)}else if row%2==0{skin::paper(ui)}else{skin::face(ui).gamma_multiply(0.45)});
                    let mut x=rect.left();let mut cells=Vec::new();for &width in widths{cells.push(egui::Rect::from_min_size(egui::pos2(x,rect.top()),egui::vec2(width,row_height)));x+=width;ui.painter().vline(x,rect.y_range(),egui::Stroke::new(1.,skin::EDGE.gamma_multiply(0.25)));}
                    let label_start = 43. + if spicy { row_height } else { 0. };
                    let inset = (depth as f32 * 14.).min((name_width - label_start - min_label_width - 5.).max(0.));
                    let left = cells[0].left() + inset;
                    let mut child=ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    let toggle_rect=egui::Rect::from_center_size(egui::pos2(left+11.,rect.center().y),egui::vec2(18.,18.));
                    if has_children{
                        let open=if self.names.active{!self.names.collapsed.contains(&k)}else{self.expanded_folders.contains(&k)};let toggle=child.interact(toggle_rect,child.id().with(("folder-toggle",&k)),egui::Sense::click()).on_hover_text(if open{"Collapse folder"}else{"Expand folder"});
                        ui.painter().rect_filled(toggle_rect,0.,skin::face(ui));ui.painter().rect_stroke(toggle_rect,0.,egui::Stroke::new(1.,skin::EDGE),egui::StrokeKind::Inside);
                        let c=toggle_rect.center();ui.painter().line_segment([c-egui::vec2(4.,0.),c+egui::vec2(4.,0.)],egui::Stroke::new(1.5,skin::ink(ui)));if !open{ui.painter().line_segment([c-egui::vec2(0.,4.),c+egui::vec2(0.,4.)],egui::Stroke::new(1.5,skin::ink(ui)));}
                        toggle.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,true,format!("{} {}",if open{"Collapse"}else{"Expand"},display_path(&path))));
                        if self.o.gui_smoke{ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new(("folder-table-control","expand",&k)),toggle.rect));}
                        if toggle.clicked(){if self.names.active{if open{self.names.collapsed.insert(k.clone());}else{self.names.collapsed.remove(&k);}}else if open{self.expanded_folders.remove(&k);}else{self.expanded_folders.insert(k.clone());}}
                    }
                    if self.o.gui_smoke{let contained=rect.contains_rect(toggle_rect);ui.ctx().data_mut(|d|{let id=egui::Id::new("folder-toggles-contained");let old=d.get_temp::<bool>(id).unwrap_or(true);d.insert_temp(id,old&&contained);});}
                    let icon=egui::Rect::from_center_size(egui::pos2(left+31.,rect.center().y),egui::vec2(15.,11.));ui.painter().rect_filled(icon,1.,if labels.as_ref().map(|l|l.spicy(&path)).unwrap_or(false){Color32::from_rgb(255,112,0)}else{Color32::from_rgb(232,187,63)});ui.painter().rect_stroke(icon,1.,egui::Stroke::new(1.,skin::EDGE),egui::StrokeKind::Inside);
                    if course{let dvd=egui::Rect::from_min_size(icon.right_bottom()-egui::vec2(6.,6.),egui::vec2(8.,8.));ui.painter().rect_filled(dvd,0.,Color32::from_rgb(217,230,255));ui.painter().rect_stroke(dvd,0.,egui::Stroke::new(1.,skin::EDGE),egui::StrokeKind::Inside);ui.painter().rect_filled(egui::Rect::from_center_size(dvd.center(),egui::vec2(2.,2.)),0.,skin::EDGE);}
                    if self.o.gui_smoke{ui.ctx().data_mut(|d|{let id=egui::Id::new("folder-toggles-contained");let old=d.get_temp::<bool>(id).unwrap_or(true);d.insert_temp(id,old&&rect.contains_rect(icon)&&!toggle_rect.intersects(icon));});}
                    if spicy{let fire=egui::Rect::from_min_size(egui::pos2(left+43.,rect.top()+2.),egui::vec2(row_height*0.82,row_height-4.));crate::folder_labels::flame(ui,fire);ui.painter().vline(rect.left()+1.,rect.y_range(),egui::Stroke::new(3.,Color32::from_rgb(255,113,0)));}
                    let name=format!("{}{}{}",name,match level {ContentLevel::Standard => "", ContentLevel::Spicy => " · Spicy", ContentLevel::Degenerate => " · Degenerate"},if course{" · Course"}else{""});
                    let label_rect=egui::Rect::from_min_max(egui::pos2(left+label_start,rect.top()+3.),egui::pos2(cells[0].right()-5.,rect.bottom()-3.));
                    if self.o.gui_smoke {
                        ui.ctx().data_mut(|data| {
                            let id = egui::Id::new("folder-toggles-contained");
                            let contained = data.get_temp::<bool>(id).unwrap_or(true)
                                && cells[0].contains_rect(label_rect)
                                && label_rect.width() >= min_label_width - 0.01;
                            data.insert_temp(id, contained);
                        });
                    }
                    let mut name_ui=child.new_child(egui::UiBuilder::new().max_rect(label_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
                    if name_ui.add(egui::Label::new(name).truncate().sense(egui::Sense::click())).on_hover_text(display_path(&path)).clicked(){ui.ctx().data_mut(|d|d.insert_temp(selection,k.clone()));}
                    let bar=cells[1].shrink2(egui::vec2(3.,4.));ui.painter().rect_filled(bar,0.,skin::soft(ui));let mut fill=bar;fill.max.x=fill.left()+fill.width()*share.clamp(0.,1.) as f32;
                    ui.painter().rect_filled(fill,0.,if ui.visuals().dark_mode{Color32::from_rgb(57,79,125)}else{Color32::from_rgb(177,194,255)});
                    ui.painter().text(bar.center(),egui::Align2::CENTER_CENTER,format!("{:.1}%",share*100.),font.clone(),skin::ink(ui));
                    ui.painter().text(egui::pos2(cells[2].right()-7.,rect.center().y),egui::Align2::RIGHT_CENTER,count.to_string(),font.clone(),skin::ink(ui));
                    let mut include=self.scope.contains(&k);let mut skip=self.excluded_scope.contains(&k);
                    let checkbox_rect=|cell:egui::Rect|egui::Rect::from_center_size(cell.center(),egui::vec2(24.,24.));
                    let inc=child.put(checkbox_rect(cells[3]),egui::Checkbox::new(&mut include,"")).on_hover_text(format!("Include {}",display_path(&path)));
                    inc.widget_info(||egui::WidgetInfo::selected(egui::WidgetType::Checkbox,true,include,format!("Include {}",display_path(&path))));
                    if inc.changed(){self.q.only_folder=None;if include{self.scope.insert(k.clone());self.excluded_scope.remove(&k);self.forget_preview_skip(&PreviewSkip::Folder(k.clone()));skip=false;}else{self.scope.remove(&k);}}
                    let exc=child.put(checkbox_rect(cells[4]),egui::Checkbox::new(&mut skip,"")).on_hover_text(format!("Skip {}",display_path(&path)));
                    if self.o.gui_smoke{ui.ctx().data_mut(|d|{d.insert_temp(egui::Id::new(("folder-table-control","include",&k)),inc.rect);d.insert_temp(egui::Id::new(("folder-table-control","skip",&k)),exc.rect);});}
                    exc.widget_info(||egui::WidgetInfo::selected(egui::WidgetType::Checkbox,true,skip,format!("Skip {}",display_path(&path))));
                    if exc.changed() {
                        let source = PreviewSkip::Folder(k.clone());
                        if skip {
                            self.q.only_folder = None;
                            self.excluded_scope.insert(k.clone());
                            self.scope.remove(&k);
                        } else {
                            self.excluded_scope.remove(&k);
                            if !self.is_preview_skip(&source) { self.q.only_folder = None; }
                            self.forget_preview_skip(&source);
                        }
                    }
                    if can_edit && let Some(labels) = &labels {
                        let mut cell = child.new_child(egui::UiBuilder::new()
                            .id_salt(("folder-labels", &k))
                            .max_rect(cells[5].shrink2(egui::vec2(4., 2.)))
                            .layout(egui::Layout::top_down(egui::Align::Center)));
                        let title = format!("Edit labels for {}", display_path(&path));
                        let response = cell.button("Edit").on_hover_text(&title);
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &title));
                        if selected && let Some(large) = capture {
                            if large {
                                response.scroll_to_me(Some(egui::Align::Center));
                            }
                            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&response));
                        }
                        egui::Popup::menu(&response)
                            .width(n * 10.)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| self.map_label_editor_ui(ui, &path, labels.get(&path)));
                    }
                    ui.painter().hline(rect.x_range(),rect.bottom(),egui::Stroke::new(1.,skin::EDGE.gamma_multiply(0.2)));
                }
            });skin::scroll_chrome(ui,&scroll);
        });
        if capture == Some(true) {
            summary.scroll_to_me(Some(egui::Align::TOP));
        }
    }
    pub(super) fn folder_selection(&self)->Selection{
        let mut include=self.scope.iter().cloned().collect::<Vec<_>>();include.sort();
        let mut skip=self.excluded_scope.iter().cloned().collect::<Vec<_>>();skip.sort();
        Selection {
            include,
            skip,
            only: self.q.only_folder.clone(),
            pdfs: self.q.included_pdfs.clone(),
            skipped_pdfs: self.q.excluded_pdfs.clone(),
        }
    }
    pub(super) fn folder_summary_ui(&mut self,ui:&mut egui::Ui){
        ui.horizontal_wrapped(|ui|{
            ui.label(if self.has_folder_filters(){format!("Folders: {} included · {} skipped{}",self.scope.len(),self.excluded_scope.len(),if self.q.only_folder.is_some(){" · direct files only"}else{""})}else{"Folders: all indexed locations".into()});
            if skin::button(ui,"Choose folders in Map",false,true,true).clicked(){self.tab=3;}
            if ui.add_enabled(!self.preview_skips.is_empty(), egui::Button::new("Undo last preview skip")).clicked() {
                self.undo_preview_skip();
            }
        });
        if !self.q.included_pdfs.is_empty() || !self.q.excluded_pdfs.is_empty() {
            ui.small(format!("PDFs: {} selected · {} skipped", self.q.included_pdfs.len(), self.q.excluded_pdfs.len()));
            self.pdf_choices_ui(ui, false);
        }
        if !self.names.rendering && self.tab == 0 && self.result_scope.as_ref().is_some_and(|scope| scope != &self.folder_selection()) {
            ui.small("Scope changed. Press Search to refresh these results.");
        }
    }

    pub(super) fn pdf_toggle_ui(&mut self, ui: &mut egui::Ui, path: &Path, label: &str) {
        let mut selected = self.q.included_pdfs.iter().any(|p| same_pdf(p, path));
        if ui.checkbox(&mut selected, label).on_hover_text(display_path(path)).changed() {
            if selected {
                self.q.excluded_pdfs.retain(|p| !same_pdf(p, path));
                self.forget_preview_skip(&PreviewSkip::Pdf(path.to_path_buf()));
                self.q.included_pdfs.push(path.to_path_buf());
                self.q.included_pdfs.sort();
            } else {
                self.q.included_pdfs.retain(|p| !same_pdf(p, path));
            }
        }
    }

    pub(super) fn preview_score_ui(&self, ui: &mut egui::Ui, path: &Path, page: Option<u32>) {
        if self.gui.show_scores && !self.names.rendering {
            if let Some(hit) = self.hits.iter().find(|hit| hit.path == path && hit.pdf.as_ref().map(|p| p.page) == page) {
                ui.small(format!("{:.0}%", hit.score * 100.));
            }
        }
    }

    pub(super) fn preview_skip_ui(&mut self, ui: &mut egui::Ui, path: &Path, pdf: bool) {
        ui.menu_button("Skip", |ui| self.preview_skip_choices(ui, path, pdf));
    }

    pub(super) fn result_skip_ui(&mut self, ui: &mut egui::Ui, hit: &Hit) {
        ui.menu_button("Skip", |ui| {
            self.preview_skip_choices(ui, &hit.path, crate::pdf::is_pdf(&hit.path));
            let page = hit.pdf.as_ref().map(|pdf| pdf.page);
            if (hit.kind == "image" || page.is_some()) && self.useless_report_button(ui, &hit.path, page) {
                ui.close();
            }
        });
    }

    fn preview_skip_choices(&mut self, ui: &mut egui::Ui, path: &Path, pdf: bool) {
        if pdf && ui.add_enabled(!self.q.excluded_pdfs.iter().any(|p| same_pdf(p, path)), egui::Button::new("Skip this PDF")).clicked() {
            self.record_preview_skip(PreviewSkip::Pdf(path.into()));
            ui.close();
        }
        if let Some(folder) = path.parent() {
            let target = key(folder);
            if ui.add_enabled(!self.excluded_scope.contains(&target), egui::Button::new("Skip this folder")).clicked() {
                for parent in folder.ancestors().skip(1) {
                    let parent = key(parent);
                    self.names.collapsed.remove(&parent);
                    self.expanded_folders.insert(parent);
                }
                self.record_preview_skip(PreviewSkip::Folder(target));
                ui.close();
            }
        }
    }

    fn record_preview_skip(&mut self, selection: PreviewSkip) {
        let (previous_folder_include, previous_pdf_include, previous_direct) = match &selection {
            PreviewSkip::Folder(path) => {
                if !self.excluded_scope.insert(path.clone()) { return; }
                let included = self.scope.remove(path);
                let direct = self.q.only_folder.take_if(|folder| key(folder) == *path);
                (included, None, direct)
            }
            PreviewSkip::Pdf(path) => {
                if self.q.excluded_pdfs.iter().any(|item| same_pdf(item, path)) { return; }
                let included = self.q.included_pdfs.iter().find(|item| same_pdf(item, path)).cloned();
                self.q.included_pdfs.retain(|item| !same_pdf(item, path));
                self.q.excluded_pdfs.push(path.clone());
                self.q.excluded_pdfs.sort();
                (false, included, None)
            }
        };
        self.reveal_skip = Some(selection.clone());
        self.preview_skips.push(PreviewSkipChange {
            target: selection, previous_folder_include, previous_pdf_include, previous_direct,
        });
    }

    fn is_preview_skip(&self, selection: &PreviewSkip) -> bool {
        self.preview_skips.iter().any(|item| item.target.matches(selection))
    }

    fn forget_preview_skip(&mut self, selection: &PreviewSkip) {
        self.preview_skips.retain(|item| !item.target.matches(selection));
        if self.reveal_skip.as_ref().is_some_and(|target| target.matches(selection)) {
            self.reveal_skip = None;
        }
    }

    fn undo_preview_skip(&mut self) {
        let Some(change) = self.preview_skips.pop() else { return; };
        if self.reveal_skip.as_ref().is_some_and(|selection| selection.matches(&change.target)) {
            self.reveal_skip = None;
        }
        match change.target {
            PreviewSkip::Folder(path) => {
                self.excluded_scope.remove(&path);
                if change.previous_folder_include { self.scope.insert(path); }
                if self.q.only_folder.is_none() { self.q.only_folder = change.previous_direct; }
            }
            PreviewSkip::Pdf(path) => {
                self.q.excluded_pdfs.retain(|item| !same_pdf(item, &path));
                if let Some(included) = change.previous_pdf_include {
                    self.q.included_pdfs.push(included);
                    self.q.included_pdfs.sort();
                }
            }
        }
    }

    fn pdf_choice_name(path: &Path) -> String {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(parent) = path.parent().and_then(Path::file_name) {
            format!("{name} · {}", parent.to_string_lossy())
        } else {
            name.into_owned()
        }
    }

    fn pdf_choices_ui(&mut self, ui: &mut egui::Ui, in_map: bool) {
        for path in self.q.included_pdfs.clone() {
            self.pdf_toggle_ui(ui, &path, &Self::pdf_choice_name(&path));
        }
        for path in self.q.excluded_pdfs.clone() {
            let mark = PreviewSkip::Pdf(path.clone());
            let highlighted = self.is_preview_skip(&mark);
            let label = format!("Skip {}", Self::pdf_choice_name(&path));
            let text = RichText::new(label).background_color(if highlighted && in_map { skin::soft(ui) } else { Color32::TRANSPARENT });
            let mut skipped = true;
            let response = ui.checkbox(&mut skipped, text).on_hover_text(display_path(&path));
            if in_map && self.reveal_skip.as_ref() == Some(&mark) {
                response.scroll_to_me(Some(egui::Align::Center));
                self.reveal_skip = None;
            }
            if response.changed() {
                self.q.excluded_pdfs.retain(|item| item != &path);
                self.forget_preview_skip(&mark);
            }
        }
        if !self.q.included_pdfs.is_empty() && ui.button("Clear PDF selection").clicked() {
            self.q.included_pdfs.clear();
        }
    }

    pub(super) fn pdf_scope_ui(&mut self, ui: &mut egui::Ui) {
        let mut header = egui::CollapsingHeader::new("PDFs").id_salt("pdf-map-scope");
        if matches!(self.reveal_skip, Some(PreviewSkip::Pdf(_))) {
            header = header.open(Some(true));
        }
        header.show(ui, |ui| {
            if !self.q.included_pdfs.is_empty() || !self.q.excluded_pdfs.is_empty() {
                ui.small(format!("{} selected · {} skipped", self.q.included_pdfs.len(), self.q.excluded_pdfs.len()));
            }
            egui::ScrollArea::vertical().id_salt("pdf-map-choices").max_height(120.).show(ui, |ui| {
                self.pdf_choices_ui(ui, true);
            });
            let input = skin::input(ui, &mut self.pdf_picker.draft, "Filter by PDF name", false);
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = self.ready && !self.pdf_picker.pending;
            if ui.add_enabled(ready, egui::Button::new("Find PDFs")).clicked() || enter && ready {
                self.pdf_picker.invalidate();
                let mut query = Query {
                    name_query: Some(self.pdf_picker.draft.trim().into()),
                    pdf_picker: true,
                    ignore_useless_pages: self.gui.ignore_useless_pages,
                    ..Default::default()
                };
                query.set_content_level(self.gui.content_level());
                self.pdf_picker.pending = self.search_tx.send(SearchTask::PdfPicker(self.pdf_picker.ticket, query)).is_ok();
                if !self.pdf_picker.pending { self.pdf_picker.status = "PDF lookup is unavailable.".into(); }
            }
            if self.pdf_picker.pending { ui.spinner(); }
            if !self.pdf_picker.status.is_empty() { ui.small(&self.pdf_picker.status); }
            let paths: Vec<_> = self.pdf_picker.hits.iter().map(|hit| hit.path.clone()).collect();
            egui::ScrollArea::vertical().id_salt("pdf-map-results").max_height(150.).show_rows(
                ui, ui.spacing().interact_size.y, paths.len(), |ui, range| {
                for path in &paths[range] {
                    self.pdf_toggle_ui(ui, path, &display_path(path));
                }
            });
        });
    }

    pub(super) fn preview_scope_check(&mut self) -> Res<()> {
        let folder = self.o.home.join("scope-fixture");
        let before = self.folder_selection();
        let book = folder.join("Course notes.pdf");
        let second = folder.join("Second/Course notes.pdf");
        let previous_includes = self.q.included_pdfs.clone();
        let previous_direct = self.q.only_folder.replace(folder.clone());
        self.q.included_pdfs = vec![book.clone(), second.clone()];
        let include = key(&folder);
        self.scope.insert(include.clone());
        self.record_preview_skip(PreviewSkip::Folder(include.clone()));
        self.record_preview_skip(PreviewSkip::Pdf(book.clone()));
        let changed = self.folder_selection() != before
            && !self.scope.contains(&include)
            && self.excluded_scope.contains(&include)
            && self.q.only_folder.is_none()
            && self.q.included_pdfs == [second.clone()]
            && !self.q.pdf_scope().allows(&book, true)
            && self.q.pdf_scope().allows(&second, true);
        self.undo_preview_skip();
        let pdf_undone = self.q.included_pdfs.contains(&book)
            && self.q.pdf_scope().allows(&book, true) && self.excluded_scope.contains(&include);
        self.undo_preview_skip();
        let folder_undone = self.scope.remove(&include) && !self.excluded_scope.contains(&include)
            && self.q.only_folder.as_ref() == Some(&folder);
        self.q.only_folder = previous_direct;
        self.q.included_pdfs = previous_includes;
        if !(changed && pdf_undone && folder_undone && self.folder_selection() == before) {
            return Err("Preview Skip or Undo changed an unrelated scope rule".into());
        }
        Ok(())
    }

    fn map_search_controls_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Map");
        ui.horizontal_wrapped(|ui|{
            if skin::primary(ui,"Search library",self.ready&&!self.searching&&!self.folder_map.busy).clicked(){self.do_search();}
            if self.searching{ui.spinner();if skin::button(ui,"Cancel",false,true,true).clicked(){self.search_cancel.store(true,Ordering::Relaxed);}}
            if skin::button(ui,"Edit search",false,true,true).clicked(){self.tab=0;}
            if self.has_folder_filters()&&skin::button(ui,"Search all folders",false,true,true).clicked(){self.search_all_folders();}
        });
        ui.add_space(8.);
        self.name_controls(ui);
    }

    pub(super) fn location_map_ui(&mut self,ui:&mut egui::Ui){
        if self.media.course.is_some(){self.course_ui(ui);return;}
        let width = ui.available_width();
        if width>1000.&&self.gui.text_size<20.{
            self.map_search_controls_ui(ui);
            let height = ui.available_height().max(140.);
            let side=(width*0.55).max(570.);
            ui.horizontal_top(|ui|{
                ui.allocate_ui_with_layout(egui::vec2(side,height),egui::Layout::top_down(egui::Align::Min),|ui|{
                    self.folder_scope_ui(ui,height);
                });
                ui.allocate_ui_with_layout(egui::vec2((width-side-ui.spacing().item_spacing.x).max(100.),height),egui::Layout::top_down(egui::Align::Min),|ui|{
                    let scroll=egui::ScrollArea::vertical().id_salt("map-results").max_height(height).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui,|ui|self.map_results_ui(ui));skin::scroll_chrome(ui,&scroll);
                });
            });
        }else{
            let height = ui.available_height().max(140.);
            let scroll=egui::ScrollArea::vertical().id_salt("map-stacked").max_height(height).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui,|ui|{
                self.map_search_controls_ui(ui);
                self.folder_scope_ui(ui,(height*0.45).clamp(140.,420.));
                ui.add_space(16.);
                self.map_results_ui(ui);
            });skin::scroll_chrome(ui,&scroll);
        }
    }
    fn map_results_ui(&mut self,ui:&mut egui::Ui){
        if self.names.active{
            if self.names.scope.as_ref()!=Some(&self.folder_selection()){ui.label("Scope changed. Find names again to refresh.");}
            if self.names.hits.is_empty(){ui.label("No indexed files or folders match these names.");return;}
            self.with_name_results(|app|{app.result_layout_ui(ui);app.results_ui(ui);});return;
        }
        if self.result_scope.as_ref().is_some_and(|scope|scope!=&self.folder_selection()){
            ui.label("Scope changed. Press Search to refresh these results.");ui.add_space(8.);
        }
        self.result_layout_ui(ui);self.results_ui(ui);
    }
}
