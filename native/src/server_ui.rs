use super::*;
use crate::{
    server_accounts::{Accounts, GrantGroup, InviteLogPage, User},
    server_config::Config,
    server_paths::identity as folder_identity,
};

#[derive(Default)]
struct IgnoreReview {
    open: bool,
    marks: Vec<crate::useless_pages::SavedMark>,
    filter: String,
    page: usize,
    notice: String,
}

impl IgnoreReview {
    fn refresh(&mut self, home: &Path, library: &Path) {
        match crate::useless_pages::list(home, library) {
            Ok(marks) => self.marks = marks,
            Err(error) => { self.marks.clear(); self.notice = error; }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, home: &Path, library: &Path) -> bool {
        const PAGE_SIZE: usize = 100;
        ui.heading("Ignored images and pages");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back to Server settings").clicked() { self.open = false; }
            if ui.button("Refresh list").clicked() {
                self.notice.clear();
                self.refresh(home, library);
            }
        });
        if crate::approved_ui::input(ui, &mut self.filter, "Filter by file or folder", false).changed() {
            self.page = 0;
        }
        let filter = self.filter.trim().to_lowercase();
        let filtered: Vec<_> = self.marks.iter().filter(|mark| {
            mark.path.to_string_lossy().to_lowercase().contains(&filter)
        }).collect();
        self.page = self.page.min(filtered.len().saturating_sub(1) / PAGE_SIZE);
        let mut undo = None;
        let label = if filtered.len() == 1 { "mark" } else { "marks" };
        ui.label(format!("{} {label}", filtered.len()));
        if !self.notice.is_empty() { ui.label(&self.notice); }
        for (index, mark) in filtered.iter().enumerate().skip(self.page * PAGE_SIZE).take(PAGE_SIZE) {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Undo ignore").clicked() { undo = Some((*mark).clone()); }
                    let name = mark.path.file_name().unwrap_or_default().to_string_lossy();
                    let subject = match mark.page {
                        Some(page) => format!("{name} · Page {page}"),
                        None => format!("{name} · Image"),
                    };
                    ui.add(egui::Label::new(subject).wrap()).on_hover_text(format!("{}\nSHA-256 {}", mark.path.display(), mark.sha256));
                });
                if let Some(folder) = mark.path.parent() { ui.small(folder.display().to_string()); }
                ui.separator();
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.page > 0, egui::Button::new("Previous marks")).clicked() { self.page -= 1; }
            if ui.add_enabled((self.page + 1) * PAGE_SIZE < filtered.len(), egui::Button::new("Next marks")).clicked() { self.page += 1; }
        });
        let Some(mark) = undo else { return false; };
        let updated = match crate::useless_pages::undo(home, library, &mark) {
            Ok(removed) => {
                self.notice = if removed { "Ignore mark removed." } else { "This mark was already removed." }.into();
                removed
            }
            Err(error) => { self.notice = error; false }
        };
        self.refresh(home, library);
        updated
    }
}

fn grant_covers(path: &str, root: &str) -> bool {
    path == root || path.strip_prefix(root).is_some_and(|suffix| suffix.starts_with('\\'))
}

fn compact_grants(grants: &[String]) -> Vec<String> {
    let identities: Vec<_> = grants.iter().map(|grant| folder_identity(Path::new(grant))).collect();
    let mut seen = HashSet::new();
    grants.iter().zip(&identities).filter_map(|(grant, path)| {
        let unique = seen.insert(path.as_str());
        let inherited = identities.iter().any(|root| root != path && grant_covers(path, root));
        (unique && !inherited).then(|| grant.clone())
    }).collect()
}

fn published_invite_grants(grants: &[String], published: &[String]) -> Vec<String> {
    let published: Vec<_> = published.iter().map(|path| folder_identity(Path::new(path))).collect();
    compact_grants(grants)
        .into_iter()
        .filter(|grant| {
            let path = folder_identity(Path::new(grant));
            published.iter().any(|root| grant_covers(&path, root))
        })
        .collect()
}

struct GrantUpdate {
    group: GrantGroup,
    users: Vec<String>,
    folders: Vec<String>,
}

#[derive(Default)]
struct BulkGrants {
    group: GrantGroup,
    confirm: Option<GrantUpdate>,
    icon: Option<egui::TextureHandle>,
}

impl BulkGrants {
    fn controls(&mut self, ui: &mut egui::Ui, folders: &[String], users: &[User], enabled: bool) {
        let icon_size = ui.text_style_height(&egui::TextStyle::Button);
        let role_width = (icon_size * 5.).max(88.);
        let button_padding = ui.spacing().button_padding;
        let width = role_width + icon_size + 2. * button_padding.x;
        let height = ui.spacing().interact_size.y.max(icon_size + 2. * button_padding.y);
        ui.allocate_ui_with_layout(egui::vec2(width, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            ui.add_enabled_ui(enabled, |ui| {
                let role = egui::ComboBox::from_id_salt("bulk-grants-role")
                    .selected_text(self.group.label()).width(role_width).truncate().show_ui(ui, |ui| {
                        for group in GrantGroup::ALL {
                            ui.selectable_value(&mut self.group, group, group.label());
                        }
                    }).response.on_hover_text("User type for the folder grant update");
                ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("bulk-grants-role"), role.rect));
            });
            let users: Vec<_> = users.iter().filter(|user| self.group.includes(user))
                .map(|user| user.username.clone()).collect();
            let icon = self.icon.get_or_insert_with(|| {
                let image = image::load_from_memory(include_bytes!("../resources/server/grant-update.png"))
                    .expect("embedded grant update icon").into_rgba8();
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize], image.as_raw(),
                );
                ui.ctx().load_texture("grant-update", color, egui::TextureOptions::NEAREST)
            });
            let size = egui::Vec2::splat(icon_size);
            let image = egui::Image::new((icon.id(), size)).tint(ui.visuals().text_color());
            let enabled = enabled && !users.is_empty() && folders.len() <= 64;
            let update = ui.add_enabled(enabled, egui::Button::image(image))
                .on_hover_text("Update folder grants")
                .on_disabled_hover_text("Choose a user type with accounts and at most 64 folders");
            update.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, "Update folder grants"));
            ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("bulk-grants-update"), update.rect));
            if update.clicked() {
                self.confirm = Some(GrantUpdate { group: self.group, users, folders: compact_grants(folders) });
            }
        });
    }
}

#[derive(Clone)]
pub(super) struct Source {
    pub catalog: Arc<crate::store::SearchSnapshot>,
    pub home: PathBuf,
    pub assets: PathBuf,
    pub api: crate::rpc::Api,
}

struct PendingStart {
    result: mpsc::Receiver<Res<crate::server_web::Host>>,
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
}
impl PendingStart {
    fn poll(&self, now:Instant) -> Option<Res<crate::server_web::Host>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("Browser server startup ended unexpectedly. Press Start to retry.".into())),
            Err(mpsc::TryRecvError::Empty) if now>=self.deadline => Some(Err("Browser server startup timed out. Press Start to retry.".into())),
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}
impl Drop for PendingStart {
    fn drop(&mut self) {
        self.cancelled.store(true,Ordering::Relaxed);
    }
}

