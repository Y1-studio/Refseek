CREATE TABLE IF NOT EXISTS account_access (
 username TEXT PRIMARY KEY REFERENCES accounts(username) ON DELETE CASCADE,
 kind TEXT NOT NULL CHECK(kind IN ('regular','entry','member','archived')),
 parent TEXT REFERENCES accounts(username) ON DELETE RESTRICT,
 enabled INTEGER NOT NULL DEFAULT 1,
 registration_open INTEGER NOT NULL DEFAULT 1,
 member_limit INTEGER NOT NULL DEFAULT 500 CHECK(member_limit BETWEEN 1 AND 100000),
 salt BLOB NOT NULL, verifier BLOB NOT NULL,
 CHECK((kind='member' AND parent IS NOT NULL) OR (kind!='member' AND parent IS NULL))
);
CREATE TABLE IF NOT EXISTS auth_sessions (
 digest BLOB PRIMARY KEY, username TEXT NOT NULL REFERENCES accounts(username) ON DELETE CASCADE,
 csrf TEXT NOT NULL, expires INTEGER NOT NULL, stage TEXT NOT NULL CHECK(stage IN ('entry','authenticated'))
);
CREATE TABLE IF NOT EXISTS auth_attempts (key TEXT PRIMARY KEY, started INTEGER NOT NULL, count INTEGER NOT NULL);
CREATE TRIGGER IF NOT EXISTS protect_multi_credentials BEFORE UPDATE OF verifier,owner ON accounts
 WHEN EXISTS(SELECT 1 FROM account_access m WHERE m.username=OLD.username AND (m.kind!='regular' OR m.enabled=0))
 AND (length(NEW.verifier)!=0 OR NEW.owner!=0)
 BEGIN SELECT RAISE(ABORT,'Manage this account with the updated Multi user account manager'); END;
