//! Database-shell transports (currently SQL Server).
//!
//! A database shell uses the database connection itself as the payload channel:
//! the client registers the ws-next .NET runtime assemblies inside SQL Server and
//! invokes a CLR scalar function that dispatches WSNP v1 JSON requests inside the
//! SQL Server CLR host.

use std::collections::HashSet;
use std::io::Read;
use std::time::Duration;

use async_trait::async_trait;
use flate2::read::GzDecoder;
use tiberius::{AuthMethod, Client, Config};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use ws_core::model::ShellProfile;
use ws_core::{Result, WsError};
use ws_transport::{RawRequest, RawResponse, RequestChannel};

const CLR_ASSEMBLY: &[u8] = include_bytes!("../../../assets/runtime/dbshell/mssql_clr.dll");
const CLR_ALIAS: &str = "WSN_DB_CLR";
const SQL_FN_NAME: &str = "WSN_DB_CALL";
const ENVELOPE_MAGIC: &[u8; 4] = b"WDB1";
const ALIAS_PREFIX: &str = "WSN_DB_";

type SqlClient = Client<Compat<TcpStream>>;
type FrameModules = Vec<(String, Vec<u8>)>;

#[derive(Debug, Clone)]
struct SqlConnInfo {
    host: String,
    port: Option<u16>,
    instance: Option<String>,
    database: Option<String>,
    username: String,
    password: String,
}

struct SqlServerState {
    client: SqlClient,
    /// Runtime module assembly logical names registered in this database/session.
    registered_modules: HashSet<String>,
    /// Module names sent in every envelope so CLR AppDomain reloads can re-attach them.
    attached_names: Vec<String>,
    /// Assemblies already known to exist in `sys.assemblies` (SQL alias).
    known_aliases: HashSet<String>,
}

pub struct SqlServerDbChannel {
    info: SqlConnInfo,
    magic: [u8; 4],
    state: Mutex<Option<SqlServerState>>,
}

pub fn is_sqlserver_database_url(url: &str) -> bool {
    url.trim()
        .to_ascii_lowercase()
        .starts_with("jdbc:sqlserver:")
}

fn err(e: impl std::fmt::Display) -> WsError {
    WsError::Transport(format!("sqlserver database shell: {e}"))
}

fn gunzip(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(data).read_to_end(&mut out)?;
    Ok(out)
}