pub(super) struct State {
    pub config: Config,
    pub host: Option<crate::server_web::Host>,
    pub status: String,
    accounts: Option<Accounts>,
    users: Vec<User>,
    name: String,
    password: String,
    owner: bool,
    access: crate::server_accounts::Access,
    grants: Vec<String>,
    published_open: HashSet<String>,
    grants_open: HashSet<String>,
    pub source: Option<Source>,
    pending: Option<PendingStart>,
    account_work: Option<mpsc::Receiver<Res<Vec<User>>>>,
    bulk_grants: BulkGrants,
    account_bulk: Option<(GrantGroup, usize)>,
    auth_events: Option<mpsc::Receiver<()>>,
    account_refresh: Option<mpsc::Receiver<Res<Vec<User>>>>,
    account_refresh_needed: bool,
    account_notice: String,
    account_failed: bool,
    account_removing: bool,
    account_deleting: bool,
    delete_confirmation: Option<String>,
    form_open: bool,
    editing: bool,
    pub manager_open:bool,
    account_filter:String,
    show_archived:bool,
    invite_grants:Vec<String>,
    invite_defaults_path: PathBuf,
    invite_open:HashSet<String>,
    fresh_invite:Option<(String,String)>,
    invite_view: bool,
    invite_status: &'static str,
    invite_page: u32,
    invite_log: Option<Res<InviteLogPage>>,
    ai: crate::chat_config::Editor,
    ignore_review: IgnoreReview,
    warning: String,
    warning_notice: String,
}
impl State {
    pub(super) fn new_account_for_check(&mut self) {
        self.new_account();
    }
    pub(super) fn seed_invite_log_for_check(&mut self, home: &std::path::Path) -> Res<()> {
        if !home.components().any(|part| part.as_os_str() == "verification") {
            return Err("Use an isolated verification home for the invite log check.".into());
        }
        let accounts = self.accounts.as_ref().ok_or("Invite log check needs the host account store")?;
        let (_, key) = accounts.generate_invite(&[])?;
        accounts.redeem_invite(&key, "sample-reader", "isolated-invite-log-fixture")?;
        let (id, _) = accounts.generate_invite(&[])?;
        accounts.revoke_invite(&id)?;
        accounts.generate_invite(&[])?;
        self.invite_view = true;
        self.manager_open = true;
        self.invite_log = None;
        Ok(())
    }
    pub fn new(home: &std::path::Path, enabled: bool) -> Self {
        let mut state = Self {
            config: Config::default(),
            host: None,
            status: "Stopped".into(),
            accounts: None,
            users: vec![],
            name: String::new(),
            password: String::new(),
            owner: false,
            access: Default::default(),
            grants: vec![],
            published_open: HashSet::new(),
            grants_open: HashSet::new(),
            pending: None,
            source: None,
            account_work: None,
            bulk_grants: BulkGrants::default(),
            account_bulk: None,
            auth_events: None,
            account_refresh: None,
            account_refresh_needed: false,
            account_notice: String::new(),
            account_failed: false,
            account_removing: false,
            account_deleting: false,
            delete_confirmation: None,
            form_open: false,
            editing: false,manager_open:false,account_filter:String::new(),show_archived:false,invite_grants:vec![],invite_open:HashSet::new(),fresh_invite:None,
            invite_defaults_path: home.join("data/server/invite-folder-defaults.json"),
            invite_view: false, invite_status: "", invite_page: 0, invite_log: None,
            ai: crate::chat_config::Editor::new(home),
            ignore_review: IgnoreReview::default(),
            warning: crate::spicy_warning::load(home).unwrap_or_default(),
            warning_notice: String::new(),
        };
        if enabled {
            state.config = Config::load(home);
            state.config.published = compact_grants(&state.config.published);
            if let Ok(grants) = read_json::<Vec<String>>(&state.invite_defaults_path) {
                state.invite_grants = published_invite_grants(&grants, &state.config.published);
            }
            let base = home.join("browser-debug/data");
            let legacy = if base.join("browser/accounts.sqlite3").is_file() {
                base.join("browser")
            } else {
                base
            };
            let root = if legacy.join("accounts.sqlite3").is_file() {
                legacy
            } else {
                home.join("data/server/private")
            };
            match Accounts::open(&root) {
                Ok(accounts) => {
                    match accounts.list() {
                        Ok(users) => state.users = users,
                        Err(e) => {
                            state.status = e.clone();
                            state.account_notice = format!("Cannot read accounts: {e}");
                            state.account_failed = true;
                        }
                    }
                    state.accounts = Some(accounts);
                }
                Err(e) => {
                    state.status = e.clone();
                    state.account_notice = format!("Accounts unavailable: {e}");
                    state.account_failed = true;
                }
            }
        }
        state
    }
    pub fn stop(&mut self) {
        self.pending = None;
        self.host = None;
        self.status = "Stopped".into();
    }
    fn start(&mut self, indexed: Vec<PathBuf>, private: Vec<PathBuf>) {
        if !self.users.iter().any(|u|u.owner) {
            self.status="Create an owner account first".into();
            return;
        }
        let (Some(source),Some(accounts))=(self.source.clone(),self.accounts.clone()) else {
            self.status="The local library or accounts are unavailable".into();
            return;
        };
        let config=self.config.clone();
        let (tx,result)=mpsc::channel();
        let cancelled=Arc::new(AtomicBool::new(false));
        self.pending=Some(PendingStart{result,deadline:Instant::now()+Duration::from_secs(30),cancelled:cancelled.clone()});
        self.status="Starting Rust server…".into();
        thread::spawn(move||{
            let result=(||{
                let roots=config.validate(&indexed,&private)?;
                let service=crate::library_api::ReadService::new(&source.home,source.catalog.get()?,&source.assets,&source.api)?;
                if cancelled.load(Ordering::Relaxed){return Err("Browser server startup cancelled".into());}
                crate::server_web::start(&config,roots,accounts,Arc::new(service))
            })();
            let _=tx.send(result);
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        if self.auth_events.is_none() {
            if let Some(accounts) = &self.accounts {
                let (tx, rx) = mpsc::sync_channel(1);
                let ctx = ctx.clone();
                accounts.set_auth_notifier(move || {
                    // One pending event covers a burst; a full queue already has a wakeup.
                    if tx.try_send(()).is_ok() {
                        ctx.request_repaint();
                    }
                });
                self.auth_events = Some(rx);
            }
        }
        if self.auth_events.as_ref().is_some_and(|rx| rx.try_recv().is_ok()) {
            self.account_refresh_needed = true;
            self.invite_log = None;
        }
        // A save returns its own list. Discard an older refresh before consuming the save.
        if self.account_work.is_some() && self.account_refresh.is_some() {
            self.account_refresh = None;
            self.account_refresh_needed = true;
        }
        if let Some(result) = self.account_work.as_ref().and_then(|r| match r.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Native server operation ended unexpectedly".into()))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }) {
            self.account_work = None;
            let bulk = self.account_bulk.take();
            match result {
                Ok(users) => {
                    self.users = users;
                    self.invite_log = None;
                    self.password.clear();
                    self.account_failed = false;
                    self.account_notice = if let Some((group, count)) = bulk {
                        format!("Applied folder grants to {count} {} account(s)", group.label())
                    } else if self.account_removing {
                        self.name.clear();
                        self.grants.clear();
                        self.form_open = false;
                        self.delete_confirmation = None;
                        if self.account_deleting {
                            "Account permanently deleted; its sessions were revoked".into()
                        } else {
                            "Account archived; its sessions were revoked".into()
                        }
                    } else {
                        let created = !self.editing;
                        self.editing = true;
                        self.name = self.name.trim().to_ascii_lowercase();
                        if created {
                            "Account created. Ready to sign in.".into()
                        } else {
                            "Changes saved; prior sessions were revoked".into()
                        }
                    };
                }
                Err(e) => {
                    self.account_notice = e;
                    self.account_failed = true;
                }
            }
        }
        self.refresh_accounts_after_auth(ctx);
        if let Some(result) = self.pending.as_ref().and_then(|pending|pending.poll(Instant::now())) {
            self.pending = None;
            match result {
                Ok(host) => {
                    self.status = format!("Running · {}", host.url);
                    self.host = Some(host)
                }
                Err(e) => self.status = e,
            }
        }
        if self.pending.is_some() || self.account_work.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
    fn refresh_accounts_after_auth(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.account_refresh.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("Account refresh ended unexpectedly".into())),
            Err(mpsc::TryRecvError::Empty) => None,
        }) {
            self.account_refresh = None;
            match result {
                Ok(users) => self.users = users,
                Err(error) => {
                    self.account_notice = format!("Cannot refresh accounts: {error}");
                    self.account_failed = true;
                }
            }
        }
        if self.account_refresh_needed && self.account_work.is_none() && self.account_refresh.is_none() {
            if let Some(accounts) = self.accounts.clone() {
                self.account_refresh_needed = false;
                let (tx, rx) = mpsc::channel();
                self.account_refresh = Some(rx);
                let ctx = ctx.clone();
                thread::spawn(move || {
                    let _ = tx.send(accounts.list());
                    ctx.request_repaint();
                });
            }
        }
    }
}
// Scoped to Server and its account editor; saved appearance and other tabs are untouched.
fn server_style(ui: &mut egui::Ui) {
    for (kind, font) in &mut ui.style_mut().text_styles {
        let minimum = if *kind == egui::TextStyle::Small {
            16.
        } else {
            18.
        };
        font.size = font.size.max(minimum);
    }
    ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(38.);
    ui.spacing_mut().icon_width = ui.spacing().icon_width.max(22.);
    ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.y.max(10.);
    ui.spacing_mut().button_padding = egui::vec2(12., 8.);
}
fn account_control(ui: &egui::Ui, key: &str, response: &egui::Response) {
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("server-account-control", key)),
            response.rect,
        )
    });
}
impl State {
    fn new_account(&mut self) {
        self.delete_confirmation = None;
        self.name.clear();
        self.password.clear();
        self.access=Default::default();
        self.grants.clear();
        self.grants_open.clear();
        self.owner = !self.users.iter().any(|u| u.owner);
        self.editing = false;
        self.form_open = true;
        self.account_notice.clear();
        self.account_failed = false;
    }
    fn save_account(&mut self, tree: &FolderTree) {
        if self.account_work.is_some() {
            return;
        }
        self.account_removing = false;
        self.account_deleting = false;
        self.delete_confirmation = None;
        self.name = self.name.trim().to_ascii_lowercase();
        let error = if self.accounts.is_none() {
            Some("Accounts unavailable. Check the account storage error before saving.")
        } else if self.name.is_empty()
            || self.name.len() > 64
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || !self.name.as_bytes()[0].is_ascii_alphanumeric()
        {
            Some(
                "Use 1–64 letters, numbers, underscores, dots or hyphens; start with a letter or number.",
            )
        } else if !self.editing
            && self
                .users
                .iter()
                .any(|u| u.username.eq_ignore_ascii_case(&self.name))
        {
            Some("That username already exists. Choose another name or edit the existing account.")
        } else if (!self.editing || !self.password.is_empty())
            && !(15..=128).contains(&self.password.chars().count())
        {
            Some("Use a password between 15 and 128 characters. Your entries have been kept.")
        } else {
            None
        };
        if let Some(error) = error {
            self.account_notice = error.into();
            self.account_failed = true;
            return;
        }
        let accounts = self.accounts.clone().unwrap();
        let (name, password, owner, grants, editing) = (
            self.name.clone(),
            self.password.clone(),
            self.owner,
            self.grants.clone(),
            self.editing,
        );
        let access=self.access.clone();
        let indexed = tree
            .folders
            .iter()
            .map(|f| crate::server_paths::identity(&f.path))
            .collect::<HashSet<_>>();
        let (tx, rx) = mpsc::channel();
        self.account_work = Some(rx);
        self.account_notice = "Saving account securely…".into();
        self.account_failed = false;
        thread::spawn(move || {
            let result = (|| {
                if grants.len() > 64
                    || grants.iter().any(|p| {
                        !indexed.contains(&crate::server_paths::identity(&PathBuf::from(p)))
                    })
                {
                    return Err("Select account folders from the indexed tree".into());
                }
                accounts.save_managed(&name,&password,owner,&grants,Some(access),!editing)?;
                accounts.list()
            })();
            let _ = tx.send(result);
        });
    }
    fn delete_account(&mut self) {
        if self.account_work.is_some() || !self.editing || !self.form_open {
            return;
        }
        let Some(name) = self.delete_confirmation.take().filter(|name| name == &self.name) else { return; };
        if let Some(accounts) = self.accounts.clone() {
            let (tx, rx) = mpsc::channel();
            self.account_work = Some(rx);
            self.account_removing = true;
            self.account_deleting = true;
            self.account_failed = false;
            self.account_notice = format!("Permanently deleting {name}…");
            thread::spawn(move || {
                let _ = tx.send(accounts.delete_user(&name).and_then(|_| accounts.list()));
            });
        }
    }
    fn confirm_bulk_grants(&mut self, ui: &mut egui::Ui, tree: &FolderTree) {
        let Some(update) = self.bulk_grants.confirm.as_ref() else { return };
        let mut apply = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("confirm-bulk-folder-grants")).show(ui.ctx(), |ui| {
            ui.heading("Update folder grants?");
            ui.label(format!("Replace folder grants for {} {} account(s) with {} checked folder(s).",
                update.users.len(), update.group.label(), update.folders.len()));
            if update.folders.is_empty() {
                ui.label("These accounts will have no folder access.");
            }
            ui.small("Accounts whose grants change will need to sign in again.");
            ui.horizontal_wrapped(|ui| {
                cancel = ui.button("Cancel").clicked();
                apply = ui.button("Update folder grants").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.bulk_grants.confirm = None;
        } else if apply && self.account_work.is_none() {
            let update = self.bulk_grants.confirm.take().unwrap();
            let Some(accounts) = self.accounts.clone() else { return };
            let indexed: HashSet<_> = tree.folders.iter().map(|folder| folder_identity(&folder.path)).collect();
            let (tx, rx) = mpsc::channel();
            self.account_work = Some(rx);
            self.account_bulk = Some((update.group, update.users.len()));
            self.account_notice = "Updating folder grants…".into();
            self.account_failed = false;
            thread::spawn(move || {
                let result = (|| {
                    let mut folders = Vec::new();
                    for path in &update.folders {
                        let path = Path::new(path);
                        crate::server_paths::no_links(path)?;
                        let resolved = canonical(path)?;
                        let identity = folder_identity(&resolved);
                        if identity != folder_identity(path) || !indexed.contains(&identity) || !resolved.is_dir() {
                            return Err("Select folders from the current indexed tree".into());
                        }
                        folders.push(resolved.to_string_lossy().into_owned());
                    }
                    accounts.replace_group_grants(update.group, &update.users, &folders)?;
                    accounts.list()
                })();
                let _ = tx.send(result);
            });
        }
    }

    fn notice(&self, ui: &mut egui::Ui) {
        if !self.account_notice.is_empty() {
            let color = if self.account_failed {
                crate::approved_ui::remove(ui)
            } else {
                crate::approved_ui::ink(ui)
            };
            ui.add(egui::Label::new(egui::RichText::new(&self.account_notice).color(color)).wrap());
        }
    }
    fn accounts_ui(&mut self, ui: &mut egui::Ui, tree: &FolderTree) {
        ui.heading(format!("Accounts ({})", self.users.iter().filter(|u|u.access.kind!="archived").count()));
        crate::approved_ui::input(ui,&mut self.account_filter,"Find an account",false);
        ui.checkbox(&mut self.show_archived,"Show archived accounts");
        ui.label("Create accounts here, then choose their folder access. Passwords need 15–128 characters.");
        let create = ui.add_enabled(
            self.accounts.is_some() && self.account_work.is_none(),
            egui::Button::new("Create account"),
        );
        account_control(ui, "new", &create);
        if create.clicked() {
            self.new_account();
        }
        egui::CollapsingHeader::new("Existing accounts").default_open(true)
            .id_salt("server-existing-accounts")
            .show(ui, |ui| {
                let users = self.users.clone();
                ui.add_enabled_ui(self.account_work.is_none(), |ui| {
                    for user in users {
                        if !self.show_archived&&user.access.kind=="archived"||!user.username.contains(&self.account_filter.trim().to_ascii_lowercase()){continue;}
                        let grants = compact_grants(&user.folders);
                        if ui
                            .add(
                                egui::Button::new(format!(
                                    "Edit {}{} · {} folder grants{}",
                                    format!("{} [{}{}]",user.username,user.access.kind,user.access.parent.as_ref().map(|p|format!(" via {p}")).unwrap_or_default()),
                                    if user.owner { " (owner)" } else { "" },
                                    grants.len(),
                                    if grants.is_empty() {
                                        " · no web access"
                                    } else {
                                        ""
                                    }
                                ))
                                .wrap(),
                            )
                            .clicked()
                        {
                            self.access=user.access;
                            self.name = user.username;
                            self.owner = user.owner;
                            self.grants = grants;
                            self.password.clear();
                            self.editing = true;
                            self.form_open = true;
                            self.delete_confirmation = None;
                            self.account_notice.clear();
                            self.account_failed = false;
                        }
                    }
                    if ui.button("Refresh accounts").clicked() {
                        // Do not let an earlier background read replace this manual result.
                        self.account_refresh = None;
                        if let Some(accounts) = &self.accounts {
                            match accounts.list() {
                                Ok(users) => self.users = users,
                                Err(e) => {
                                    self.account_notice = e;
                                    self.account_failed = true;
                                }
                            }
                        }
                    }
                });
            });
        if !self.form_open {
            self.notice(ui);
        }
        self.account_editor(ui.ctx(), tree);
    }
    fn account_editor(&mut self, ctx: &egui::Context, tree: &FolderTree) {
        if !self.form_open {
            return;
        }
        let mut open = true;
        // Window sizes describe content; reserve its actual font-dependent title and frame.
        let style = ctx.style();
        let frame = egui::Frame::window(&style);
        let title_font = egui::TextStyle::Heading.resolve(&style);
        let title_height = ctx
            .fonts_mut(|fonts| fonts.row_height(&title_font))
            .max(style.spacing.interact_size.y);
        let chrome = frame.total_margin().sum()
            + egui::vec2(
                0.,
                title_height + frame.inner_margin.sum().y + frame.stroke.width,
            );
        let available =
            (ctx.content_rect().size() - chrome - egui::vec2(20., 20.)).max(egui::vec2(120., 120.));
        let response = egui::Window::new(if self.editing { "Edit account" } else { "Create account" })
            .id(egui::Id::new("server-account-editor"))
            .open(&mut open).resizable(true).collapsible(false)
            .default_size(egui::vec2(840., 700.).min(available))
            .min_size(egui::vec2(280., 280.).min(available))
            .max_size(available).vscroll(true)
            .show(ctx, |ui| {
                server_style(ui);
                ui.add_enabled_ui(self.account_work.is_none(), |ui| {
                    ui.label("Username");
                    let name = ui.add_enabled_ui(!self.editing, |ui| crate::approved_ui::input(ui, &mut self.name, "Username", false)).inner;
                    account_control(ui, "username", &name);
                    ui.small("Letters, numbers, underscores, dots and hyphens. Names are case-insensitive.");
                    ui.label(if self.editing { "Password — leave blank to keep it" } else { "Password — 15–128 characters" });
                    let password = crate::approved_ui::input(ui, &mut self.password, "Password", true);
                    account_control(ui, "password", &password);
                    let first_owner = !self.users.iter().any(|u| u.owner);
                    ui.add_enabled(!first_owner && self.access.kind=="regular" && self.access.enabled, egui::Checkbox::new(&mut self.owner, "Owner account"));
                    if false && ["regular","entry"].contains(&self.access.kind.as_str()) {
                        let mut multi=self.access.kind=="entry";
                        if ui.add_enabled(!self.owner,egui::Checkbox::new(&mut multi,"Multi user — shared entry for personal accounts")).changed(){self.access.kind=if multi{"entry"}else{"regular"}.into();}
                    }
                    if self.access.kind!="archived" {ui.add_enabled(!self.owner,egui::Checkbox::new(&mut self.access.enabled,"Account enabled"));}
                    if self.access.kind=="entry" {ui.checkbox(&mut self.access.registration_open,"Registration open");ui.horizontal(|ui|{ui.label("Personal account limit");ui.add(egui::DragValue::new(&mut self.access.member_limit).range(1..=100000));});ui.small("Personal accounts inherit these folder permissions. Each has its own request limit.");}
                    if let Some(parent)=&self.access.parent{ui.label(format!("Inherits current permissions from {parent}. Convert to manage permissions independently."));}
                    if self.editing && ["entry","member"].contains(&self.access.kind.as_str()) {
                        let all=self.access.kind=="entry";let label=if all{"Convert all to regular accounts and archive entry"}else{"Convert to regular account"};
                        if ui.button(label).clicked(){if let Some(accounts)=self.accounts.clone(){self.account_removing=false;self.account_deleting=false;self.delete_confirmation=None;let name=self.name.clone();let(tx,rx)=mpsc::channel();self.account_work=Some(rx);self.form_open=false;thread::spawn(move||{let _=tx.send(accounts.convert(&name,all).and_then(|_|accounts.list()));});}}
                    }
                    if first_owner { ui.label("The first account is an owner account."); }
                    ui.label("Web access requires both a shared folder and an account grant. Owners follow the same folder limits.");
                    ui.horizontal_wrapped(|ui| {
                        let save = ui.add_enabled(self.accounts.is_some(), egui::Button::new(if self.editing { "Save changes" } else { "Create account" }));
                        account_control(ui, "submit", &save);
                        if save.clicked() { self.save_account(tree); }
                        let close = ui.button("Close");
                        account_control(ui, "close", &close);
                        if close.clicked() { self.password.clear(); self.form_open = false; self.delete_confirmation = None; }
                        if self.editing && ui.button("Archive account").clicked() {
                            if let Some(accounts) = self.accounts.clone() {
                                let name = self.name.clone();
                                let (tx, rx) = mpsc::channel();
                                self.account_work = Some(rx);
                                self.account_removing = true;
                                self.account_deleting = false;
                                self.delete_confirmation = None;
                                self.account_notice = "Removing account…".into();
                                self.account_failed = false;
                                thread::spawn(move || { let _ = tx.send(accounts.remove(&name).and_then(|_| accounts.list())); });
                            }
                        }
                        if self.editing {
                            let blocked = if self.users.iter().any(|u| u.username == self.name && u.owner) {
                                Some("Remove owner status and save changes before deleting this account.")
                            } else if self.users.iter().any(|u| u.access.parent.as_deref() == Some(self.name.as_str())) {
                                Some("Delete or convert the linked personal accounts before deleting their shared entry.")
                            } else { None };
                            let delete = ui.add_enabled(blocked.is_none(), egui::Button::new("Delete account…"))
                                .on_disabled_hover_text(blocked.unwrap_or_default());
                            account_control(ui, "delete", &delete);
                            if delete.clicked() { self.delete_confirmation = Some(self.name.clone()); }
                        }
                    });
                    if self.delete_confirmation.as_deref() == Some(self.name.as_str()) {
                        ui.separator();
                        ui.label(format!("Permanently delete ‘{}’? This removes the account and signs out its sessions. This cannot be undone.", self.name));
                        ui.horizontal_wrapped(|ui| {
                            let confirm = ui.button("Delete permanently");
                            account_control(ui, "delete-confirm", &confirm);
                            if confirm.clicked() { self.delete_account(); }
                            let cancel = ui.button("Cancel deletion");
                            account_control(ui, "delete-cancel", &cancel);
                            if cancel.clicked() { self.delete_confirmation = None; }
                        });
                    }
                });
                self.notice(ui);
                if self.account_work.is_some() { ui.spinner(); }
                ui.separator();
                ui.label(format!("Folder grants ({}) — empty gives no content access", self.grants.len()));
                ui.add_enabled_ui(self.account_work.is_none() && self.access.kind!="member", |ui| {
                    App::server_folders(ui, "server-account-grants", tree, &mut self.grants, &mut self.grants_open);
                });
            });
        if let Some(response) = response {
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("server-account-window"),
                    response.response.rect,
                )
            });
        }
        if !open && self.account_work.is_none() {
            self.delete_confirmation = None;
            self.password.clear();
            self.form_open = false;
        }
    }
}
impl App {
    pub(super) fn server_account_check(&self) -> Res<serde_json::Value> {
        checks::run(&self.o.home)
    }
    fn server_folders(
        ui: &mut egui::Ui,
        id: &str,
        tree: &FolderTree,
        selected: &mut Vec<String>,
        expanded: &mut HashSet<String>,
    ) -> Vec<(usize, usize, Option<egui::Rect>, egui::Rect)> {
        Self::server_folders_with(ui, id, tree, selected, expanded, |_, _| {})
    }

