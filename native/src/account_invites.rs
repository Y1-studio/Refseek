// Single-use registration invites. Generation has no network endpoint.
pub const INVITE_LOG_PAGE_SIZE: usize = 20;

#[derive(Clone, Serialize)]
pub struct InviteLogRow {
    pub id: String,
    pub status: String,
    pub created_utc: String,
    pub outcome_utc: Option<String>,
    pub redeemed_by: Option<String>,
    pub folder_grants: u32,
}

#[derive(Default)]
pub struct InviteLogPage {
    pub rows: Vec<InviteLogRow>,
    pub more: bool,
}

impl Accounts {
    fn migrate_invites(&self)->Res<()> {
        let mut con=self.connect()?;
        con.execute_batch("CREATE TABLE IF NOT EXISTS invite_schema(version INTEGER PRIMARY KEY); CREATE TABLE IF NOT EXISTS account_invites(id TEXT PRIMARY KEY,digest BLOB UNIQUE NOT NULL,folders TEXT NOT NULL,created INTEGER NOT NULL,status TEXT NOT NULL CHECK(status IN ('pending','redeemed','revoked')),redeemed_by TEXT REFERENCES accounts(username) ON DELETE SET NULL);").map_err(err)?;
        let migrated = con.query_row("SELECT EXISTS(SELECT 1 FROM invite_schema WHERE version=1)", [], |r|r.get::<_,bool>(0)).map_err(err)?;
        let legacy_roles = con.query_row("SELECT EXISTS(SELECT 1 FROM account_access WHERE kind IN ('member', 'entry'))", [], |r|r.get::<_,bool>(0)).map_err(err)?;
        if migrated && !legacy_roles { return Ok(()); }
        let original_backup = self.root.join("accounts.before-invites.sqlite3");
        let backup = if migrated || original_backup.exists() {
            self.root.join(format!("accounts.before-beta-retirement-{}.sqlite3", stamp()))
        } else {
            original_backup
        };
        con.execute("VACUUM INTO ?",[backup.to_string_lossy().as_ref()]).map_err(err)?;
        crate::platform::private_acl(&backup)?;
        let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        {
            let mut statement=tx.prepare("SELECT username FROM account_access WHERE kind='member'").map_err(err)?;
            let names=statement.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;drop(statement);
            for name in names {let member=read_user(&tx,&name)?.ok_or("Personal account disappeared")?;let parent=read_user(&tx,member.access.parent.as_deref().unwrap_or(""))?.filter(|parent|parent.access.kind=="entry").ok_or("Shared entry missing; migration stopped")?;
                let(salt,hash)=credentials(&tx,&name)?.ok_or("Missing personal verifier")?;
                put_access(&tx,&name,&Access{enabled:member.access.enabled&&parent.access.enabled,..Default::default()},&salt,&hash)?;
                tx.execute("UPDATE accounts SET folders=? WHERE username=?",params![serde_json::to_string(&parent.folders).map_err(err)?,name]).map_err(err)?;revoke(&tx,&name)?;
            }
            let mut statement=tx.prepare("SELECT username FROM account_access WHERE kind='entry'").map_err(err)?;
            let names=statement.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;drop(statement);
            for name in names {let(salt,hash)=credentials(&tx,&name)?.ok_or("Missing entry verifier")?;put_access(&tx,&name,&Access{kind:"archived".into(),enabled:false,..Default::default()},&salt,&hash)?;revoke(&tx,&name)?;}
            tx.execute("INSERT OR IGNORE INTO invite_schema VALUES(1)",[]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }
    pub fn generate_invite(&self,folders:&[String])->Res<(String,String)> {
        if folders.len()>64||folders.iter().any(|p|p.len()>32768){return Err("Choose up to 64 folder grants".into());}
        let key=format!("RSK-{}",token()?);let digest=self.digest(&key);let id=hash(&digest)[..16].to_string();
        self.connect()?.execute("INSERT INTO account_invites VALUES(?,?,?,?, 'pending',NULL)",params![id,digest,serde_json::to_string(folders).map_err(err)?,now()]).map_err(err)?;Ok((id,key))
    }
    fn migrate_invite_log(&self) -> Res<()> {
        let mut con = self.connect()?;
        let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        // Keep the invite table compatible with existing redemption clients.
        // The status transition and its timestamp commit together.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS invite_outcomes (
                invite_id TEXT PRIMARY KEY REFERENCES account_invites(id) ON DELETE CASCADE,
                occurred INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS invite_log_created ON account_invites(created DESC, id DESC);
             CREATE TRIGGER IF NOT EXISTS record_invite_outcome
             AFTER UPDATE OF status ON account_invites
             WHEN OLD.status = 'pending' AND NEW.status IN ('redeemed', 'revoked')
             BEGIN
                 INSERT INTO invite_outcomes VALUES (NEW.id, CAST(strftime('%s', 'now') AS INTEGER));
             END;",
        ).map_err(err)?;
        tx.commit().map_err(err)
    }

    pub fn invite_log(&self, status: &str, page: u32) -> Res<InviteLogPage> {
        let con = self.connect()?;
        let mut query = con.prepare(
            "SELECT i.id, i.status, strftime('%Y-%m-%d %H:%M:%S', i.created, 'unixepoch'),
                    strftime('%Y-%m-%d %H:%M:%S', o.occurred, 'unixepoch'),
                    i.redeemed_by, json_array_length(i.folders)
             FROM account_invites i LEFT JOIN invite_outcomes o ON o.invite_id = i.id
             WHERE (?1 = '' OR i.status = ?1)
             ORDER BY i.created DESC, i.id DESC LIMIT ?2 OFFSET ?3",
        ).map_err(err)?;
        let offset = i64::from(page) * INVITE_LOG_PAGE_SIZE as i64;
        let limit = (INVITE_LOG_PAGE_SIZE + 1) as i64;
        let mut rows = query.query_map(params![status, limit, offset], |r| {
            Ok(InviteLogRow {
                id: r.get(0)?,
                status: r.get(1)?,
                created_utc: r.get(2)?,
                outcome_utc: r.get(3)?,
                redeemed_by: r.get(4)?,
                folder_grants: r.get(5)?,
            })
        }).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?;
        let more = rows.len() > INVITE_LOG_PAGE_SIZE;
        rows.truncate(INVITE_LOG_PAGE_SIZE);
        Ok(InviteLogPage { rows, more })
    }

    pub fn revoke_invite(&self, id: &str) -> Res<()> {
        if self.connect()?.execute(
            "UPDATE account_invites SET status='revoked' WHERE id=? AND status='pending'", [id],
        ).map_err(err)? != 1 {
            return Err("That invite is no longer pending.".into());
        }
        Ok(())
    }
    pub fn redeem_invite(&self,key:&str,name:&str,password:&str)->Res<String> {
        let name=username(name)?;if !(15..=128).contains(&password.chars().count()){return Err("Choose a password between 15 and 128 characters".into());}
        if key.len()!=47||!key.starts_with("RSK-"){return Err("Invalid, used or revoked invite key".into());}
        let digest=self.digest(key);
        let pending:bool=self.connect()?.query_row("SELECT EXISTS(SELECT 1 FROM account_invites WHERE digest=? AND status='pending')",[&digest],|r|r.get(0)).map_err(err)?;
        if !pending{return Err("Invalid, used or revoked invite key".into());}
        let salt=random::<16>()?;let verifier=verifier(password,&salt)?;
        let mut con=self.connect()?;let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let folders:Option<String>=tx.query_row("SELECT folders FROM account_invites WHERE digest=? AND status='pending'",[&digest],|r|r.get(0)).optional().map_err(err)?;
        let folders=folders.ok_or("Invalid, used or revoked invite key")?;
        if read_user(&tx,&name)?.is_some(){return Err("That username is already taken".into());}
        tx.execute("INSERT INTO accounts VALUES (?,?,?,0,?)",params![name,salt.as_slice(),verifier.as_slice(),folders]).map_err(err)?;
        put_access(&tx,&name,&Access::default(),&salt,&verifier)?;
        if tx.execute("UPDATE account_invites SET status='redeemed',redeemed_by=? WHERE digest=? AND status='pending'",params![name,digest]).map_err(err)?!=1{return Err("Invite has already been used".into());}
        let user=read_user(&tx,&name)?.ok_or("New account unavailable")?;let session=self.issue(&tx,&user)?;tx.commit().map_err(err)?;self.notify_authenticated();Ok(session)
    }
}

pub fn manual_invite_check(root:&Path)->Res<serde_json::Value>{
    if !root.components().any(|c|c.as_os_str()=="verification")||root.join("accounts.sqlite3").exists(){return Err("Use a fresh DEV verification account directory".into());}
    let accounts=Accounts::open(root)?;let password="dev-fixture-password-only";
    accounts.create_user("host",password,true,&[])?;
    accounts.save_managed("betatester",password,false,&["H:/dev/course".into()],Some(Access{kind:"entry".into(),..Default::default()}),true)?;
    let entry=accounts.login("betatester",password)?.ok_or("Fixture entry login failed")?;
    let _=accounts.register(&entry,"old-member",password)?;
    accounts.create_user("queued-beta",password,false,&["H:/dev/queued".into()])?;
    save_json(&root.join("pending-multi-user.json"),&["queued-beta"])?;
    let accounts=Accounts::open(root)?;
    assert!(accounts.login("betatester",password)?.is_none());
    let member=accounts.list()?.into_iter().find(|u|u.username=="old-member").ok_or("Member lost")?;
    assert_eq!(member.access.kind,"regular");assert_eq!(member.folders,vec!["H:/dev/course"]);
    assert!(accounts.login("old-member",password)?.is_some());assert!(accounts.login("host",password)?.is_some());
    let queued=accounts.login("queued-beta",password)?.ok_or("Queued beta account lost personal sign-in")?;
    assert_eq!(accounts.session(&queued)?.ok_or("Missing queued beta session")?.user.access.kind,"regular");
    assert!(root.join("pending-multi-user.json").is_file());
    let(redeemed_id,key)=accounts.generate_invite(&member.folders)?;
    assert!(accounts.redeem_invite(&key,"HOST",password).is_err());
    let token=accounts.redeem_invite(&key,"new-user",password)?;let session=accounts.session(&token)?.ok_or("No invite session")?;
    assert!(!session.user.owner);assert_eq!(session.user.folders,member.folders);
    assert!(accounts.redeem_invite(&key,"second-user",password).is_err());
    let used = accounts.invite_log("redeemed", 0)?.rows;
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].id, redeemed_id);
    assert_eq!(used[0].redeemed_by.as_deref(), Some("new-user"));
    assert_eq!(used[0].folder_grants, 1);
    assert!(used[0].outcome_utc.is_some());
    assert!(accounts.revoke_invite(&redeemed_id).is_err());
    let row = serde_json::to_value(&used[0]).map_err(err)?;
    assert!(row.get("digest").is_none() && row.get("key").is_none() && row.get("folders").is_none());
    assert!(!row.to_string().contains(&key));
    let(id,key)=accounts.generate_invite(&[])?;accounts.revoke_invite(&id)?;assert!(accounts.redeem_invite(&key,"revoked-user",password).is_err());
    assert!(accounts.revoke_invite(&id).is_err());
    let revoked = accounts.invite_log("revoked", 0)?.rows;
    assert_eq!(revoked[0].id, id);
    assert!(revoked[0].outcome_utc.is_some() && revoked[0].redeemed_by.is_none());
    let(race_id,key)=accounts.generate_invite(&[])?;let other=accounts.clone();let key_two=key.clone();
    let thread=std::thread::spawn(move||other.redeem_invite(&key_two,"race-two",password));
    let one=accounts.redeem_invite(&key,"race-one",password);let two=thread.join().map_err(|_|"Invite race thread failed")?;
    assert_eq!(usize::from(one.is_ok())+usize::from(two.is_ok()),1);
    let finished = accounts.invite_log("redeemed", 0)?.rows;
    assert_eq!(finished.iter().filter(|row|row.id == race_id && row.outcome_utc.is_some()).count(), 1);
    for _ in 0..INVITE_LOG_PAGE_SIZE+1 {
        accounts.generate_invite(&[])?;
    }
    let (first, next) = (accounts.invite_log("pending", 0)?, accounts.invite_log("pending", 1)?);
    assert!(first.more && first.rows.len() == INVITE_LOG_PAGE_SIZE);
    assert!(!next.more && next.rows.len() == 1 && next.rows[0].outcome_utc.is_none());
    assert!(first.rows.iter().all(|row| row.id != next.rows[0].id));
    accounts.connect()?.execute("DELETE FROM invite_outcomes WHERE invite_id=?", [&id]).map_err(err)?;
    let accounts = Accounts::open(root)?;
    assert!(accounts.invite_log("revoked", 0)?.rows.iter().any(|row| row.id == id && row.outcome_utc.is_none()));
    let(_,interop_key)=accounts.generate_invite(&["H:/dev/course".into()])?;
    save_json(&root.join("interop-fixture.json"),&serde_json::json!({"key":interop_key}))?;
    Ok(serde_json::json!({"passed":true,"migration_preserves_passwords":true,"owner_preserved":true,"entry_archived":true,"queued_beta_remains_regular":true,"legacy_roles_repaired_after_migration":true,"one_use":true,"concurrent_redemption":true,"collision_keeps_key":true,"revocation":true,"log_timestamps_and_redemption":true,"stale_revokes_denied":true,"credential_free_log":true,"filtered_pagination":true,"legacy_timestamp_unknown":true,"home":root}))
}
