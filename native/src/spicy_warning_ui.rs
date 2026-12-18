use super::*;
use crate::folder_labels::ContentLevel;

impl App {
    fn apply_content_visibility(&mut self, level: ContentLevel) {
        self.gui.show_spicy = level >= ContentLevel::Spicy;
        self.gui.show_degenerate = level >= ContentLevel::Degenerate;
        if let Some(remote) = &self.o.remote {
            remote.client.content_level.store(level as u8, Ordering::Relaxed);
        }
        self.q.set_content_level(level);
        if let Err(error) = self.gui.save(&self.o.home.join("data/settings.json")) {
            self.error = Some(error);
        }
        self.invalidate_content_views();
    }

    pub(super) fn invalidate_content_views(&mut self) {
        self.pdf_picker.invalidate();
        self.search_cancel.store(true, Ordering::Relaxed);
        self.hits.clear();
        self.names = approved_map::Names::default();
        self.preview = None;
        self.pdf_preview = None;
        self.selected_result = None;
        self.gif_preview.clear();
        self.textures.clear();
        self.requested.clear();
        self.thumb_tx.clear();
        self.gallery_layout = None;
        self.result_scope = None;
        self.pending_scope = None;
        self.folder_map.report = None;
        self.media.stop();
        self.media.active = false;
        self.media.course = None;
    }

    pub(super) fn content_visibility_ui(&mut self, ui: &mut egui::Ui) {
        let level = self.gui.content_level();
        let mut spicy = level >= ContentLevel::Spicy;
        if ui.checkbox(&mut spicy, "Show spicy content").changed() {
            if spicy {
                let warning = if self.o.remote.is_some() {
                    Ok(self.spicy_warning.clone())
                } else {
                    crate::spicy_warning::load(&self.o.home)
                };
                match warning {
                    Ok(text) => self.pending_spicy_warning = Some((ContentLevel::Spicy, text)),
                    Err(error) => self.error = Some(error),
                }
            } else {
                self.apply_content_visibility(ContentLevel::Standard);
            }
        }
        let mut degenerate = self.gui.content_level() == ContentLevel::Degenerate;
        if ui.checkbox(&mut degenerate, "Show degenerate content").changed() {
            if degenerate {
                self.pending_spicy_warning = Some((ContentLevel::Degenerate,
                    "Degenerate folders may contain more explicit material. Enabling this also shows Spicy folders.".into()));
            } else {
                self.apply_content_visibility(ContentLevel::Spicy);
            }
        }
    }
    pub(super) fn spicy_warning_window(&mut self, ctx: &egui::Context) {
        let Some((level, text))=self.pending_spicy_warning.clone() else{return;};
        let degenerate = level == ContentLevel::Degenerate;
        let mut accept=false; let mut cancel=false;
        let response=egui::Modal::new(egui::Id::new("spicy-warning")).show(ctx,|ui|{
            ui.set_width((ctx.content_rect().width()-48.).clamp(180.,560.));
            ui.heading(if degenerate {"Before enabling Degenerate"} else {"Before enabling Spicy"});
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height()*0.5).max(80.)).show(ui,|ui|{ui.add(egui::Label::new(&text).wrap());});
            ui.separator();
            ui.horizontal_wrapped(|ui|{cancel=ui.button("Cancel").clicked();accept=ui.button(if degenerate {"Enable degenerate content"} else {"Enable spicy content"}).clicked();});
        });
        if response.should_close()||cancel {self.pending_spicy_warning=None;}
        else if accept {self.pending_spicy_warning=None;self.apply_content_visibility(level);}
    }
}