fn sql_ident(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

fn sql_literal(value: &str) -> String {
    format!("N'{}'", value.replace('\'', "''"))
}

fn logical_assembly_name(id: &str) -> String {
    match id {
        "core" => "relay_core".to_string(),
        "common" => "relay_common".to_string(),
        other => format!("relay_{other}"),
    }
}

fn sql_assembly_alias(logical: &str) -> String {
    format!("{ALIAS_PREFIX}{logical}")
}

fn parse_sqlserver_url(
    url: &str,
    fallback_username: &str,
    fallback_password: &str,
) -> Result<SqlConnInfo> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let prefix = "jdbc:sqlserver://";
    if !lower.starts_with(prefix) {
        return Err(WsError::Validation(format!(
            "invalid sql server database shell url: {trimmed}"
        )));
    }
    let rest = &trimmed[prefix.len()..];
    let (addr_part, params_part) = match rest.split_once(';') {
        Some((a, p)) => (a.trim(), p),
        None => (rest.trim(), ""),
    };
    if addr_part.is_empty() {
        return Err(WsError::Validation(
            "sql server database shell url has no host".into(),
        ));
    }
    let (host_port, instance) = match addr_part.split_once('\\') {
        Some((h, inst)) => (
            h.trim(),
            Some(inst.trim().to_string()).filter(|s| !s.is_empty()),
        ),
        None => (addr_part, None),
    };
    let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
        if let Ok(port) = p.trim().parse::<u16>() {
            (h.trim().to_string(), Some(port))
        } else {
            (host_port.trim().to_string(), None)
        }
    } else {
        (host_port.trim().to_string(), None)
    };
    if host.is_empty() {
        return Err(WsError::Validation(
            "sql server database shell url has no host".into(),
        ));
    }
    let mut info = SqlConnInfo {
        host,
        port,
        instance,
        database: None,
        username: fallback_username.trim().to_string(),
        password: fallback_password.to_string(),
    };
    for part in params_part.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match key.as_str() {
            "databasename" | "database" => info.database = Some(val.to_string()),
            "user" | "username" | "userid" | "uid" => info.username = val.to_string(),
            "password" | "pwd" => info.password = val.to_string(),
            "port" => {
                if let Ok(p) = val.parse::<u16>() {
                    info.port = Some(p);
                }
            }
            "instancename" | "instance" => info.instance = Some(val.to_string()),
            "servername" | "server" => {
                let (h, p) = match val.split_once('\\') {
                    Some((h, inst)) => {
                        info.instance = Some(inst.trim().to_string());
                        (h.trim(), None)
                    }
                    None => (val, None),
                };
                if let Some((hh, pp)) = h.rsplit_once(':') {
                    if let Ok(port) = pp.parse::<u16>() {
                        info.host = hh.to_string();
                        info.port = Some(port);
                    } else {
                        info.host = h.to_string();
                        info.port = p;
                    }
                } else {
                    info.host = h.to_string();
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

impl SqlServerDbChannel {
    pub fn new(profile: &ShellProfile) -> Result<Self> {
        let info = parse_sqlserver_url(
            &profile.url,
            &profile.auth.password,
            &profile.auth.secret_key,
        )?;
        let magic = ws_traffic::payload_frame_magic(&profile.auth.password);
        Ok(Self {
            info,
            magic,
            state: Mutex::new(None),
        })
    }

    async fn ensure_state<'a>(
        &'a self,
        guard: &'a mut Option<SqlServerState>,
    ) -> Result<&'a mut SqlServerState> {
        if guard.is_none() {
            let mut info = self.info.clone();
            if info.username.is_empty() {
                return Err(WsError::Validation(
                    "sql server database shell username is empty".into(),
                ));
            }
            if info.password.is_empty() {
                return Err(WsError::Validation(
                    "sql server database shell password is empty".into(),
                ));
            }
            let mut client = connect_sqlserver(&info).await?;
            setup_sqlserver(&mut client, &info).await?;
            // Keep the effective database name in sync with the connected database.
            if info.database.is_none() {
                info.database = query_string(&mut client, "SELECT DB_NAME()").await.ok();
            }
            *guard = Some(SqlServerState {
                client,
                registered_modules: HashSet::new(),
                attached_names: Vec::new(),
                known_aliases: HashSet::new(),
            });
        }
        Ok(guard.as_mut().expect("sql server state initialized"))
    }

    /// Parse a DotnetWsDriver bootstrap frame. Returns module assemblies that need
    /// registration plus the trailing JSON payload.
    fn split_frame(&self, body: &[u8]) -> Result<(FrameModules, Vec<u8>)> {
        if body.len() < 8 || body[..4] != self.magic[..] {
            return Ok((Vec::new(), body.to_vec()));
        }
        let count = read_u32(body, 4)? as usize;
        if count == 0 || count > 64 {
            return Ok((Vec::new(), body.to_vec()));
        }
        let mut offset = 8usize;
        let mut modules: Vec<(String, Vec<u8>)> = Vec::new();
        for _ in 0..count {
            if offset + 4 > body.len() {
                return Err(err("truncated dotnet frame name length"));
            }
            let name_len = read_u32(body, offset)? as usize;
            offset += 4;
            if offset + name_len + 4 > body.len() {
                return Err(err("truncated dotnet frame entry"));
            }
            offset += name_len;
            let code_len = read_u32(body, offset)? as usize;
            offset += 4;
            if offset + code_len > body.len() {
                return Err(err("truncated dotnet frame code bytes"));
            }
            let gz = &body[offset..offset + code_len];
            offset += code_len;
            let id = crate::dotnet::framework_artifact_id_from_gz(gz)
                .ok_or_else(|| err("unknown .NET runtime artifact in frame"))?;
            if id == "core" || id == "common" {
                continue;
            }
            let logical = logical_assembly_name(id);
            modules.push((logical, gz.to_vec()));
        }
        if offset + 2 > body.len() {
            return Err(err("dotnet frame has no JSON payload"));
        }
        Ok((modules, body[offset..].to_vec()))
    }

    async fn send_inner(&self, body: &[u8]) -> Result<Vec<u8>> {
        let mut guard = self.state.lock().await;
        let state = self.ensure_state(&mut guard).await?;
        let (modules, payload) = self.split_frame(body)?;
        for (logical, gz) in modules {
            if state.registered_modules.contains(&logical) {
                if !state.attached_names.contains(&logical) {
                    state.attached_names.push(logical.clone());
                }
                continue;
            }
            let raw = gunzip(&gz)?;
            let alias = sql_assembly_alias(&logical);
            if state.known_aliases.contains(&alias) {
                state.registered_modules.insert(logical.clone());
                state.attached_names.push(logical.clone());
                continue;
            }
            ensure_assembly(&mut state.client, &alias, &raw).await?;
            state.known_aliases.insert(alias);
            state.registered_modules.insert(logical.clone());
            state.attached_names.push(logical.clone());
        }
        let mut envelope = Vec::with_capacity(
            8 + state
                .attached_names
                .iter()
                .map(|n| n.len() + 4)
                .sum::<usize>()
                + payload.len(),
        );
        envelope.extend_from_slice(ENVELOPE_MAGIC);
        envelope.extend_from_slice(&(state.attached_names.len() as u32).to_be_bytes());
        for name in &state.attached_names {
            let b = name.as_bytes();
            envelope.extend_from_slice(&(b.len() as u32).to_be_bytes());
            envelope.extend_from_slice(b);
        }
        envelope.extend_from_slice(&payload);

        call_clr(&mut state.client, &envelope).await
    }
}

#[async_trait]
impl RequestChannel for SqlServerDbChannel {
    async fn send(&self, request: RawRequest) -> Result<RawResponse> {
        let body = self.send_inner(&request.body).await?;
        Ok(RawResponse {
            status: 200,
            headers: Vec::new(),
            body,
            cookies: Vec::new(),
        })
    }
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32> {
    if offset + 4 > data.len() {
        return Err(err("truncated frame"));
    }
    Ok(u32::from_be_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ]))
}

