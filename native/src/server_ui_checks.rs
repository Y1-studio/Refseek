//! Opt-in interaction diagnostic. All accounts belong to a disposable --home.
use super::*;

pub(super) fn run(home: &std::path::Path) -> Res<serde_json::Value> {
    let home = home.join("account-editor-fixture");
    std::fs::create_dir_all(&home).map_err(err)?;
    // Refuse to write into a reused fixture containing accounts.
    let mut state = State::new(&home, true);
    if !state.users.is_empty() {
        return Err("Account UI check requires a fresh diagnostic home".into());
    }
    let accounts = state
        .accounts
        .clone()
        .ok_or_else(|| state.account_notice.clone())?;
    let tree = FolderTree::new(vec![SearchFolder {
        path: home.join("indexed-course"),
        files: 1,
        depth: 0,
    }]);
    let ctx = egui::Context::default();
    let draw = |state: &mut State, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    server_style(ui);
                    state.accounts_ui(ui, &tree);
                });
            },
        );
    };
    let click = |state: &mut State, control: &str| -> Res<()> {
        let rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("server-account-control", control))))
            .ok_or_else(|| format!("Missing account {control} control"))?;
        let pos = rect.center();
        for pressed in [true, false] {
            draw(
                state,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        draw(state, vec![]);
        Ok(())
    };
    let wait = |state: &mut State| -> Res<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        while state.account_work.is_some() && Instant::now() < deadline {
            state.poll(&ctx);
            thread::sleep(Duration::from_millis(10));
        }
        if state.account_work.is_some() {
            return Err("Account save exceeded its diagnostic deadline".into());
        }
        Ok(())
    };
    draw(&mut state, vec![]);
    draw(&mut state, vec![]);
    click(&mut state, "new")?;
    if !state.form_open || !state.owner || state.editing {
        return Err("Create did not open a first-owner editor".into());
    }
    // Actual pointer focus and text events, followed by the actual submit button.
    click(&mut state, "username")?;
    draw(
        &mut state,
        vec![egui::Event::Text("  CourseOwner  ".into())],
    );
    click(&mut state, "password")?;
    draw(&mut state, vec![egui::Event::Text("short".into())]);
    click(&mut state, "submit")?;
    if !state.account_failed
        || state.password != "short"
        || !state.users.is_empty()
        || !state.form_open
    {
        return Err(
            "Invalid account did not show an error and preserve the entered password".into(),
        );
    }
    // Complete the same password after the recoverable validation error.
    click(&mut state, "password")?;
    let end = egui::Event::Key {
        key: egui::Key::End,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    draw(
        &mut state,
        vec![end, egui::Event::Text("-verification-password".into())],
    );
    let password = state.password.clone();
    state.grants = vec![tree.folders[0].path.to_string_lossy().into_owned()];
    click(&mut state, "submit")?;
    if state.account_work.is_none() || state.password != password {
        return Err("Valid Create did not start asynchronous saving".into());
    }
    wait(&mut state)?;
    if state.account_failed
        || state.users.len() != 1
        || state.name != "courseowner"
        || !state.password.is_empty()
        || !state.editing
    {
        return Err(format!("Create failed: {}", state.account_notice));
    }
    let token = accounts
        .login("CourseOwner", &password)?
        .ok_or("Created account cannot sign in")?;
    let session = accounts
        .session(&token)?
        .ok_or("Created account session missing")?;
    if !session.user.owner || session.user.folders != state.grants {
        return Err("Created account lost its role or grants".into());
    }
    // Blank-password edits preserve credentials and revoke prior sessions.
    state.save_account(&tree);
    wait(&mut state)?;
    if state.account_failed
        || accounts.session(&token)?.is_some()
        || accounts.login("courseowner", &password)?.is_none()
    {
        return Err(
            "Editing with blank password changed credentials or kept an old session".into(),
        );
    }
    // Transactional create-only guard prevents a second form from overwriting credentials.
    if accounts
        .create_user("COURSEOWNER", "different-password-value", false, &[])
        .is_ok()
        || accounts.login("courseowner", &password)?.is_none()
    {
        return Err("Create-only account operation overwrote an existing account".into());
    }
    state.new_account();
    state.name = "CourseOwner".into();
    state.password = "duplicate-password-value".into();
    state.save_account(&tree);
    if !state.account_failed
        || state.account_work.is_some()
        || state.password != "duplicate-password-value"
    {
        return Err("Duplicate username did not retain the draft".into());
    }
    state.name = "viewer".into();
    state.password = "viewer-password-value".into();
    state.grants = vec![
        home.join("unindexed-private")
            .to_string_lossy()
            .into_owned(),
    ];
    state.save_account(&tree);
    wait(&mut state)?;
    if !state.account_failed || state.password != "viewer-password-value" || !state.form_open {
        return Err("Background account failure discarded the draft".into());
    }
    state.grants.clear();
    state.save_account(&tree);
    wait(&mut state)?;
    if state.account_failed || state.users.len() != 2 || state.owner {
        return Err("Second viewer account was not created".into());
    }
    let token = accounts
        .login("viewer", "viewer-password-value")?
        .ok_or("Viewer login failed")?;
    if !accounts.session(&token)?.unwrap().user.folders.is_empty() {
        return Err("New account received implicit content access".into());
    }
    let reopened = State::new(&home, true);
    if reopened.users.len() != 2 {
        return Err("Created accounts did not survive reopening".into());
    }
    state.account_removing = true;
    let (tx, rx) = mpsc::channel();
    state.account_work = Some(rx);
    tx.send(accounts.remove("courseowner").and_then(|_| accounts.list()))
        .map_err(err)?;
    wait(&mut state)?;
    if !state.account_failed || !state.account_notice.contains("owner") {
        return Err("Last-owner protection missing from editor feedback".into());
    }
    let mut missing = State::new(&home, false);
    missing.new_account();
    missing.name = "valid".into();
    missing.password = "a-valid-long-password".into();
    missing.save_account(&tree);
    if !missing.account_failed || !missing.account_notice.contains("unavailable") {
        return Err("Unavailable account store failed silently".into());
    }
    // A persisted owner stays protected even if its checkbox has an unsaved change.
    state.account_removing = false;
    state.name = "courseowner".into();
    state.owner = false;
    state.editing = true;
    state.form_open = true;
    draw(&mut state, vec![]);
    draw(&mut state, vec![]);
    click(&mut state, "delete")?;
    if state.delete_confirmation.is_some() || state.account_work.is_some() {
        return Err("Unsaved owner changes enabled permanent deletion".into());
    }
    state.name = "viewer".into();
    state.password = "preserve-delete-draft".into();
    state.account_notice.clear();
    state.account_failed = false;
    draw(&mut state, vec![]);
    draw(&mut state, vec![]);
    click(&mut state, "delete")?;
    if state.delete_confirmation.as_deref() != Some("viewer") || state.account_work.is_some() || accounts.list()?.len() != 2 {
        return Err("Delete button did not require a separate confirmation".into());
    }
    click(&mut state, "delete-cancel")?;
    if state.delete_confirmation.is_some() || state.password != "preserve-delete-draft" || accounts.list()?.len() != 2 {
        return Err("Cancel deletion changed the account or draft".into());
    }
    // Seed the legacy session table too; deletion must revoke both session formats.
    let con = rusqlite::Connection::open(accounts.root.join("accounts.sqlite3")).map_err(err)?;
    con.execute("INSERT INTO sessions SELECT digest,username,csrf,expires FROM auth_sessions WHERE username='viewer'", []).map_err(err)?;
    click(&mut state, "delete")?;
    click(&mut state, "delete-confirm")?;
    wait(&mut state)?;
    if state.account_failed || state.form_open || state.users.len() != 1
        || !state.account_notice.contains("permanently deleted") || accounts.session(&token)?.is_some() {
        return Err(format!("Confirmed deletion did not update the UI and revoke access: {}", state.account_notice));
    }
    for table in ["accounts", "account_access", "sessions", "auth_sessions"] {
        let count: i64 = con.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE username='viewer'"), [], |r| r.get(0)).map_err(err)?;
        if count != 0 { return Err(format!("Permanent deletion left viewer records in {table}")); }
    }
    if accounts.login("viewer", "viewer-password-value")?.is_some()
        || accounts.delete_user("courseowner").is_ok() || accounts.delete_user("missing-user").is_ok() {
        return Err("Deleted account login or owner/missing-account protection failed".into());
    }
    let reopened = Accounts::open(&accounts.root)?;
    if reopened.list()?.iter().any(|u| u.username == "viewer") {
        return Err("Permanently deleted account reappeared after reopening".into());
    }
    // The name can be reused, but the deleted account's old session must stay invalid.
    accounts.create_user("viewer", "viewer-password-value", false, &[])?;
    let replacement = accounts.login("viewer", "viewer-password-value")?.ok_or("Deleted username could not be reused")?;
    if accounts.session(&token)?.is_some() || accounts.session(&replacement)?.is_none() {
        return Err("Reusing a username restored the deleted account's old session".into());
    }
    let password = "deletion-fixture-password";
    accounts.save_managed("delete-entry", password, false, &[], Some(crate::server_accounts::Access {
        kind: "entry".into(), ..Default::default()
    }), true)?;
    let gate = accounts.login("delete-entry", password)?.ok_or("Delete-entry login failed")?;
    let linked = accounts.register(&gate, "delete-member", password)?;
    if accounts.delete_user("delete-entry").is_ok() || accounts.session(&linked)?.is_none() {
        return Err("Shared-entry deletion removed or disconnected a linked personal account".into());
    }
    accounts.delete_user("DELETE-MEMBER")?;
    if accounts.session(&linked)?.is_some() { return Err("Deleted personal account kept its session".into()); }
    accounts.delete_user("delete-entry")?;
    accounts.create_user("delete-archived", password, false, &[])?;
    accounts.remove("delete-archived")?;
    accounts.delete_user("delete-archived")?;
    wait_for_auth_refresh(&mut state, &ctx)?;
    if state.users.len() != 2 || accounts.list()?.len() != 2 {
        return Err("Deletion scenarios left extra accounts".into());
    }
    let permanent_delete = serde_json::json!({"passed":true,"real_delete_and_confirm_buttons":true,
        "cancel_preserves_account_and_draft":true,"count_decreases_immediately":true,"credentials_and_both_session_tables_removed":true,
        "owner_protected_in_ui_and_transaction":true,"linked_entry_protected":true,"member_and_empty_entry_deletion":true,
        "archived_account_deletion":true,"deletion_survives_reopen":true,"username_reusable_without_restoring_sessions":true});
    let auth_refresh = check_auth_refresh(&mut state, &ctx, &tree)?;
    Ok(
        serde_json::json!({"passed":true,"real_create_button_and_text_entry":true,"short_password_preserved":true,
        "first_owner_automatic":true,"async_creation_and_login":true,"blank_edit_keeps_password_revokes_sessions":true,
        "duplicate_creation_atomic":true,"background_error_keeps_form":true,"viewer_default_no_grants":true,
        "reopen_persists":true,"last_owner_error_visible":true,"unavailable_store_visible":true,
        "auth_refresh":auth_refresh,"permanent_delete":permanent_delete}),
    )
}