    fn server_folders_with(
        ui: &mut egui::Ui,
        id: &str,
        tree: &FolderTree,
        selected: &mut Vec<String>,
        expanded: &mut HashSet<String>,
        controls: impl FnOnce(&mut egui::Ui, &[String]),
    ) -> Vec<(usize, usize, Option<egui::Rect>, egui::Rect)> {
        let mut geometry = Vec::new();
        ui.horizontal_wrapped(|ui| {
            let all = ui.add_enabled(tree.roots.len() <= 64 && !tree.roots.is_empty(), egui::Button::new("Allow all folders"))
                .on_hover_text("Select the current indexed root folders and their indexed descendants. Publication and account grants both still apply.");
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new((id, "allow-all")), all.rect));
            if all.clicked() {
                *selected = tree.roots.iter().map(|&i| tree.folders[i].path.to_string_lossy().into_owned()).collect();
            }
            let clear = ui.button("Clear choices");
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new((id, "clear")), clear.rect));
            if clear.clicked() { selected.clear(); }
            controls(ui, selected);
        });
        ui.small("Selecting a folder includes its indexed descendants.");
        let rows = tree.visible_rows(expanded);
        let row_height =
            (crate::approved_ui::size(ui) * 1.55 + 6.).max(ui.spacing().interact_size.y + 6.);
        let height = (ui.ctx().content_rect().height() * 0.55).clamp(280., 560.);
        let width = ui.available_width();
        egui::Resize::default()
            .id_salt((id, "resize"))
            .default_size(egui::vec2(width, height))
            .min_size(egui::vec2(width, 160.))
            .max_size(egui::vec2(
                width,
                ui.ctx().content_rect().height().max(320.),
            ))
            .resizable([false, true])
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(id)
                    .max_height(ui.available_height())
                    .auto_shrink([false, false])
                    .show_rows(ui, row_height, rows.len(), |ui, range| {
                        for row in range {
                            let (i, depth) = rows[row];
                            let folder = &tree.folders[i];
                            let path = folder.path.to_string_lossy().to_string();
                            let identity = folder_identity(&folder.path);
                            let covering = selected
                                .iter()
                                .map(|p| folder_identity(Path::new(p)))
                                .find(|grant| grant_covers(&identity, grant));
                            let mut on = covering.is_some();
                            let inherited = covering.is_some_and(|grant| grant != identity);
                            ui.horizontal(|ui| {
                                ui.add_space((depth.min(8) as f32) * 14.);
                                let has_children = !tree.children[i].is_empty();
                                let open = expanded.contains(&tree.keys[i]);
                                let (slot, toggle) = ui.allocate_exact_size(
                                    egui::vec2(24., row_height - 4.),
                                    if has_children {
                                        egui::Sense::click()
                                    } else {
                                        egui::Sense::hover()
                                    },
                                );
                                if has_children {
                                    let center = slot.center();
                                    let stroke =
                                        egui::Stroke::new(1.5, crate::approved_ui::ink(ui));
                                    ui.painter().line_segment(
                                        [center - egui::vec2(5., 0.), center + egui::vec2(5., 0.)],
                                        stroke,
                                    );
                                    if !open {
                                        ui.painter().line_segment(
                                            [
                                                center - egui::vec2(0., 5.),
                                                center + egui::vec2(0., 5.),
                                            ],
                                            stroke,
                                        );
                                    }
                                    if toggle
                                        .on_hover_text(if open {
                                            "Collapse folder"
                                        } else {
                                            "Expand folder"
                                        })
                                        .clicked()
                                    {
                                        if open {
                                            expanded.remove(&tree.keys[i]);
                                        } else {
                                            expanded.insert(tree.keys[i].clone());
                                        }
                                    }
                                }
                                let checkbox = ui.add_enabled(!inherited, egui::Checkbox::new(&mut on, ""));
                                let checkbox = if inherited {
                                    checkbox.on_disabled_hover_text("Included through a selected parent folder")
                                } else {
                                    checkbox
                                };
                                geometry.push((
                                    i,
                                    depth,
                                    has_children.then_some(slot),
                                    checkbox.rect,
                                ));
                                if checkbox.changed() {
                                    if on {
                                        selected.retain(|grant| {
                                            !grant_covers(&folder_identity(Path::new(grant)), &identity)
                                        });
                                        if selected.len() < 64 {
                                            selected.push(path);
                                        }
                                    } else {
                                        selected.retain(|s| {
                                            crate::server_paths::identity(&PathBuf::from(s))
                                                != identity
                                        });
                                    }
                                }
                                let label = if tree.parents[i].is_none() {
                                    display_path(&folder.path)
                                } else {
                                    folder
                                        .path
                                        .file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .to_string()
                                };
                                ui.add(egui::Label::new(label).truncate())
                                    .on_hover_text(display_path(&folder.path));
                            });
                        }
                    });
            });
        geometry
    }
    pub(super) fn server_tree_check(&self) -> Res<serde_json::Value> {
        let root = self.o.home.join("nested-folder-fixture");
        let tree = FolderTree::new(vec![
            SearchFolder {
                path: root.clone(),
                files: 4,
                depth: 0,
            },
            SearchFolder {
                path: root.join("Child"),
                files: 2,
                depth: 1,
            },
            SearchFolder {
                path: root.join("Child/Leaf"),
                files: 1,
                depth: 2,
            },
            SearchFolder {
                path: root.join("EmptyLeaf"),
                files: 1,
                depth: 1,
            },
        ]);
        let mut selected = vec![display_path(&root.join("Child"))];
        let mut expanded = HashSet::new();
        let ctx = egui::Context::default();
        let draw = |selected: &mut Vec<String>,
                    expanded: &mut HashSet<String>,
                    events: Vec<egui::Event>| {
            let mut rows = vec![];
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        rows = Self::server_folders(ui, "nested-check", &tree, selected, expanded);
                    });
                },
            );
            rows
        };
        let click = |point: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let first = draw(&mut selected, &mut expanded, vec![]);
        if first.len() != 1 {
            return Err("Folder tree did not start collapsed".into());
        }
        draw(
            &mut selected,
            &mut expanded,
            click(first[0].2.unwrap().center()),
        );
        let rows = draw(&mut selected, &mut expanded, vec![]);
        if rows.len() != 3 || selected.len() != 1 {
            return Err("Expanding a folder changed grants or hierarchy".into());
        }
        let child = rows.iter().find(|r| r.0 == 1).unwrap();
        draw(
            &mut selected,
            &mut expanded,
            click(child.2.unwrap().center()),
        );
        let rows = draw(&mut selected, &mut expanded, vec![]);
        if rows.len() != 4 {
            return Err("Nested child did not expand".into());
        }
        let baseline = rows[0].3.left();
        for row in &rows {
            if (row.3.left() - 14. * row.1 as f32 - baseline).abs() > 1.
                || row.2.is_some_and(|r| r.right() > row.3.left())
            {
                return Err("Folder expander and checkbox columns overlap or shift".into());
            }
        }
        let leaf = rows.iter().find(|r| r.0 == 3).unwrap();
        if leaf.2.is_some() {
            return Err("Leaf folder incorrectly has an expander".into());
        }
        draw(&mut selected, &mut expanded, click(leaf.3.center()));
        if selected.len() != 2 {
            return Err("Nested leaf checkbox did not select its folder".into());
        }
        draw(
            &mut selected,
            &mut expanded,
            click(rows[0].2.unwrap().center()),
        );
        if draw(&mut selected, &mut expanded, vec![]).len() != 1 || selected.len() != 2 {
            return Err("Collapsing folders lost saved choices".into());
        }
        let rows = draw(&mut selected, &mut expanded, vec![]);
        draw(&mut selected, &mut expanded, click(rows[0].3.center()));
        if selected.len() != 1 || folder_identity(Path::new(&selected[0])) != folder_identity(&root) {
            return Err("Selecting a parent counted its previously selected descendants".into());
        }
        draw(&mut selected, &mut expanded, click(rows[0].2.unwrap().center()));
        let rows = draw(&mut selected, &mut expanded, vec![]);
        let child = rows.iter().find(|r| r.0 == 1).ok_or("Missing inherited folder")?;
        draw(&mut selected, &mut expanded, click(child.3.center()));
        if selected.len() != 1 {
            return Err("An inherited checkbox added a separate grant".into());
        }
        let parent = display_path(&root);
        let sibling = format!("{parent}-sibling");
        if compact_grants(&[display_path(&root.join("Child")), parent.clone(), sibling.clone(), parent.clone()])
            != [parent, sibling]
        {
            return Err("Saved grant normalization did not preserve independent paths".into());
        }
        for control in ["allow-all", "clear"] {
            let rect = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("nested-check", control))))
                .ok_or("Missing folder bulk control")?;
            draw(&mut selected, &mut expanded, click(rect.center()));
            if (control == "allow-all"
                && (selected.len() != 1
                    || crate::server_paths::identity(&PathBuf::from(&selected[0]))
                        != crate::server_paths::identity(&root)))
                || (control == "clear" && !selected.is_empty())
            {
                return Err("Folder bulk selection did not select roots or clear choices".into());
            }
        }
        for (width, text_size) in [(700., 16.), (380., 22.), (300., 22.)] {
            let context = egui::Context::default();
            let mut bulk = BulkGrants::default();
            let users = [
                User { username: "reader".into(), owner: false, folders: vec![], access: Default::default() },
                User { username: "admin".into(), owner: true, folders: vec![], access: Default::default() },
            ];
            selected = vec![display_path(&root.join("Child"))];
            let mut draw = |bulk: &mut BulkGrants, events| {
                let _ = context.run_ui(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.))),
                    events, ..Default::default()
                }, |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        ui.style_mut().text_styles.get_mut(&egui::TextStyle::Button).unwrap().size = text_size;
                        Self::server_folders_with(ui, "bulk-grants-check", &tree, &mut selected, &mut expanded,
                            |ui, folders| bulk.controls(ui, folders, &users, true));
                    });
                });
            };
            draw(&mut bulk, vec![]);
            let control = |id| context.data(|data| data.get_temp::<egui::Rect>(egui::Id::new(id)))
                .ok_or("Missing bulk grant segment");
            let (role, update) = (control("bulk-grants-role")?, control("bulk-grants-update")?);
            if (role.right() - update.left()).abs() > 1. || !role.y_range().intersects(update.y_range()) || update.right() > width {
                return Err("The role and update controls did not fit together".into());
            }
            draw(&mut bulk, click(update.center()));
            let pending = bulk.confirm.take().ok_or("Bulk update button did not open confirmation")?;
            if pending.group != GrantGroup::Normal || pending.users != ["reader"] || pending.folders != [display_path(&root.join("Child"))] {
                return Err("Bulk update confirmation did not match the selected role and folders".into());
            }
        }
        Ok(
            serde_json::json!({"bulk_grants_split_control":true,"passed":true,"starts_collapsed":true,"nested_expansion":true,"leaf_alignment":true,"real_pointer_selection":true,"collapse_preserves_grants":true,"allow_all_selects_indexed_roots":true,"clear_choices":true,"parent_grants_replace_descendants":true,"inherited_checkbox_does_not_add_grant":true,"saved_grants_normalized":true}),
        )
    }
    pub(super) fn server_ui(&mut self, ui: &mut egui::Ui) {
        if !self.o.server || self.o.remote.is_some() {
            return;
        }
        server_style(ui);
        let library = self.o.readonly_source.as_deref().unwrap_or(&self.o.data);
        if self.server.ignore_review.open {
            if self.server.ignore_review.ui(ui, &self.o.home, library) { self.invalidate_useless_searches(); }
            return;
        }
        ui.heading("Server");
        ui.label("Rust server · accounts required · folder permissions apply in both modes");
        ui.label(
            "Choose how people connect. Start opens the listener; administration stays in Desktop.",
        );
        if ui.button("Manage accounts…").clicked(){self.server.manager_open=true;}
        ui.small("Host only: users, folder permissions and one-time invite keys.");
        ui.collapsing("Spicy content warning", |ui| {
            ui.label("Shown before a viewer enables Spicy in Settings. Plain text, up to 2,000 characters. Leave blank to use the default warning.");
            ui.add(egui::TextEdit::multiline(&mut self.server.warning).desired_rows(4).desired_width(f32::INFINITY));
            ui.label(format!("{} / 2,000 characters", self.server.warning.chars().count()));
            if ui.button("Save warning").clicked() {
                match crate::spicy_warning::save(&self.o.home, &self.server.warning) {
                    Ok(text) => { self.server.warning = text; self.server.warning_notice = "Warning saved. Viewers see it the next time they enable Spicy.".into(); }
                    Err(error) => self.server.warning_notice = error,
                }
            }
            if !self.server.warning_notice.is_empty() { ui.label(&self.server.warning_notice); }
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.server.config.lan, false, "Cloudflare / public");
            ui.selectable_value(&mut self.server.config.lan, true, "Local network (HTTPS)");
        });
        ui.separator();
        if self.server.config.lan {
            let addresses = crate::server_tls::addresses();
            if self.server.config.lan_address.is_empty() {
                if let Some(ip) = addresses.first() {
                    self.server.config.lan_address = ip.to_string();
                }
            }
            ui.label("This PC's LAN IPv4 address");
            egui::ComboBox::from_id_salt("server-lan-ip")
                .truncate()
                .width(ui.available_width().min(560.))
                .selected_text(if self.server.config.lan_address.is_empty() {
                    "No active LAN address"
                } else {
                    &self.server.config.lan_address
                })
                .show_ui(ui, |ui| {
                    for ip in addresses {
                        let value = ip.to_string();
                        ui.selectable_value(
                            &mut self.server.config.lan_address,
                            value.clone(),
                            value,
                        );
                    }
                });
            ui.small("Direct HTTPS on this address. A local certificate is created on first Start. Accounts and published-folder grants are still required.");
        } else {
            ui.label("Public HTTPS address");
            crate::approved_ui::input(
                ui,
                &mut self.server.config.public_url,
                "https://your-existing-hostname",
                false,
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(if self.server.config.lan {
                "HTTPS port"
            } else {
                "Loopback origin port"
            });
            ui.add(egui::DragValue::new(&mut self.server.config.port).range(1024..=65535));
        });
        egui::CollapsingHeader::new(format!(
            "Shared folders ({})",
            self.server.config.published.len()
        ))
        .id_salt("server-published-section")
        .default_open(true)
        .show(ui, |ui| {
            let enabled = self.server.accounts.is_some() && self.server.account_work.is_none() && !self.server.form_open;
            let bulk = &mut self.server.bulk_grants;
            let users = &self.server.users;
            Self::server_folders_with(
                ui,
                "server-published",
                &self.folder_tree,
                &mut self.server.config.published,
                &mut self.server.published_open,
                |ui, selected| bulk.controls(ui, selected, users, enabled),
            );
            if self.server.account_bulk.is_some() || !self.server.account_notice.is_empty() {
                self.server.notice(ui);
            }
        });
        self.server.confirm_bulk_grants(ui, &self.folder_tree);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Save settings").clicked() {
                self.server.stop();
                self.server.status = match self.server.config.save(&self.o.home) {
                    Ok(()) => "Settings saved. Start to apply.".into(),
                    Err(e) => e,
                };
            }
            if ui
                .add_enabled(
                    self.ready
                        && self.o.remote.is_none()
                        && self.server.host.is_none()
                        && self.server.pending.is_none(),
                    egui::Button::new("Start"),
                )
                .clicked()
            {
                let indexed = self
                    .folder_tree
                    .folders
                    .iter()
                    .map(|f| f.path.clone())
                    .collect::<Vec<_>>();
                let mut private = vec![
                    self.o.home.clone(),
                    self.o.data.clone(),
                    self.o.private_data.clone(),
                ];
                if let Some(assets) = &self.assets {
                    private.push(assets.clone());
                }
                if let Some(accounts) = &self.server.accounts {
                    private.push(accounts.root.clone());
                }
                self.server.start(indexed,private);
            }
            if ui
                .add_enabled(
                    self.server.host.is_some() || self.server.pending.is_some(),
                    egui::Button::new("Stop"),
                )
                .clicked()
            {
                self.server.stop();
            }
            if ui
                .add_enabled(self.server.host.is_some(), egui::Button::new("Open web UI"))
                .clicked()
            {
                if let Some(host) = &self.server.host {
                    platform::reveal(&PathBuf::from(&host.url), false);
                }
            }
            if ui
                .add_enabled(
                    self.server.host.is_some(),
                    egui::Button::new("Copy address"),
                )
                .clicked()
            {
                if let Some(host) = &self.server.host {
                    ui.ctx().copy_text(host.url.clone());
                }
            }
        });
        ui.label(&self.server.status);
        if self.o.remote.is_some() {
            ui.label("Choose this PC's library in Settings to host it.");
        }
        if let Some(host) = &self.server.host {
            if let Some(fingerprint) = &host.fingerprint {
                egui::CollapsingHeader::new("LAN certificate").id_salt("server-tls-details").show(ui,|ui|{
                ui.label("Verify this SHA-256 fingerprint before trusting the local certificate on another device.");let readable=fingerprint.split(':').collect::<Vec<_>>().chunks(4).map(|v|v.join(":" )).collect::<Vec<_>>().join(" ");
                        ui.add(egui::Label::new(readable).wrap());
                ui.horizontal_wrapped(|ui|{if ui.button("Copy fingerprint").clicked(){ui.ctx().copy_text(fingerprint.clone());}if ui.button("Show certificate").clicked(){if let Some(path)=&host.certificate{platform::reveal(path,true);}}});
            });
            }
        }
        ui.separator();
        self.server.ai.ui(ui, &self.o.home);
        if ui.button("Ignored images and pages…").clicked() {
            self.server.ignore_review.open = true;
            self.server.ignore_review.refresh(&self.o.home, library);
        }

        if self.server.form_open {
            if let Some(rect) = ui
                .ctx()
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("server-account-window")))
            {
                let screen = ui.ctx().content_rect();
                self.layout_checks.insert(
                    "server-account-editor".into(),
                    serde_json::json!({
                        "width":rect.width(), "height":rect.height(),
                        "horizontal_overflow":rect.width() > screen.width()+1.,
                        "vertical_overflow":rect.height() > screen.height()+1.
                    }),
                );
            }
        }
        ui.separator();
        ui.label("Pictures: still JPEG, PNG or WebP only · 25 MiB · 50 megapixels. Files are fully decoded in a bounded Rust process, then regenerated without metadata. Raw uploads are not published or indexed.");
        ui.label(if self.server.config.lan{"Open the shown HTTPS LAN address on another device. Verify and trust the certificate first; no firewall or router rules are changed automatically."}else{"Keep the existing tunnel pointed at the selected loopback origin. A running listener does not prove the public HTTPS route is reachable."});
    }
}

