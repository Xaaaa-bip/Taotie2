use std::path::Path;
use std::str::FromStr;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};

use ws_core::crypto::SecretBox;
use ws_core::model::{
    ChunkConfig, ProxyConfig, RuntimeKind, ServerMode, ShellAuth, ShellProfile, TextEncoding,
    Timeouts,
};
use ws_core::{Result, WsError};

fn map_err(e: rusqlite::Error) -> WsError {
    WsError::Storage(e.to_string())
}

pub const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS shells (
    id                TEXT PRIMARY KEY,
    url               TEXT NOT NULL,
    runtime           TEXT NOT NULL,
    server_mode       TEXT NOT NULL DEFAULT 'mini',
    payload           TEXT NOT NULL,
    cryption          TEXT NOT NULL,
    encoding          TEXT NOT NULL DEFAULT 'auto',
    auth_enc          BLOB NOT NULL,
    headers_json      TEXT NOT NULL DEFAULT '[]',
    req_left          TEXT NOT NULL DEFAULT '',
    req_right         TEXT NOT NULL DEFAULT '',
    c2_profile        TEXT NOT NULL DEFAULT '',
    proxy_json        TEXT NOT NULL DEFAULT '{}',
    timeouts_json     TEXT NOT NULL DEFAULT '{}',
    chunk_json        TEXT NOT NULL DEFAULT '{}',
    remark            TEXT NOT NULL DEFAULT '',
    note              TEXT NOT NULL DEFAULT '',
    extras_json       TEXT NOT NULL DEFAULT 'null',
    err_retry_num     INTEGER NOT NULL DEFAULT 0,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS shell_env (
    shell_id TEXT NOT NULL,
    key      TEXT NOT NULL,
    value    TEXT,
    PRIMARY KEY (shell_id, key)
);

CREATE TABLE IF NOT EXISTS shell_groups (
    group_id TEXT PRIMARY KEY,
    name     TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS database_configs (
    id TEXT PRIMARY KEY,
    shell_id TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    db_type TEXT NOT NULL,
    access_mode TEXT NOT NULL DEFAULT 'native',
    host TEXT DEFAULT '', port INTEGER DEFAULT 0,
    username TEXT DEFAULT '', password_enc BLOB DEFAULT X'',
    driver TEXT DEFAULT '', connection_mode TEXT DEFAULT 'auto',
    connection_string TEXT DEFAULT '', service_name TEXT DEFAULT '',
    oracle_connect_mode TEXT DEFAULT 'service_name', file_path TEXT DEFAULT '',
    datasource_source_type TEXT DEFAULT '', datasource_source_name TEXT DEFAULT '',
    datasource_type_name TEXT DEFAULT '', datasource_id TEXT DEFAULT '',
    datasource_locator_kind TEXT DEFAULT '', datasource_locator_value TEXT DEFAULT '',
    datasource_context_path TEXT DEFAULT '', datasource_host_name TEXT DEFAULT '',
    created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS c2_profiles (
    name       TEXT PRIMARY KEY,
    body       TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS plugins_state (
    plugin_id   TEXT PRIMARY KEY,
    enabled     INTEGER NOT NULL DEFAULT 1,
    config_json TEXT NOT NULL DEFAULT '{}',
    updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS web_users (
    username      TEXT PRIMARY KEY,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL DEFAULT 'operator',
    enabled       INTEGER NOT NULL DEFAULT 1,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_log (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    ts            TEXT NOT NULL,
    actor         TEXT NOT NULL,
    shell_id      TEXT,
    action        TEXT NOT NULL,
    params_digest TEXT,
    result_status TEXT NOT NULL,
    detail        TEXT
);

CREATE TABLE IF NOT EXISTS tasks (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    shell_id    TEXT,
    status      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    finished_at TEXT,
    summary     TEXT
);
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebUserRecord {
    pub username: String,
    pub password_hash: String,
    pub role: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AuditEntry {
    pub id: i64,
    pub ts: String,
    pub actor: String,
    pub shell_id: Option<String>,
    pub action: String,
    pub params_digest: Option<String>,
    pub result_status: String,
    pub detail: Option<String>,
}

pub struct Storage {
    conn: Connection,
}

impl Storage {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path).map_err(map_err)?;
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        let s = Self { conn };
        s.migrate()?;
        Ok(s)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().map_err(map_err)?;
        let s = Self { conn };
        s.migrate()?;
        Ok(s)
    }

    fn migrate(&self) -> Result<()> {
        self.conn
            .pragma_update(None, "journal_mode", "WAL")
            .or_else(|_| Ok::<_, rusqlite::Error>(()))
            .map_err(map_err)?;
        self.conn
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(map_err)?;
        self.conn.execute_batch(SCHEMA).map_err(map_err)?;
        // schema v1 upgrade: add err_retry_num to pre-existing shells tables.
        let _ = self.conn.execute(
            "ALTER TABLE shells ADD COLUMN err_retry_num INTEGER NOT NULL DEFAULT 0",
            [],
        );
        self.conn
            .pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(map_err)?;
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64> {
        self.conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(map_err)
    }

    // ------------------------------------------------------------------
    // shells
    // ------------------------------------------------------------------

    pub fn save_shell(&self, profile: &ShellProfile, vault: &SecretBox) -> Result<()> {
        profile.validate()?;
        let auth_enc = vault.seal_json(&profile.auth, profile.id.as_bytes())?;
        let headers_json = serde_json::to_string(&profile.headers)?;
        let proxy_json = serde_json::to_string(&profile.proxy)?;
        let timeouts_json = serde_json::to_string(&profile.timeouts)?;
        let chunk_json = serde_json::to_string(&profile.chunk)?;
        let extras_json = serde_json::to_string(&profile.extras)?;
        let now = Utc::now().to_rfc3339();
        self.conn
            .execute(
                r#"
                INSERT INTO shells (
                    id, url, runtime, server_mode, payload, cryption, encoding, auth_enc,
                    headers_json, req_left, req_right, c2_profile, proxy_json, timeouts_json,
                    chunk_json, remark, note, extras_json, err_retry_num, created_at, updated_at
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?20)
                ON CONFLICT(id) DO UPDATE SET
                    url=excluded.url, runtime=excluded.runtime, server_mode=excluded.server_mode,
                    payload=excluded.payload, cryption=excluded.cryption, encoding=excluded.encoding,
                    auth_enc=excluded.auth_enc, headers_json=excluded.headers_json,
                    req_left=excluded.req_left, req_right=excluded.req_right, c2_profile=excluded.c2_profile,
                    proxy_json=excluded.proxy_json, timeouts_json=excluded.timeouts_json,
                    chunk_json=excluded.chunk_json, remark=excluded.remark, note=excluded.note,
                    extras_json=excluded.extras_json, err_retry_num=excluded.err_retry_num,
                    updated_at=excluded.updated_at
                "#,
                params![
                    profile.id,
                    profile.url,
                    profile.runtime.as_str(),
                    profile.server_mode.as_str(),
                    profile.payload,
                    profile.cryption,
                    profile.encoding.as_str(),
                    auth_enc,
                    headers_json,
                    profile.req_left,
                    profile.req_right,
                    profile.c2_profile,
                    proxy_json,
                    timeouts_json,
                    chunk_json,
                    profile.remark,
                    profile.note,
                    extras_json,
                    profile.err_retry_num,
                    now,
                ],
            )
            .map_err(map_err)?;
        Ok(())
    }

    fn row_to_profile(row: &Row<'_>, vault: &SecretBox) -> Result<ShellProfile> {
        let id: String = row.get(0).map_err(map_err)?;
        let url: String = row.get(1).map_err(map_err)?;
        let runtime_s: String = row.get(2).map_err(map_err)?;
        let mode_s: String = row.get(3).map_err(map_err)?;
        let payload: String = row.get(4).map_err(map_err)?;
        let cryption: String = row.get(5).map_err(map_err)?;
        let encoding_s: String = row.get(6).map_err(map_err)?;
        let auth_enc: Vec<u8> = row.get(7).map_err(map_err)?;
        let headers_json: String = row.get(8).map_err(map_err)?;
        let req_left: String = row.get(9).map_err(map_err)?;
        let req_right: String = row.get(10).map_err(map_err)?;
        let c2_profile: String = row.get(11).map_err(map_err)?;
        let proxy_json: String = row.get(12).map_err(map_err)?;
        let timeouts_json: String = row.get(13).map_err(map_err)?;
        let chunk_json: String = row.get(14).map_err(map_err)?;
        let remark: String = row.get(15).map_err(map_err)?;
        let note: String = row.get(16).map_err(map_err)?;
        let extras_json: String = row.get(17).map_err(map_err)?;
        let err_retry_num: i64 = row.get(18).map_err(map_err)?;

        let auth: ShellAuth = vault
            .open_json(&auth_enc, id.as_bytes())
            .map_err(|e| WsError::Storage(format!("cannot decrypt auth for {id}: {e}")))?;

        Ok(ShellProfile {
            id,
            url,
            runtime: RuntimeKind::from_str(&runtime_s)?,
            server_mode: ServerMode::from_str(&mode_s).unwrap_or_default(),
            payload,
            cryption,
            encoding: TextEncoding::from_str(&encoding_s).unwrap_or_default(),
            auth,
            headers: serde_json::from_str(&headers_json)?,
            req_left,
            req_right,
            c2_profile,
            proxy: serde_json::from_str(&proxy_json).unwrap_or_else(|_| ProxyConfig::default()),
            timeouts: serde_json::from_str(&timeouts_json).unwrap_or_else(|_| Timeouts::default()),
            chunk: serde_json::from_str(&chunk_json).unwrap_or_else(|_| ChunkConfig::default()),
            err_retry_num: err_retry_num.clamp(0, 3000) as u32,
            remark,
            note,
            env: Default::default(),
            extras: serde_json::from_str(&extras_json).unwrap_or(serde_json::Value::Null),
        })
    }

    const SHELL_COLUMNS: &'static str = "id,url,runtime,server_mode,payload,cryption,encoding,auth_enc,headers_json,req_left,req_right,c2_profile,proxy_json,timeouts_json,chunk_json,remark,note,extras_json,err_retry_num";

    pub fn get_shell(&self, id: &str, vault: &SecretBox) -> Result<Option<ShellProfile>> {
        let sql = format!("SELECT {} FROM shells WHERE id = ?1", Self::SHELL_COLUMNS);
        let row = self
            .conn
            .query_row(&sql, params![id], |r| Ok(Self::row_to_profile(r, vault)))
            .optional()
            .map_err(map_err)?;
        let mut profile = match row {
            Some(Ok(p)) => p,
            Some(Err(e)) => return Err(e),
            None => return Ok(None),
        };
        profile.env = self.get_shell_env(id)?;
        Ok(Some(profile))
    }

    pub fn list_shells(&self, vault: &SecretBox) -> Result<Vec<ShellProfile>> {
        let sql = format!(
            "SELECT {} FROM shells ORDER BY updated_at DESC",
            Self::SHELL_COLUMNS
        );
        let mut stmt = self.conn.prepare(&sql).map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| Ok(Self::row_to_profile(r, vault)))
            .map_err(map_err)?;
        let mut out = Vec::new();
        for r in rows {
            let mut p = r.map_err(map_err)??;
            p.env = self.get_shell_env(&p.id)?;
            out.push(p);
        }
        Ok(out)
    }

    pub fn delete_shell(&self, id: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM shells WHERE id = ?1", params![id])
            .map_err(map_err)?;
        self.conn
            .execute("DELETE FROM shell_env WHERE shell_id = ?1", params![id])
            .map_err(map_err)?;
        Ok(n > 0)
    }

    // ------------------------------------------------------------------
    // shell_env
    // ------------------------------------------------------------------

    pub fn set_shell_env(&self, shell_id: &str, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO shell_env(shell_id,key,value) VALUES (?1,?2,?3) \
                 ON CONFLICT(shell_id,key) DO UPDATE SET value=excluded.value",
                params![shell_id, key, value],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn get_shell_env(
        &self,
        shell_id: &str,
    ) -> Result<std::collections::BTreeMap<String, String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM shell_env WHERE shell_id = ?1")
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![shell_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                ))
            })
            .map_err(map_err)?;
        let mut out = std::collections::BTreeMap::new();
        for r in rows {
            let (k, v) = r.map_err(map_err)?;
            out.insert(k, v);
        }
        Ok(out)
    }

    // ------------------------------------------------------------------
    // settings
    // ------------------------------------------------------------------

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO settings(key,value) VALUES (?1,?2) \
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)
    }

    // ------------------------------------------------------------------
    // c2_profiles
    // ------------------------------------------------------------------

    pub fn save_c2_profile(&self, name: &str, body: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT INTO c2_profiles(name,body,updated_at) VALUES (?1,?2,?3) \
                 ON CONFLICT(name) DO UPDATE SET body=excluded.body, updated_at=excluded.updated_at",
                params![name, body, now],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn get_c2_profile(&self, name: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT body FROM c2_profiles WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)
    }

    // ------------------------------------------------------------------
    // web users
    // ------------------------------------------------------------------

    pub fn upsert_web_user(
        &self,
        username: &str,
        password_hash: &str,
        role: &str,
        enabled: bool,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT INTO web_users(username,password_hash,role,enabled,created_at,updated_at)                  VALUES (?1,?2,?3,?4,?5,?5)                  ON CONFLICT(username) DO UPDATE SET password_hash=excluded.password_hash,                  role=excluded.role, enabled=excluded.enabled, updated_at=excluded.updated_at",
                params![username, password_hash, role, if enabled { 1 } else { 0 }, now],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn get_web_user(&self, username: &str) -> Result<Option<WebUserRecord>> {
        self.conn
            .query_row(
                "SELECT username, password_hash, role, enabled FROM web_users WHERE username = ?1",
                params![username],
                |r| {
                    Ok(WebUserRecord {
                        username: r.get(0)?,
                        password_hash: r.get(1)?,
                        role: r.get(2)?,
                        enabled: r.get::<_, i64>(3)? != 0,
                    })
                },
            )
            .optional()
            .map_err(map_err)
    }

    pub fn list_web_users(&self) -> Result<Vec<WebUserRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT username, password_hash, role, enabled FROM web_users ORDER BY username",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(WebUserRecord {
                    username: r.get(0)?,
                    password_hash: r.get(1)?,
                    role: r.get(2)?,
                    enabled: r.get::<_, i64>(3)? != 0,
                })
            })
            .map_err(map_err)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(map_err)?);
        }
        Ok(out)
    }

    pub fn update_web_user_password(&self, username: &str, password_hash: &str) -> Result<bool> {
        let now = Utc::now().to_rfc3339();
        let n = self
            .conn
            .execute(
                "UPDATE web_users SET password_hash = ?2, updated_at = ?3 WHERE username = ?1",
                params![username, password_hash, now],
            )
            .map_err(map_err)?;
        Ok(n > 0)
    }

    pub fn list_c2_profiles(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM c2_profiles ORDER BY name")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(map_err)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(map_err)?);
        }
        Ok(out)
    }

    pub fn delete_c2_profile(&self, name: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM c2_profiles WHERE name = ?1", params![name])
            .map_err(map_err)?;
        Ok(n > 0)
    }

    // ------------------------------------------------------------------
    // audit
    // ------------------------------------------------------------------

    pub fn write_audit(
        &self,
        actor: &str,
        shell_id: Option<&str>,
        action: &str,
        params_digest: Option<&str>,
        status: &str,
        detail: Option<&str>,
    ) -> Result<i64> {
        let ts = Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT INTO audit_log(ts,actor,shell_id,action,params_digest,result_status,detail) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![ts, actor, shell_id, action, params_digest, status, detail],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_audit(&self, limit: usize) -> Result<Vec<AuditEntry>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, ts, actor, shell_id, action, params_digest, result_status, detail \
                 FROM audit_log ORDER BY id DESC LIMIT ?1",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(AuditEntry {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    actor: r.get(2)?,
                    shell_id: r.get(3)?,
                    action: r.get(4)?,
                    params_digest: r.get(5)?,
                    result_status: r.get(6)?,
                    detail: r.get(7)?,
                })
            })
            .map_err(map_err)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(map_err)?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> SecretBox {
        SecretBox::from_machine_code("test-machine").unwrap()
    }

    fn profile(id: &str) -> ShellProfile {
        ShellProfile {
            id: id.to_string(),
            url: "https://example.test/index.jsp".into(),
            cryption: "xor_png".into(),
            auth: ShellAuth {
                password: "p@ss".into(),
                secret_key: "0123456789abcdef".into(),
                runtime_key: String::new(),
            },
            headers: vec![("X-Test".into(), "1".into())],
            req_left: "a=".into(),
            ..Default::default()
        }
    }

    #[test]
    fn shell_crud_roundtrip() {
        let s = Storage::open_in_memory().unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
        let v = vault();
        let mut p = profile("s1");
        p.err_retry_num = 7;
        s.save_shell(&p, &v).unwrap();
        s.set_shell_env("s1", "bigFileRetry", "3").unwrap();

        let got = s.get_shell("s1", &v).unwrap().unwrap();
        assert_eq!(got.url, p.url);
        assert_eq!(got.auth.password, "p@ss");
        assert_eq!(got.auth.secret_key, "0123456789abcdef");
        assert_eq!(got.req_left, "a=");
        assert_eq!(got.err_retry_num, 7);
        assert_eq!(got.env.get("bigFileRetry").map(String::as_str), Some("3"));

        // Wrong vault must fail to decrypt.
        let other = SecretBox::from_machine_code("other-machine").unwrap();
        assert!(s.get_shell("s1", &other).is_err());

        // Update keeps one row.
        let mut p2 = p.clone();
        p2.remark = "updated".into();
        s.save_shell(&p2, &v).unwrap();
        let list = s.list_shells(&v).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].remark, "updated");

        assert!(s.delete_shell("s1").unwrap());
        assert!(s.get_shell("s1", &v).unwrap().is_none());
        assert!(s.get_shell_env("s1").unwrap().is_empty());
    }

    #[test]
    fn settings_and_c2_profiles() {
        let s = Storage::open_in_memory().unwrap();
        assert!(s.get_setting("k").unwrap().is_none());
        s.set_setting("k", "v1").unwrap();
        s.set_setting("k", "v2").unwrap();
        assert_eq!(s.get_setting("k").unwrap().as_deref(), Some("v2"));

        s.save_c2_profile("pngC2", "name: pngC2").unwrap();
        assert_eq!(
            s.get_c2_profile("pngC2").unwrap().as_deref(),
            Some("name: pngC2")
        );
    }

    #[test]
    fn audit_log_appends() {
        let s = Storage::open_in_memory().unwrap();
        s.write_audit(
            "tester",
            Some("s1"),
            "shell.exec",
            Some("deadbeef"),
            "ok",
            None,
        )
        .unwrap();
        s.write_audit("tester", None, "shell.list", None, "ok", Some("n=1"))
            .unwrap();
        let rows = s.list_audit(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].action, "shell.list");
        assert_eq!(rows[1].shell_id.as_deref(), Some("s1"));
    }
}