fn wait_for_auth_refresh(state: &mut State, ctx: &egui::Context) -> Res<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        state.poll(ctx);
        if state.account_work.is_none() && state.account_refresh.is_none() && !state.account_refresh_needed {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("Event-driven account refresh exceeded its diagnostic deadline".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn check_auth_refresh(state: &mut State, ctx: &egui::Context, tree: &FolderTree) -> Res<serde_json::Value> {
    let accounts = state.accounts.clone().ok_or("Missing diagnostic accounts")?;
    wait_for_auth_refresh(state, ctx)?;
    let password = "event-refresh-password-only";
    accounts.save_managed("betatester", password, false, &[], Some(crate::server_accounts::Access {
        kind: "entry".into(), ..Default::default()
    }), true)?;
    let before = state.users.len();
    // Creating an account outside the UI alone must not start a periodic reload.
    for _ in 0..8 {
        state.poll(ctx);
        if state.account_refresh.is_some() || state.account_refresh_needed || state.users.len() != before {
            return Err("Idle account UI refreshed without authentication".into());
        }
    }
    let woke = Arc::new(AtomicBool::new(false));
    let wake_flag = woke.clone();
    ctx.set_request_repaint_callback(move |_| { wake_flag.store(true, Ordering::Relaxed); });
    for _ in 0..3 { let _ = ctx.run(egui::RawInput::default(), |_| {}); }
    woke.store(false, Ordering::Relaxed);
    let gate = accounts.login("betatester", password)?.ok_or("Entry login failed")?;
    if !woke.load(Ordering::Relaxed) {
        return Err("Successful authentication did not wake the UI".into());
    }
    wait_for_auth_refresh(state, ctx)?;
    if state.users.len() != before + 1 {
        return Err("Successful entry login did not refresh accounts".into());
    }
    state.new_account();
    state.name = "unsaved-draft".into();
    state.password = "unsaved-draft-password".into();
    state.grants = vec![tree.folders[0].path.to_string_lossy().into_owned()];
    state.account_notice = "Draft feedback".into();
    let draft = (state.name.clone(), state.password.clone(), state.grants.clone(),
        state.owner, state.editing, state.form_open, state.access.clone(), state.account_notice.clone());
    let member = accounts.register(&gate, "personal-one", password)?;
    wait_for_auth_refresh(state, ctx)?;
    if state.users.len() != before + 2 || !state.users.iter().any(|u| u.username == "personal-one") {
        return Err("Registration did not refresh account count and list".into());
    }
    let output = ctx.run(egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100., 900.))),
        ..Default::default()
    }, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| state.accounts_ui(ui, tree));
    });
    let heading = format!("Accounts ({})", before + 2);
    if !output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == heading)) {
        return Err("Refreshed account count was not rendered in the heading".into());
    }
    if (state.name.clone(), state.password.clone(), state.grants.clone(), state.owner, state.editing,
        state.form_open, serde_json::to_value(&state.access).map_err(err)?, state.account_notice.clone())
        != (draft.0, draft.1, draft.2, draft.3, draft.4, draft.5, serde_json::to_value(draft.6).map_err(err)?, draft.7) {
        return Err("Authentication refresh discarded the open editor draft".into());
    }
    // Failures and ordinary session reads emit no event and start no worker.
    if accounts.login("betatester", "incorrect-password")?.is_some()
        || accounts.register(&gate, "expired-entry", password).is_ok()
        || accounts.session(&member)?.is_none() {
        return Err("Failed-authentication fixture did not behave as expected".into());
    }
    for _ in 0..8 {
        state.poll(ctx);
        if state.account_refresh.is_some() || state.account_refresh_needed {
            return Err("Failed authentication or session check triggered a refresh".into());
        }
    }
    let gate = accounts.login("betatester", password)?.ok_or("Repeat entry login failed")?;
    wait_for_auth_refresh(state, ctx)?;
    accounts.member_login(&gate, "personal-one", password)?.ok_or("Personal login failed")?;
    // The pending event must start a worker even though the count has not changed.
    state.poll(ctx);
    if state.account_refresh.is_none() {
        return Err("Existing personal sign-in did not trigger a refresh".into());
    }
    wait_for_auth_refresh(state, ctx)?;
    if state.users.len() != before + 2 {
        return Err("Existing personal sign-in changed the account count".into());
    }
    let gate_one = accounts.login("betatester", password)?.ok_or("Concurrent entry login failed")?;
    let gate_two = accounts.login("betatester", password)?.ok_or("Concurrent entry login failed")?;
    wait_for_auth_refresh(state, ctx)?;
    // Hold an ordinary save result with an old list while two registrations complete.
    let stale_users = accounts.list()?;
    let (save_tx, save_rx) = mpsc::channel();
    state.account_work = Some(save_rx);
    let workers: Vec<_> = [(gate_one, "personal-two"), (gate_two, "personal-three")].into_iter().map(|(gate, name)| {
        let accounts = accounts.clone();
        thread::spawn(move || accounts.register(&gate, name, password))
    }).collect();
    for worker in workers {
        worker.join().map_err(|_| "Concurrent registration panicked")??;
    }
    state.poll(ctx);
    if !state.account_refresh_needed || state.account_refresh.is_some() {
        return Err("Registrations did not defer their refresh during account saving".into());
    }
    // Complete a real account save, then deliver its intentionally older list.
    accounts.save_managed("viewer", "", false, &[], None, false)?;
    save_tx.send(Ok(stale_users)).map_err(err)?;
    state.account_removing = false;
    wait_for_auth_refresh(state, ctx)?;
    if state.users.len() != before + 4 || state.users.len() != accounts.list()?.len() {
        return Err("Overlapping registrations and save left a stale account count".into());
    }
    // Also discard a refresh completed before a save when both arrive in the same frame.
    let (refresh_tx, refresh_rx) = mpsc::channel();
    refresh_tx.send(Ok(vec![])).map_err(err)?;
    state.account_refresh = Some(refresh_rx);
    let (save_tx, save_rx) = mpsc::channel();
    save_tx.send(accounts.list()).map_err(err)?;
    state.account_work = Some(save_rx);
    wait_for_auth_refresh(state, ctx)?;
    if state.users.len() != before + 4 {
        return Err("An old refresh overwrote a completed account save".into());
    }
    // A failed read keeps the last valid list and draft, and does not retry while idle.
    let (tx, rx) = mpsc::channel();
    tx.send(Err("isolated read failure".into())).map_err(err)?;
    state.account_refresh = Some(rx);
    state.password = "keep-after-read-error".into();
    state.poll(ctx);
    if state.users.len() != before + 4 || state.password != "keep-after-read-error"
        || !state.account_failed || !state.account_notice.contains("isolated read failure") {
        return Err("Failed refresh discarded the last list or draft".into());
    }
    state.poll(ctx);
    if state.account_refresh.is_some() || state.account_refresh_needed {
        return Err("Failed refresh retried without another authentication event".into());
    }
    Ok(serde_json::json!({"passed":true,"entry_login_refresh":true,"registration_refresh":true,
        "authentication_wakes_ui":true,"rendered_heading":heading,
        "existing_member_login_same_count":true,"idle_and_rejected_auth_no_refresh":true,
        "session_reads_no_refresh":true,"editor_draft_preserved":true,"concurrent_registrations":2,
        "save_overlap_keeps_latest_count":true,"stale_refresh_discarded":true,"read_failure_preserves_state":true,
        "initial_count":before,"final_count":state.users.len()}))
}