fn build_config(info: &SqlConnInfo) -> Result<Config> {
    let mut config = Config::new();
    config.host(&info.host);
    if let Some(port) = info.port {
        config.port(port);
    } else if let Some(inst) = &info.instance {
        config.instance_name(inst);
    }
    if let Some(db) = info.database.as_deref().filter(|s| !s.trim().is_empty()) {
        config.database(db.trim());
    }
    config.authentication(AuthMethod::sql_server(&info.username, &info.password));
    config.trust_cert();
    Ok(config)
}

async fn connect_sqlserver(info: &SqlConnInfo) -> Result<SqlClient> {
    let config = build_config(info)?;
    let fut = async move {
        let tcp = if info.port.is_none() && info.instance.is_some() {
            #[cfg(windows)]
            {
                use tiberius::SqlBrowser;
                TcpStream::connect_named(&config).await.map_err(err)?
            }
            #[cfg(not(windows))]
            {
                return Err(WsError::Transport(
                    "sqlserver named instance requires Windows SQL Browser support; specify port"
                        .to_string(),
                ));
            }
        } else {
            TcpStream::connect(config.get_addr()).await.map_err(err)?
        };
        tcp.set_nodelay(true).map_err(err)?;
        Client::connect(config, tcp.compat_write())
            .await
            .map_err(err)
    };
    tokio::time::timeout(Duration::from_secs(15), fut)
        .await
        .map_err(|_| err("connect timed out"))?
}

async fn exec_batch(client: &mut SqlClient, sql: &str) -> Result<()> {
    let stream = client.simple_query(sql).await.map_err(err)?;
    stream.into_results().await.map_err(err)?;
    Ok(())
}

async fn query_i64(client: &mut SqlClient, sql: &str) -> Result<i64> {
    let stream = client.simple_query(sql).await.map_err(err)?;
    let rows = stream.into_first_result().await.map_err(err)?;
    let value = rows
        .first()
        .and_then(|row| row.get::<i32, _>(0))
        .unwrap_or(0);
    Ok(i64::from(value))
}

async fn query_string(client: &mut SqlClient, sql: &str) -> Result<String> {
    let stream = client.simple_query(sql).await.map_err(err)?;
    let rows = stream.into_first_result().await.map_err(err)?;
    Ok(rows
        .first()
        .and_then(|row| row.get::<&str, _>(0))
        .unwrap_or("")
        .to_string())
}

async fn registered_assembly_bytes(client: &mut SqlClient, alias: &str) -> Result<Option<Vec<u8>>> {
    let sql = format!(
        "SELECT af.content FROM sys.assemblies a JOIN sys.assembly_files af ON af.assembly_id = a.assembly_id WHERE a.name = {} AND af.file_id = 1",
        sql_literal(alias)
    );
    let stream = client.simple_query(sql).await.map_err(err)?;
    let rows = stream.into_first_result().await.map_err(err)?;
    Ok(rows
        .first()
        .and_then(|row| row.get::<&[u8], _>(0))
        .map(|b| b.to_vec()))
}

