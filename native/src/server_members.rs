// Shared schema with Browser's multi_accounts.py. Legacy gated verifiers are empty,
// never usable by an older client/server. All new sessions use a separate table.
fn read_user(con:&Connection,name:&str)->Res<Option<User>> {
    let row=con.query_row("SELECT a.username,a.owner,a.folders,COALESCE(m.kind,'regular'),m.parent,COALESCE(m.enabled,1),COALESCE(m.registration_open,1),COALESCE(m.member_limit,500) FROM accounts a LEFT JOIN account_access m USING(username) WHERE a.username=?",[name],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,Option<String>>(4)?,r.get::<_,bool>(5)?,r.get::<_,bool>(6)?,r.get::<_,u32>(7)?))).optional().map_err(err)?;
    row.map(|(username,owner,folders,kind,parent,enabled,registration_open,member_limit)|Ok(User{username,owner,folders:serde_json::from_str(&folders).map_err(err)?,access:Access{kind,parent,enabled,registration_open,member_limit}})).transpose()
}
pub fn manual_check(root:&Path)->Res<serde_json::Value>{
    if !root.components().any(|c|c.as_os_str()=="verification") || root.join("accounts.sqlite3").exists(){return Err("Use a fresh disposable verification account directory".into())}
    let a=Accounts::open(root)?;let password="isolated-fixture-password-only";
    a.create_user("owner",password,true,&[])?;
    let entry=Access{kind:"entry".into(),member_limit:2,..Default::default()};
    a.save_managed("betatester",password,false,&["H:/fixture-one".into()],Some(entry.clone()),true)?;
    let t=a.login("betatester",password)?.ok_or("Entry login failed")?;
    assert_eq!(a.session(&t)?.unwrap().stage,"entry");
    let alice=a.register(&t,"Alice",password)?;assert!(a.session(&t)?.is_none());assert_eq!(a.session(&alice)?.unwrap().user.folders,vec!["H:/fixture-one"]);
    assert!(a.login("alice",password)?.is_none());
    let t=a.login("betatester",password)?.unwrap();assert!(a.register(&t,"BETATESTER",password).is_err());
    let bob=a.register(&t,"bob",password)?;
    let t=a.login("betatester",password)?.unwrap();assert!(a.register(&t,"overflow",password).is_err());
    a.save_managed("betatester","",false,&["H:/changed".into()],Some(entry.clone()),false)?;
    assert!(a.session(&alice)?.is_none()&&a.session(&bob)?.is_none());
    let t=a.login("betatester",password)?.unwrap();let alice=a.member_login(&t,"alice",password)?.unwrap();assert_eq!(a.session(&alice)?.unwrap().user.folders,vec!["H:/changed"]);
    a.convert("alice",false)?;assert!(a.session(&alice)?.is_none());assert!(a.login("alice",password)?.is_some());
    a.convert("betatester",true)?;assert!(a.login("betatester",password)?.is_none());let bob=a.login("bob",password)?.unwrap();assert_eq!(a.session(&bob)?.unwrap().user.folders,vec!["H:/changed"]);
    let con=a.connect()?;assert_eq!(con.query_row("SELECT length(verifier) FROM accounts WHERE username='betatester'",[],|r|r.get::<_,i64>(0)).map_err(err)?,0);
    a.save_managed("interop",password,false,&["H:/interop".into()],Some(entry),true)?;let t=a.login("interop",password)?.unwrap();let _=a.register(&t,"interop-member",password)?;
    Ok(serde_json::json!({"passed":true,"home":root,"two_stages":true,"direct_bypass_rejected":true,"case_insensitive_collision":true,"cap":true,"inheritance":true,"revocation":true,"conversion_preserves_passwords":true,"legacy_fail_closed":true,"interop_ready":true}))
}
fn credentials(con:&Connection,name:&str)->Res<Option<(Vec<u8>,Vec<u8>)>> {
    con.query_row("SELECT CASE WHEN length(a.verifier)>0 THEN a.salt ELSE m.salt END,CASE WHEN length(a.verifier)>0 THEN a.verifier ELSE m.verifier END FROM accounts a LEFT JOIN account_access m USING(username) WHERE a.username=?",[name],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)
}
fn revoke(con:&Connection,name:&str)->Res<()> {
    for table in ["sessions","auth_sessions"] { con.execute(&format!("DELETE FROM {table} WHERE username=? OR username IN (SELECT username FROM account_access WHERE parent=?)"),params![name,name]).map_err(err)?; } Ok(())
}
fn put_access(con:&Connection,name:&str,access:&Access,salt:&[u8],hash:&[u8])->Res<()> {
    con.execute("INSERT INTO account_access VALUES (?,?,?,?,?,?,?,?) ON CONFLICT(username) DO UPDATE SET kind=excluded.kind,parent=excluded.parent,enabled=excluded.enabled,registration_open=excluded.registration_open,member_limit=excluded.member_limit,salt=excluded.salt,verifier=excluded.verifier",params![name,access.kind,access.parent,access.enabled,access.registration_open,access.member_limit,salt,hash]).map_err(err)?;
    if access.kind=="regular" && access.enabled {con.execute("UPDATE accounts SET salt=?,verifier=? WHERE username=?",params![salt,hash,name]).map_err(err)?;}
    else {con.execute("UPDATE accounts SET salt=X'',verifier=X'',owner=0 WHERE username=?",[name]).map_err(err)?;}
    Ok(())
}
fn valid_user(con:&Connection,name:&str)->Res<Option<User>> {
    let Some(mut user)=read_user(con,name)? else{return Ok(None)};
    if !user.access.enabled || user.access.kind=="archived" {return Ok(None)}
    if user.access.kind=="member" {
        let Some(parent)=read_user(con,user.access.parent.as_deref().unwrap_or(""))? else{return Ok(None)};
        if parent.access.kind!="entry" || !parent.access.enabled {return Ok(None)}
        user.folders=parent.folders;user.owner=false;
    }
    Ok(Some(user))
}
impl Accounts {
    pub fn list(&self)->Res<Vec<User>> { let con=self.connect()?;let mut stmt=con.prepare("SELECT username FROM accounts ORDER BY username").map_err(err)?;let names=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;names.into_iter().map(|n|read_user(&con,&n)?.ok_or("Account disappeared".into())).collect() }
    pub fn save_user(&self,name:&str,password:&str,owner:bool,folders:&[String])->Res<()> {self.save_managed(name,password,owner,folders,None,false)}
    pub fn create_user(&self,name:&str,password:&str,owner:bool,folders:&[String])->Res<()> {self.save_managed(name,password,owner,folders,None,true)}
    pub fn save_managed(&self,name:&str,password:&str,owner:bool,folders:&[String],access:Option<Access>,create:bool)->Res<()> {
        let name=username(name)?;
        if folders.len()>64 || folders.iter().any(|p|p.len()>32768){return Err("Too many account folder grants".into())}
        let credential=if password.is_empty(){None}else{if !(15..=128).contains(&password.chars().count()){return Err("Use a password between 15 and 128 characters".into())}let salt=random::<16>()?;Some((salt.to_vec(),verifier(password,&salt)?.to_vec()))};
        let mut con=self.connect()?;let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let old=read_user(&tx,&name)?;
        if create && old.is_some(){return Err("That username already exists. Choose a different personal username.".into())}
        let access=access.unwrap_or_else(||old.as_ref().map(|u|u.access.clone()).unwrap_or_default());
        if !["regular","entry","member","archived"].contains(&access.kind.as_str()) || !(1..=100000).contains(&access.member_limit){return Err("Invalid account options".into())}
        if owner && (access.kind!="regular" || !access.enabled){return Err("Multi user entries and disabled accounts cannot be owners".into())}
        if access.kind=="member" && old.as_ref().is_none_or(|u|u.access.kind!="member"||u.access.parent!=access.parent){return Err("Personal accounts must be created through their entry account".into())}
        if old.as_ref().is_some_and(|u|u.access.kind=="member") && access.kind!="member" {return Err("Use Convert to regular account".into())}
        let children:i64=tx.query_row("SELECT COUNT(*) FROM account_access WHERE parent=?",[&name],|r|r.get(0)).map_err(err)?;
        if children>0 && access.kind!="entry" {return Err("Convert the linked accounts before retiring this entry".into())}
        let owners:i64=tx.query_row("SELECT COUNT(*) FROM accounts WHERE owner=1",[],|r|r.get(0)).map_err(err)?;
        if (owners==0 || old.as_ref().is_some_and(|u|u.owner)&&owners==1) && !owner{return Err("Keep at least one owner account".into())}
        let (salt,hash)=credential.or(credentials(&tx,&name)?).ok_or("Set a password for a new account")?;
        let folders=if access.kind=="member"{vec![]}else{folders.to_vec()};
        tx.execute("INSERT INTO accounts(username,salt,verifier,owner,folders) VALUES (?,X'',X'',0,?) ON CONFLICT(username) DO UPDATE SET folders=excluded.folders",params![name,serde_json::to_string(&folders).map_err(err)?]).map_err(err)?;
        put_access(&tx,&name,&access,&salt,&hash)?;
        tx.execute("UPDATE accounts SET owner=? WHERE username=?",params![owner,name]).map_err(err)?;
        revoke(&tx,&name)?;tx.commit().map_err(err)
    }
    pub fn replace_group_grants(&self, group: GrantGroup, expected: &[String], folders: &[String]) -> Res<()> {
        if folders.len() > 64 || folders.iter().any(|p| p.len() > 32768) {
            return Err("Too many account folder grants".into());
        }
        let mut con = self.connect()?;
        let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let names = {
            let mut stmt = tx.prepare("SELECT username FROM accounts ORDER BY username").map_err(err)?;
            stmt.query_map([], |row| row.get::<_, String>(0)).map_err(err)?
                .collect::<Result<Vec<_>, _>>().map_err(err)?
        };
        let mut targets = Vec::new();
        for name in names {
            let user = read_user(&tx, &name)?.ok_or("Account disappeared")?;
            if group.includes(&user) {
                targets.push(user);
            }
        }
        if !targets.iter().map(|user| &user.username).eq(expected.iter()) {
            return Err("The accounts in this user type changed. Review and try again.".into());
        }
        let serialized = serde_json::to_string(folders).map_err(err)?;
        for user in targets {
            if user.folders != folders {
                tx.execute("UPDATE accounts SET folders = ? WHERE username = ?",
                    params![serialized, user.username]).map_err(err)?;
                // In-flight requests may already have resolved the previous grants.
                revoke(&tx, &user.username)?;
            }
        }
        tx.commit().map_err(err)
    }
    pub fn remove(&self,name:&str)->Res<()> {
        let name=username(name)?;let mut con=self.connect()?;let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let user=read_user(&tx,&name)?.ok_or("Account not found")?;
        if user.owner{return Err("Remove owner status before archiving this account".into())}
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM account_access WHERE parent=?)",[&name],|r|r.get::<_,bool>(0)).map_err(err)?{return Err("Convert linked accounts before archiving their entry".into())}
        let (salt,hash)=credentials(&tx,&name)?.ok_or("Account not found")?;
        put_access(&tx,&name,&Access{kind:"archived".into(),enabled:false,..Default::default()},&salt,&hash)?;
        revoke(&tx,&name)?;tx.commit().map_err(err)
    }
    pub fn delete_user(&self, name: &str) -> Res<()> {
        let name = username(name)?;
        let mut con = self.connect()?;
        let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let user = read_user(&tx, &name)?.ok_or("Account not found")?;
        if user.owner {
            return Err("Remove owner status and save changes before deleting this account".into());
        }
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM account_access WHERE parent=?)", [&name], |r| r.get::<_, bool>(0)).map_err(err)? {
            return Err("Delete or convert the linked personal accounts before deleting their shared entry".into());
        }
        revoke(&tx, &name)?;
        // Foreign keys remove this account's credentials/access and both session formats.
        tx.execute("DELETE FROM accounts WHERE username=?", [&name]).map_err(err)?;
        tx.commit().map_err(err)
    }
    pub fn convert(&self,name:&str,all:bool)->Res<()> {
        let name=username(name)?;let mut con=self.connect()?;let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let user=read_user(&tx,&name)?.ok_or("Account not found")?;
        let parent=if all {if user.access.kind!="entry"{return Err("Select a Multi user entry".into())}user.clone()}else{if user.access.kind!="member"{return Err("Select a linked personal account".into())}read_user(&tx,user.access.parent.as_deref().unwrap_or(""))?.ok_or("Entry not found")?};
        let names=if all{let mut stmt=tx.prepare("SELECT username FROM account_access WHERE parent=?").map_err(err)?;stmt.query_map([&name],|r|r.get::<_,String>(0)).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?}else{vec![name.clone()]};
        for n in names {let member=read_user(&tx,&n)?.ok_or("Account not found")?;let(salt,hash)=credentials(&tx,&n)?.ok_or("Credentials missing")?;put_access(&tx,&n,&Access{enabled:member.access.enabled&&parent.access.enabled,..Default::default()},&salt,&hash)?;tx.execute("UPDATE accounts SET folders=? WHERE username=?",params![serde_json::to_string(&parent.folders).map_err(err)?,n]).map_err(err)?;revoke(&tx,&n)?;}
        if all {let(salt,hash)=credentials(&tx,&name)?.ok_or("Credentials missing")?;put_access(&tx,&name,&Access{kind:"archived".into(),enabled:false,..Default::default()},&salt,&hash)?;revoke(&tx,&name)?;}
        tx.commit().map_err(err)
    }
    pub fn login(&self,name:&str,password:&str)->Res<Option<String>> {self.authenticate(name,password,None)}
    pub fn member_login(&self,entry_token:&str,name:&str,password:&str)->Res<Option<String>> {self.authenticate(name,password,Some(entry_token))}
    fn authenticate(&self,name:&str,password:&str,entry_token:Option<&str>)->Res<Option<String>> {
        let name=match username(name){Ok(n)=>n,Err(_)=>return Ok(None)};if password.chars().count()>128{return Ok(None)}
        let con=self.connect()?;let stored=credentials(&con,&name)?;
        let actual=verifier(password,stored.as_ref().map(|r|r.0.as_slice()).unwrap_or(&[0;16]))?;
        if !stored.as_ref().is_some_and(|r|bool::from(actual.as_slice().ct_eq(&r.1))){return Ok(None)}
        let mut con=self.connect()?;let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        if credentials(&tx,&name)?!=stored{return Ok(None)}
        let Some(user)=valid_user(&tx,&name)? else{return Ok(None)};
        match entry_token {
            Some(token)=>{let Some(entry)=self.session_in(&tx,token)? else{return Ok(None)};if entry.stage!="entry" || user.access.kind!="member" || user.access.parent.as_deref()!=Some(&entry.user.username){return Ok(None)}},
            None=>if user.access.kind=="member"{return Ok(None)},
        }
        let token=self.issue(&tx,&user)?;
        if let Some(previous)=entry_token{tx.execute("DELETE FROM auth_sessions WHERE digest=?",[self.digest(previous)]).map_err(err)?;}
        tx.commit().map_err(err)?;self.notify_authenticated();Ok(Some(token))
    }
    fn issue(&self,con:&Connection,user:&User)->Res<String>{let token=token()?;let stage=if user.access.kind=="entry"{"entry"}else{"authenticated"};con.execute("DELETE FROM auth_sessions WHERE expires<=?",[now()]).map_err(err)?;con.execute("INSERT INTO auth_sessions VALUES (?,?,?,?,?)",params![self.digest(&token),user.username,crate::server_accounts::token()?,now()+if stage=="entry"{600}else{43200},stage]).map_err(err)?;Ok(token)}
    fn session_in(&self,con:&Connection,token:&str)->Res<Option<Session>> {
        if token.len()!=43 || !token.bytes().all(|c|c.is_ascii_alphanumeric()||b"_-".contains(&c)){return Ok(None)}
        let row=con.query_row("SELECT username,csrf,stage FROM auth_sessions WHERE digest=? AND expires>?",params![self.digest(token),now()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional().map_err(err)?;
        let row=if row.is_none(){con.query_row("SELECT username,csrf,'authenticated' FROM sessions WHERE digest=? AND expires>?",params![self.digest(token),now()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional().map_err(err)?.filter(|(name,_,_)|read_user(con,name).ok().flatten().is_some_and(|u|u.access.kind=="regular"&&u.access.enabled))}else{row};
        let Some((name,csrf,stage))=row else{return Ok(None)};let Some(user)=valid_user(con,&name)? else{return Ok(None)};
        if (stage=="entry")!=(user.access.kind=="entry"){return Ok(None)}
        Ok(Some(Session{user,csrf,stage}))
    }
    pub fn session(&self,token:&str)->Res<Option<Session>>{self.session_in(&self.connect()?,token)}
    pub fn logout(&self,token:&str)->Res<()>{let con=self.connect()?;for table in ["sessions","auth_sessions"]{con.execute(&format!("DELETE FROM {table} WHERE digest=?"),[self.digest(token)]).map_err(err)?;}Ok(())}
    pub fn signup_attempt(&self,entry:&str,address:&str)->Res<()> {
        let mut con=self.connect()?;let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;let time=now();tx.execute("DELETE FROM auth_attempts WHERE started<=?",[time-3600]).map_err(err)?;
        let mut denied=false;
        for(key,max)in[(format!("signup-ip:{address}"),5),(format!("signup-entry:{entry}"),60)] {let key=hash(key.as_bytes());let count:i64=tx.query_row("SELECT COALESCE((SELECT count FROM auth_attempts WHERE key=?),0)",[&key],|r|r.get(0)).map_err(err)?;if count>=max{denied=true;}else{tx.execute("INSERT INTO auth_attempts VALUES (?,?,1) ON CONFLICT(key) DO UPDATE SET count=count+1",params![key,time]).map_err(err)?;}}
        tx.commit().map_err(err)?;if denied{Err("Registration limit reached. Try again in an hour or contact the host.".into())}else{Ok(())}
    }
    pub fn register(&self,entry_token:&str,name:&str,password:&str)->Res<String> {
        let name=username(name)?;if !(15..=128).contains(&password.chars().count()){return Err("Choose a password between 15 and 128 characters".into())}
        let salt=random::<16>()?;let hash=verifier(password,&salt)?;
        let mut con=self.connect()?;let tx=con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let entry=self.session_in(&tx,entry_token)?.filter(|s|s.stage=="entry").ok_or("Sign in to the shared entry account again")?;
        if !entry.user.access.registration_open{return Err("Registration is closed. Sign in to your existing personal account or contact the host.".into())}
        let count:u32=tx.query_row("SELECT COUNT(*) FROM account_access WHERE parent=?",[&entry.user.username],|r|r.get(0)).map_err(err)?;
        if count>=entry.user.access.member_limit{return Err("This entry has reached its account limit. Contact the host.".into())}
        if read_user(&tx,&name)?.is_some(){return Err("That username is already taken. Choose a new personal username, or sign in to your existing account.".into())}
        tx.execute("INSERT INTO accounts VALUES (?,X'',X'',0,'[]')",[&name]).map_err(err)?;
        put_access(&tx,&name,&Access{kind:"member".into(),parent:Some(entry.user.username),..Default::default()},&salt,&hash)?;
        let user=read_user(&tx,&name)?.ok_or("Account not found")?;let token=self.issue(&tx,&user)?;
        tx.execute("DELETE FROM auth_sessions WHERE digest=?",[self.digest(entry_token)]).map_err(err)?;
        tx.commit().map_err(err)?;self.notify_authenticated();Ok(token)
    }
}