impl App {
    /// Account-only native screenshot diagnostic: no CRT checks, models, or listeners.
    pub(in crate::app) fn account_refresh_ui_check(&mut self, ctx: &egui::Context) -> Res<()> {
        if !self.o.home.components().any(|p| p.as_os_str() == "verification") || !self.o.server {
            return Err("Account refresh UI check requires --server and an isolated verification home".into());
        }
        if self.gui.crt {
            return Err("Account refresh UI check requires isolated preferences with CRT off".into());
        }
        if Instant::now() >= self.smoke_deadline {
            return Err("Account refresh screenshot exceeded its diagnostic deadline".into());
        }
        if self.smoke_stage == 0 {
            self.diagnostic_evidence = run(&self.o.home)?;
            self.server = State::new(&self.o.home.join("account-editor-fixture"), true);
            self.server.poll(ctx);
            let before = self.server.users.len();
            let accounts = self.server.accounts.clone().ok_or("Screenshot accounts unavailable")?;
            let password = "event-refresh-password-only";
            let gate = accounts.login("betatester", password)?.ok_or("Screenshot entry login failed")?;
            accounts.register(&gate, "screenshot-member", password)?;
            self.diagnostic_evidence["screenshot_count_before"] = before.into();
            self.diagnostic_evidence["screenshot_count_expected"] = (before + 1).into();
            self.tab = 4;
            self.smoke_stage = 1;
            return Ok(());
        }
        if self.smoke_stage == 1 && self.server.account_refresh.is_none() && !self.server.account_refresh_needed {
            if self.server.users.len() != self.diagnostic_evidence["screenshot_count_expected"].as_u64().unwrap() as usize
                || !self.server.users.iter().any(|u| u.username == "screenshot-member") {
                return Err("Actual native Server UI did not receive the registration event".into());
            }
            self.diagnostic_evidence["screenshot_count_after"] = self.server.users.len().into();
            if std::env::args().any(|a| a == "--server-account-delete-ui-check") {
                let user = self.server.users.iter().find(|u| u.username == "screenshot-member")
                    .cloned().ok_or("Missing deletion preview account")?;
                self.server.name = user.username.clone();
                self.server.owner = user.owner;
                self.server.access = user.access;
                self.server.grants = user.folders;
                self.server.editing = true;
                self.server.form_open = true;
                self.server.delete_confirmation = Some(user.username);
                self.diagnostic_evidence["delete_confirmation_preview"] = true.into();
            }
            self.smoke_stage = 2;
            self.screenshot_at = Some(Instant::now() + Duration::from_millis(500));
        }
        if self.screenshot_at.is_some_and(|at| Instant::now() >= at) {
            self.screenshot_at = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        for event in ctx.input(|i| i.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = event {
                let path = self.o.home.join("verification/account-refresh-server.png");
                std::fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
                let raw: Vec<_> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(&path, &raw, image.size[0] as u32, image.size[1] as u32,
                    image::ColorType::Rgba8).map_err(err)?;
                self.diagnostic_evidence["screenshot"] = serde_json::json!(path);
                self.diagnostic_evidence["crt"] = false.into();
                self.diagnostic_evidence["no_model_started"] = self.thread.is_none().into();
                save_json(&self.o.report, &self.diagnostic_evidence)?;
                self.stop();
            }
        }
        Ok(())
    }
}