#[path = "server_ui_checks.rs"]
mod checks;

impl State {
    fn account_manager_ui(&mut self, ui: &mut egui::Ui, tree: &FolderTree, home: &Path) {
        let previous = self.invite_view;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.invite_view, false, "Accounts");
            ui.selectable_value(&mut self.invite_view, true, "Invite keys");
        });
        if self.invite_view != previous {
            self.fresh_invite = None;
            self.password.clear();
            self.form_open = false;
            self.account_notice.clear();
            self.invite_log = None;
        }
        ui.separator();
        if self.invite_view {
            self.invites_ui(ui, tree, home);
            self.notice(ui);
        } else {
            self.accounts_ui(ui, tree);
        }
    }

    fn invites_ui(&mut self, ui: &mut egui::Ui, tree: &FolderTree, home: &Path) {
        use crate::approved_ui as skin;
        let Some(accounts) = self.accounts.clone() else { return };
        ui.label("Choose folder access, then generate a key for one personal account.");
        egui::CollapsingHeader::new(format!("Folder access ({} grants)", self.invite_grants.len()))
            .id_salt("invite-folder-access")
            .show(ui, |ui| {
                App::server_folders(ui, "invite-folder-grants", tree, &mut self.invite_grants, &mut self.invite_open);
            });
        ui.horizontal_wrapped(|ui| {
            if skin::primary(ui, "Generate key", true).clicked() {
                match accounts.generate_invite(&self.invite_grants) {
                    Ok(invite) => {
                        self.fresh_invite = Some(invite);
                        self.invite_status = "";
                        self.invite_page = 0;
                        self.invite_log = None;
                        self.account_notice.clear();
                    }
                    Err(error) => {
                        self.account_notice = error;
                        self.account_failed = true;
                    }
                }
            }
            if skin::button(ui, "Save as default", false, true, false)
                .on_hover_text("Preselect these folders for invites after restarting Desktop.")
                .clicked()
            {
                let grants = compact_grants(&self.invite_grants);
                let defaults = published_invite_grants(&grants, &Config::load(home).published);
                let result = if defaults != grants {
                    Err("Choose folders within the saved Shared folders before saving a default.".into())
                } else {
                    save_json(&self.invite_defaults_path, &defaults)
                };
                (self.account_notice, self.account_failed) = match result {
                    Ok(()) if defaults.is_empty() => ("Default invite folders cleared.".into(), false),
                    Ok(()) => (format!("Saved {} default invite folders.", defaults.len()), false),
                    Err(error) => (error, true),
                };
            }
            if let Some((id, key)) = &self.fresh_invite {
                ui.label(format!("New key · {id}"));
                if skin::button(ui, "Copy key", false, true, false).clicked() {
                    ui.ctx().copy_text(key.clone());
                    self.account_notice = "Invite key copied.".into();
                    self.account_failed = false;
                }
            }
        });
        ui.separator();
        ui.heading("Invite key log");
        let previous = self.invite_status;
        ui.horizontal_wrapped(|ui| {
            for (value, label) in [("", "All"), ("pending", "Pending"), ("redeemed", "Redeemed"), ("revoked", "Revoked")] {
                ui.selectable_value(&mut self.invite_status, value, label);
            }
            if skin::button(ui, "Refresh", false, true, true).clicked() {
                self.invite_log = None;
            }
        });
        if self.invite_status != previous {
            self.invite_page = 0;
            self.invite_log = None;
        }
        let log = self.invite_log.get_or_insert_with(|| accounts.invite_log(self.invite_status, self.invite_page));
        let Ok(log) = log else {
            ui.label("Could not load the invite log. Use Refresh to try again.");
            return;
        };
        let next = log.more;
        let mut new_page = self.invite_page;
        ui.horizontal_wrapped(|ui| {
            if skin::page_button(ui, "Previous", false, new_page > 0).clicked() {
                new_page -= 1;
            }
            ui.small(format!("Page {} · Times in UTC", u64::from(self.invite_page) + 1));
            if skin::page_button(ui, "Next", true, next).clicked() {
                new_page = new_page.saturating_add(1);
            }
        });
        if new_page != self.invite_page {
            self.invite_page = new_page;
            self.invite_log = None;
            ui.ctx().request_repaint();
            return;
        }
        if log.rows.is_empty() {
            ui.label("No invites match this view.");
        }
        let mut revoke = None;
        for (index, invite) in log.rows.iter().enumerate() {
            let (status, color) = match invite.status.as_str() {
                "redeemed" => ("Redeemed", skin::want(ui)),
                "revoked" => ("Revoked", skin::remove(ui)),
                _ => ("Pending", skin::ink(ui)),
            };
            let fill = if index % 2 == 0 { skin::face(ui) } else { skin::paper(ui) };
            ui.push_id(&invite.id, |ui| egui::Frame::new().fill(fill).inner_margin(8).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(&invite.id);
                    ui.label(egui::RichText::new(status).strong().color(color));
                    ui.label(format!("{} folder grants", invite.folder_grants));
                    if let Some(username) = &invite.redeemed_by {
                        ui.label(format!("Account {username}"));
                    }
                    if invite.status == "pending" && skin::button(ui, "Revoke", false, true, true).clicked() {
                        revoke = Some(invite.id.clone());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!("Created {}", invite.created_utc));
                    if let Some(time) = &invite.outcome_utc {
                        ui.small(format!("{status} {time}"));
                    } else if invite.status != "pending" {
                        ui.small("Outcome time unavailable");
                    }
                });
            }));
        }
        if let Some(id) = revoke {
            match accounts.revoke_invite(&id) {
                Ok(()) => {
                    self.account_notice = format!("Invite {id} revoked.");
                    self.account_failed = false;
                }
                Err(error) => {
                    self.account_notice = error;
                    self.account_failed = true;
                }
            }
            if self.fresh_invite.as_ref().is_some_and(|value| value.0 == id) {
                self.fresh_invite = None;
            }
            self.invite_log = None;
            ui.ctx().request_repaint();
        }
    }
}
impl App {
    pub(super) fn accounts_window(&mut self,ctx:&egui::Context){
        if self.tab!=4 || !self.o.server || self.o.remote.is_some(){
            self.server.manager_open=false;self.server.fresh_invite=None;self.server.password.clear();self.server.form_open=false;return;
        }
        if !self.server.manager_open{return;}
        let mut open=true;
        egui::Window::new("Manage accounts").id(egui::Id::new("host-account-manager")).open(&mut open).collapsible(false).resizable(true)
            .default_size(egui::vec2(840.,650.)).max_size((ctx.content_rect().size()-egui::vec2(30.,50.)).max(egui::vec2(180.,180.))).vscroll(true).show(ctx,|ui|{server_style(ui);self.server.account_manager_ui(ui,&self.folder_tree,&self.o.home);});
        self.server.manager_open=open;
        if !open{self.server.fresh_invite=None;self.server.invite_log=None;self.server.password.clear();self.server.form_open=false;}
    }
}
