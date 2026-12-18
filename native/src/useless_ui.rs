use super::*;

#[derive(Clone)]
struct Target {
    path: PathBuf,
    page: Option<u32>,
}

impl Target {
    fn subject(&self) -> String {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        match self.page {
            Some(page) => format!("{name} · Page {page}"),
            None => name.into_owned(),
        }
    }

    fn matches(&self, hit: &Hit) -> bool {
        if self.path != hit.path && key(&self.path) != key(&hit.path) {
            return false;
        }
        match self.page {
            Some(page) => hit.pdf.as_ref().is_some_and(|pdf| pdf.page == page),
            None => hit.kind == "image" && hit.pdf.is_none(),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) remote_admin: bool,
    pub(super) discard_search: bool,
    confirm: Option<Target>,
    pending: Option<(Target, mpsc::Receiver<Res<()>>)>,
}

impl State {
    pub(super) fn confirming(&self) -> bool { self.confirm.is_some() }
}

impl App {
    fn may_report_useless(&self) -> bool {
        if self.o.remote.is_some() { self.useless_report.remote_admin } else { self.o.server }
    }

    pub(super) fn invalidate_useless_searches(&mut self) {
        self.pdf_picker.invalidate();
        self.folder_map.report = None;
        if self.folder_map.busy {
            self.folder_map.cancelled = true;
        }
        if self.searching || self.folder_map.busy {
            self.search_cancel.store(true, Ordering::Relaxed);
        }
        if self.searching {
            self.useless_report.discard_search = true;
        }
        self.pending_scope = None;
    }

    pub(super) fn discard_useless_search(&mut self) -> bool {
        if std::mem::take(&mut self.useless_report.discard_search) {
            self.names.pending = false;
            self.searching = false;
            return true;
        }
        false
    }

    pub(super) fn useless_filter_ui(&mut self, ui: &mut egui::Ui) {
        if ui.checkbox(&mut self.gui.ignore_useless_pages, "Ignore useless pages")
            .on_hover_text("Skip marked images and PDF pages in search.").changed()
        {
            self.invalidate_useless_searches();
            self.hits.clear();
            self.page = 0;
            self.gallery_layout = None;
            self.result_scope = None;
            self.preview_position = None;
            self.selected_result = None;
            self.names.hits.clear();
            self.names.page = 0;
            self.names.active = false;
            self.names.layout = None;
            self.status = "Search again to refresh results.".into();
        }
    }

    pub(super) fn useless_report_button(&mut self, ui: &mut egui::Ui, path: &Path, page: Option<u32>) -> bool {
        if !self.may_report_useless() {
            return false;
        }
        let title = if page.is_some() { "Ignore this page" } else { "Ignore this image" };
        let label = egui::RichText::new(title).color(ui.visuals().error_fg_color);
        if ui.add_enabled(self.ready && self.useless_report.pending.is_none(), egui::Button::new(label)).clicked() {
            self.useless_report.confirm = Some(Target { path: path.to_owned(), page });
            return true;
        }
        false
    }

    pub(super) fn useless_report_window(&mut self, ctx: &egui::Context) {
        if !self.may_report_useless() {
            self.useless_report.confirm = None;
            return;
        }
        let Some(target) = self.useless_report.confirm.clone() else { return; };
        let mut cancel = false;
        let mut confirm = false;
        let modal = egui::Modal::new(egui::Id::new("report-useless-item")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(180., 460.));
            ui.heading(if target.page.is_some() { "Report this PDF page?" } else { "Report this image?" });
            ui.add(egui::Label::new(target.subject()).wrap());
            ui.label("This item will be skipped in search when Ignore useless pages is on.");
            ui.horizontal_wrapped(|ui| {
                cancel = ui.button("Cancel").clicked();
                confirm = ui.button("Confirm report").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.useless_report.confirm = None;
        } else if confirm {
            self.useless_report.confirm = None;
            let (reply, result) = mpsc::channel();
            if self.tx.send(Command::ReportUseless {
                path: target.path.clone(), page: target.page, level: self.gui.content_level(), reply,
            }).is_ok() {
                self.useless_report.pending = Some((target, result));
                self.status = "Saving report…".into();
            } else {
                self.error = Some("The library worker is unavailable.".into());
            }
        }
    }

    pub(super) fn poll_useless_report(&mut self) {
        let Some((_, pending)) = &self.useless_report.pending else { return; };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("The library worker could not save the report.".into()),
        };
        let (target, _) = self.useless_report.pending.take().unwrap();
        if let Err(error) = result {
            self.status = "Report failed".into();
            self.error = Some(error);
            return;
        }
        self.status = "Useless item reported.".into();
        if !self.gui.ignore_useless_pages {
            return;
        }
        self.invalidate_useless_searches();
        self.hits.retain(|hit| !target.matches(hit));
        self.names.hits.retain(|hit| !target.matches(hit));
        let last_page = |total: usize| total.saturating_sub(1) / self.gui.results_per_page;
        self.page = self.page.min(last_page(self.hits.len()));
        self.names.page = self.names.page.min(last_page(self.names.hits.len()));
        self.gallery_layout = None;
        self.names.layout = None;
        self.preview_position = None;
        if self.selected_result.as_ref().is_some_and(|hit| target.matches(hit)) {
            self.selected_result = None;
        }
    }
}
