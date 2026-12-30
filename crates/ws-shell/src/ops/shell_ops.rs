//! High-frequency shell operations (`test`, `info`, `cmd`, `netstat`, module invocation)
//! built on top of [`ShellSession`].

use ws_core::{Result, WsError};
use ws_runtime::{BasicInfo, Operation, OperationResult};

use crate::session::ShellSession;

/// Run a connectivity/readiness check (`Operation::Test`) against the shell session.
pub async fn test(session: &ShellSession) -> Result<OperationResult> {
    session.execute(Operation::Test).await
}

/// Query fresh target environment metadata (`Operation::Info`).
pub async fn info(session: &ShellSession) -> Result<BasicInfo> {
    match session.execute(Operation::Info).await? {
        OperationResult::Basic(basic) => Ok(basic),
        other => Err(WsError::Session(format!(
            "unexpected info result: {other:?}"
        ))),
    }
}

/// Return cached [`BasicInfo`], initializing the session via `Operation::Test` if needed.
pub async fn ensure_info(session: &ShellSession) -> Result<BasicInfo> {
    session.ensure().await
}

/// Execute a shell command (`Operation::Cmd`) and return the full [`OperationResult`]
/// (preserving exit code and stdout).
pub async fn cmd(session: &ShellSession, command: &str) -> Result<OperationResult> {
    session
        .execute(Operation::Cmd {
            command: command.to_string(),
        })
        .await
}

/// Execute a shell command and return only its `stdout`.
pub async fn cmd_stdout(session: &ShellSession, command: &str) -> Result<String> {
    match cmd(session, command).await? {
        OperationResult::Cmd { stdout, .. } => Ok(stdout),
        other => Err(WsError::Session(format!(
            "unexpected cmd result: {other:?}"
        ))),
    }
}

/// Collect network connection / listening socket status (`Operation::Netstat`).
pub async fn netstat(session: &ShellSession) -> Result<String> {
    let result = session.execute(Operation::Netstat).await?;
    match result.into_text() {
        Some(text) => Ok(text),
        None => Err(WsError::Session(
            "unexpected netstat result: expected text/cmd/json payload".into(),
        )),
    }
}

/// Invoke a named runtime module with a JSON parameter payload (`Operation::ModuleInvoke`).
pub async fn invoke_module(
    session: &ShellSession,
    module: &str,
    params_json: &str,
) -> Result<OperationResult> {
    session
        .execute(Operation::ModuleInvoke {
            module: module.to_string(),
            params_json: params_json.to_string(),
        })
        .await
}