async fn ensure_assembly(client: &mut SqlClient, alias: &str, dll: &[u8]) -> Result<()> {
    match registered_assembly_bytes(client, alias).await? {
        None => {
            let sql = format!(
                "CREATE ASSEMBLY {} FROM 0x{} WITH PERMISSION_SET = UNSAFE",
                sql_ident(alias),
                hex::encode(dll)
            );
            exec_batch(client, &sql).await?;
        }
        Some(existing) if existing == dll => {}
        Some(_) => {
            // The runtime ships updated module DLLs with new ws-next builds; replace
            // stale assemblies on existing database shells so fixes take effect.
            let sql = format!(
                "ALTER ASSEMBLY {} FROM 0x{} WITH PERMISSION_SET = UNSAFE",
                sql_ident(alias),
                hex::encode(dll)
            );
            exec_batch(client, &sql).await?;
        }
    }
    Ok(())
}

async fn setup_sqlserver(client: &mut SqlClient, _info: &SqlConnInfo) -> Result<()> {
    let show_adv = query_i64(
        client,
        "SELECT CAST(value_in_use AS int) FROM sys.configurations WHERE name = 'show advanced options'",
    )
    .await
    .unwrap_or(1);
    if show_adv == 0 {
        exec_batch(
            client,
            "EXEC sp_configure 'show advanced options', 1; RECONFIGURE;",
        )
        .await?;
    }
    let clr = query_i64(
        client,
        "SELECT CAST(value_in_use AS int) FROM sys.configurations WHERE name = 'clr enabled'",
    )
    .await
    .unwrap_or(0);
    if clr == 0 {
        exec_batch(client, "EXEC sp_configure 'clr enabled', 1; RECONFIGURE;").await?;
    }
    let strict = query_i64(
        client,
        "SELECT CAST(value_in_use AS int) FROM sys.configurations WHERE name = 'clr strict security'",
    )
    .await
    .unwrap_or(0);
    if strict == 1 {
        exec_batch(
            client,
            "EXEC sp_configure 'clr strict security', 0; RECONFIGURE;",
        )
        .await?;
    }
    let db_name = query_string(client, "SELECT DB_NAME()").await?;
    if !db_name.trim().is_empty() {
        exec_batch(
            client,
            &format!(
                "ALTER DATABASE {} SET TRUSTWORTHY ON",
                sql_ident(db_name.trim())
            ),
        )
        .await?;
    }
    // Register the CLR loader plus the core runtime assemblies up front.
    ensure_assembly(client, CLR_ALIAS, CLR_ASSEMBLY).await?;
    for id in ["core", "common"] {
        let logical = logical_assembly_name(id);
        let alias = sql_assembly_alias(&logical);
        let gz = crate::dotnet::framework_artifact_gz(id)
            .ok_or_else(|| err(format!("missing bundled assembly: {id}")))?;
        let raw = gunzip(gz)?;
        ensure_assembly(client, &alias, &raw).await?;
    }
    let fn_exists = query_i64(
        client,
        &format!(
            "SELECT COUNT(1) FROM sys.objects WHERE object_id = OBJECT_ID(N'dbo.{}')",
            SQL_FN_NAME
        ),
    )
    .await?;
    if fn_exists == 0 {
        let sql = format!(
            "CREATE FUNCTION dbo.{} (@data varbinary(max)) RETURNS varbinary(max) AS EXTERNAL NAME [{}].[WsDbClr].[Call]",
            sql_ident(SQL_FN_NAME),
            CLR_ALIAS
        );
        exec_batch(client, &sql).await?;
    }
    Ok(())
}

async fn call_clr(client: &mut SqlClient, envelope: &[u8]) -> Result<Vec<u8>> {
    let sql = format!("SELECT dbo.{} (@P1)", sql_ident(SQL_FN_NAME));
    let params: [&dyn tiberius::ToSql; 1] = [&envelope];
    let stream = client.query(sql, &params).await.map_err(err)?;
    let row = stream.into_row().await.map_err(err)?;
    let bytes = row
        .and_then(|row| row.get::<&[u8], _>(0).map(|b| b.to_vec()))
        .unwrap_or_default();
    Ok(bytes)
}
