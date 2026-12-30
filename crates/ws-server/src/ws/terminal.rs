use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::{interval, MissedTickBehavior};

use ws_shell::{Operation, OperationResult, ShellSession};

use crate::state::{ApiError, AppState};

const INTERACTIVE_SHELL_MODULE: &str = "interactive_shell";
const POLL_INTERVAL: Duration = Duration::from_millis(150);
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;

/// Structured client -> server WebSocket frame for `/ws/terminal/{id}`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientFrame {
    Start {
        #[serde(default)]
        program: Option<String>,
        #[serde(default)]
        workdir: Option<String>,
        #[serde(default)]
        cols: Option<u16>,
        #[serde(default)]
        rows: Option<u16>,
    },
    Stdin {
        data: String,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    Interrupt,
    Close,
}

/// Structured server -> client WebSocket frame for `/ws/terminal/{id}`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerFrame {
    Started {
        #[serde(rename = "sessionId")]
        session_id: String,
        cwd: String,
        prompt: String,
        output: String,
    },
    Stdout {
        data: String,
        cursor: i64,
        running: bool,
        exit_code: Option<i64>,
        prompt: String,
    },
    Resized {
        cols: u16,
        rows: u16,
    },
    Exit {
        exit_code: i64,
        prompt: String,
    },
    Closed,
    Error {
        message: String,
    },
}

/// Classification of an incoming WebSocket text frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncomingText {
    /// Valid structured JSON frame carrying a `type` tag.
    Structured(ClientFrame),
    /// JSON object carrying a `type` tag that failed to deserialize as [`ClientFrame`].
    InvalidFrame(String),
    /// Legacy plain-text command (non-JSON or JSON value without a `type` field).
    LegacyCmd(String),
}

/// Parsed response from `interactive_shell.start`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartOutcome {
    pub session_id: String,
    pub cwd: String,
    pub prompt: String,
    pub output: String,
    pub cursor: i64,
    pub running: bool,
}

impl StartOutcome {
    pub fn into_started_frame(self) -> ServerFrame {
        ServerFrame::Started {
            session_id: self.session_id,
            cwd: self.cwd,
            prompt: self.prompt,
            output: self.output,
        }
    }
}

/// Parsed response from `interactive_shell.submitLine`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitOutcome {
    Submitted { running: bool, cursor: Option<i64> },
    Busy,
}

/// Parsed response from `interactive_shell.poll`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollOutcome {
    pub cursor: i64,
    pub output: String,
    pub running: bool,
    pub exit_code: Option<i64>,
    pub prompt: String,
}

/// Per-connection state owned exclusively by the terminal WebSocket task.
#[derive(Debug, Clone)]
struct TerminalState {
    session_id: Option<String>,
    cursor: i64,
    cols: u16,
    rows: u16,
    closed: bool,
    poll_active: bool,
    awaiting_exit: bool,
}

impl Default for TerminalState {
    fn default() -> Self {
        Self {
            session_id: None,
            cursor: 0,
            cols: DEFAULT_COLS,
            rows: DEFAULT_ROWS,
            closed: false,
            poll_active: false,
            awaiting_exit: false,
        }
    }
}

impl TerminalState {
    fn should_poll(&self) -> bool {
        !self.closed && self.poll_active && self.session_id.is_some()
    }
}

/// Classify an incoming text message into structured protocol vs legacy raw command.
pub fn parse_incoming_text(text: &str) -> IncomingText {
    match serde_json::from_str::<Value>(text) {
        Ok(value @ Value::Object(_)) if value.get("type").is_some() => {
            match serde_json::from_value::<ClientFrame>(value) {
                Ok(frame) => IncomingText::Structured(frame),
                Err(err) => IncomingText::InvalidFrame(format!("invalid terminal frame: {err}")),
            }
        }
        _ => IncomingText::LegacyCmd(text.to_string()),
    }
}

/// Decode `outputBase64` into lossy UTF-8 text.
pub fn decode_output_b64(b64: &str) -> Result<String, String> {
    if b64.is_empty() {
        return Ok(String::new());
    }
    let bytes = ws_core::encoding::b64_decode(b64).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn build_module_params(method: &str, args: Value) -> String {
    json!({
        "method": method,
        "args": args,
    })
    .to_string()
}

fn build_start_args(program: Option<&str>, workdir: Option<&str>) -> Value {
    let mut args = serde_json::Map::new();
    if let Some(p) = program.map(str::trim).filter(|s| !s.is_empty()) {
        args.insert("program".to_string(), Value::String(p.to_string()));
    }
    if let Some(w) = workdir.map(str::trim).filter(|s| !s.is_empty()) {
        args.insert("workdir".to_string(), Value::String(w.to_string()));
    }
    Value::Object(args)
}

fn extract_error_message(val: &Value) -> String {
    val.get("error")
        .and_then(|e| {
            e.get("message")
                .and_then(Value::as_str)
                .or_else(|| e.as_str())
        })
        .or_else(|| val.get("message").and_then(Value::as_str))
        .unwrap_or("interactive_shell module returned failure")
        .to_string()
}

fn is_busy_response(val: &Value) -> bool {
    if val.get("busy").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    if let Some(status) = val.get("status").and_then(Value::as_str) {
        if status.eq_ignore_ascii_case("busy") {
            return true;
        }
    }
    let code = val.get("code").and_then(Value::as_str).or_else(|| {
        val.get("error")
            .and_then(|e| e.get("code"))
            .and_then(Value::as_str)
    });
    if let Some(code) = code {
        let upper = code.to_ascii_uppercase();
        if upper == "BUSY" || upper == "SESSION_BUSY" {
            return true;
        }
    }
    if val.get("success").and_then(Value::as_bool) == Some(false) {
        return extract_error_message(val)
            .to_ascii_lowercase()
            .contains("busy");
    }
    false
}

fn ensure_success(val: &Value) -> Result<(), String> {
    if val.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(extract_error_message(val));
    }
    Ok(())
}

/// Parse `interactive_shell.start` JSON response.
pub fn parse_start_response(val: &Value) -> Result<StartOutcome, String> {
    ensure_success(val)?;
    let session_id = val
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "interactive_shell start response missing sessionId".to_string())?
        .to_string();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prompt = val
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let output_b64 = val
        .get("outputBase64")
        .and_then(Value::as_str)
        .unwrap_or("");
    let output =
        decode_output_b64(output_b64).map_err(|e| format!("invalid start outputBase64: {e}"))?;
    let cursor = val.get("cursor").and_then(Value::as_i64).unwrap_or(0);
    let running = val.get("running").and_then(Value::as_bool).unwrap_or(false);
    Ok(StartOutcome {
        session_id,
        cwd,
        prompt,
        output,
        cursor,
        running,
    })
}

/// Parse `interactive_shell.submitLine` JSON response, treating busy markers as non-fatal.
pub fn parse_submit_response(val: &Value) -> Result<SubmitOutcome, String> {
    if is_busy_response(val) {
        return Ok(SubmitOutcome::Busy);
    }
    ensure_success(val)?;
    let running = val.get("running").and_then(Value::as_bool).unwrap_or(false);
    let cursor = val.get("cursor").and_then(Value::as_i64);
    Ok(SubmitOutcome::Submitted { running, cursor })
}

/// Parse `interactive_shell.poll` JSON response.
pub fn parse_poll_response(val: &Value, prev_cursor: i64) -> Result<PollOutcome, String> {
    ensure_success(val)?;
    let cursor = val
        .get("cursor")
        .and_then(Value::as_i64)
        .unwrap_or(prev_cursor);
    let output_b64 = val
        .get("outputBase64")
        .and_then(Value::as_str)
        .unwrap_or("");
    let output =
        decode_output_b64(output_b64).map_err(|e| format!("invalid poll outputBase64: {e}"))?;
    let running = val.get("running").and_then(Value::as_bool).unwrap_or(false);
    let exit_code = val.get("exitCode").and_then(Value::as_i64);
    let prompt = val
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(PollOutcome {
        cursor,
        output,
        running,
        exit_code,
        prompt,
    })
}

/// Convert a [`PollOutcome`] into outbound server frames without repeating `exit` while idle.
pub fn poll_outcome_frames(outcome: &PollOutcome, awaiting_exit: bool) -> (Vec<ServerFrame>, bool) {
    let mut frames = Vec::new();
    if !outcome.output.is_empty() {
        frames.push(ServerFrame::Stdout {
            data: outcome.output.clone(),
            cursor: outcome.cursor,
            running: outcome.running,
            exit_code: outcome.exit_code,
            prompt: outcome.prompt.clone(),
        });
    }
    let mut next_awaiting = if outcome.running { true } else { awaiting_exit };
    if !outcome.running {
        if let Some(exit_code) = outcome.exit_code {
            if next_awaiting {
                frames.push(ServerFrame::Exit {
                    exit_code,
                    prompt: outcome.prompt.clone(),
                });
                next_awaiting = false;
            }
        }
    }
    (frames, next_awaiting)
}

async fn invoke_shell_module(
    session: &ShellSession,
    method: &str,
    args: Value,
) -> Result<Value, String> {
    let params_json = build_module_params(method, args);
    let result = session
        .execute(Operation::ModuleInvoke {
            module: INTERACTIVE_SHELL_MODULE.to_string(),
            params_json,
        })
        .await
        .map_err(|e| e.to_string())?;
    match result {
        OperationResult::Json { json } => {
            serde_json::from_str(&json).map_err(|e| format!("invalid module JSON response: {e}"))
        }
        other => Err(format!(
            "unexpected interactive_shell result variant: {other:?}"
        )),
    }
}

async fn send_frame(socket: &mut WebSocket, frame: &ServerFrame) -> bool {
    let text = match serde_json::to_string(frame) {
        Ok(s) => s,
        Err(_) => return false,
    };
    socket.send(Message::Text(text.into())).await.is_ok()
}

async fn send_error(socket: &mut WebSocket, message: impl Into<String>) -> bool {
    send_frame(
        socket,
        &ServerFrame::Error {
            message: message.into(),
        },
    )
    .await
}

async fn stop_active_session(session: &ShellSession, state: &mut TerminalState) {
    state.poll_active = false;
    state.awaiting_exit = false;
    if let Some(session_id) = state.session_id.take() {
        let _ = invoke_shell_module(session, "stop", json!({ "sessionId": session_id })).await;
    }
}

async fn start_interactive_session(
    session: &ShellSession,
    state: &mut TerminalState,
    program: Option<&str>,
    workdir: Option<&str>,
) -> Result<ServerFrame, String> {
    if state.session_id.is_some() {
        stop_active_session(session, state).await;
    }
    let args = build_start_args(program, workdir);
    let raw = invoke_shell_module(session, "start", args).await?;
    let outcome = parse_start_response(&raw)?;
    state.session_id = Some(outcome.session_id.clone());
    state.cursor = outcome.cursor;
    state.poll_active = true;
    state.awaiting_exit = outcome.running;
    Ok(outcome.into_started_frame())
}

async fn handle_legacy_cmd(session: &ShellSession, cmd: String) -> String {
    let reply = match session.execute(Operation::Cmd { command: cmd }).await {
        Ok(OperationResult::Cmd { exit_code, stdout }) => {
            json!({ "ok": true, "exit_code": exit_code, "stdout": stdout })
        }
        Ok(other) => json!({ "ok": true, "result": format!("{other:?}") }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    };
    reply.to_string()
}

async fn run_terminal_socket(mut socket: WebSocket, session: Arc<ShellSession>) {
    let mut state = TerminalState::default();
    let mut poll_tick = interval(POLL_INTERVAL);
    poll_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

    while !state.closed {
        tokio::select! {
            maybe_msg = socket.recv() => {
                let msg = match maybe_msg {
                    Some(Ok(m)) => m,
                    Some(Err(_)) | None => break,
                };
                match msg {
                    Message::Text(text) => match parse_incoming_text(text.as_str()) {
                        IncomingText::LegacyCmd(cmd) => {
                            let reply = handle_legacy_cmd(&session, cmd).await;
                            if socket.send(Message::Text(reply.into())).await.is_err() {
                                break;
                            }
                        }
                        IncomingText::InvalidFrame(err) => {
                            if !send_error(&mut socket, err).await {
                                break;
                            }
                        }
                        IncomingText::Structured(frame) => match frame {
                            ClientFrame::Start {
                                program,
                                workdir,
                                cols,
                                rows,
                            } => {
                                if let Some(c) = cols {
                                    state.cols = c;
                                }
                                if let Some(r) = rows {
                                    state.rows = r;
                                }
                                match start_interactive_session(
                                    &session,
                                    &mut state,
                                    program.as_deref(),
                                    workdir.as_deref(),
                                )
                                .await
                                {
                                    Ok(started) => {
                                        poll_tick.reset();
                                        if !send_frame(&mut socket, &started).await {
                                            break;
                                        }
                                    }
                                    Err(err) => {
                                        if !send_error(&mut socket, err).await {
                                            break;
                                        }
                                    }
                                }
                            }
                            ClientFrame::Stdin { data } => {
                                if state.session_id.is_none() {
                                    match start_interactive_session(&session, &mut state, None, None).await {
                                        Ok(started) => {
                                            poll_tick.reset();
                                            if !send_frame(&mut socket, &started).await {
                                                break;
                                            }
                                        }
                                        Err(err) => {
                                            if !send_error(&mut socket, err).await {
                                                break;
                                            }
                                            continue;
                                        }
                                    }
                                }
                                let Some(session_id) = state.session_id.clone() else {
                                    continue;
                                };
                                let raw = match invoke_shell_module(
                                    &session,
                                    "submitLine",
                                    json!({ "sessionId": session_id, "line": data }),
                                )
                                .await
                                {
                                    Ok(v) => v,
                                    Err(err) => {
                                        if !send_error(&mut socket, err).await {
                                            break;
                                        }
                                        continue;
                                    }
                                };
                                match parse_submit_response(&raw) {
                                    Ok(SubmitOutcome::Submitted { .. }) => {
                                        state.awaiting_exit = true;
                                        state.poll_active = true;
                                    }
                                    Ok(SubmitOutcome::Busy) => {
                                        // Previous command is still running; ignore non-fatally.
                                    }
                                    Err(err) => {
                                        if !send_error(&mut socket, err).await {
                                            break;
                                        }
                                    }
                                }
                            }
                            ClientFrame::Resize { cols, rows } => {
                                // InteractiveShellModule has no real PTY resize; record dimensions and ack.
                                state.cols = cols;
                                state.rows = rows;
                                if !send_frame(&mut socket, &ServerFrame::Resized { cols, rows }).await {
                                    break;
                                }
                            }
                            ClientFrame::Interrupt => {
                                let Some(session_id) = state.session_id.clone() else {
                                    if !send_error(&mut socket, "no active interactive shell session").await {
                                        break;
                                    }
                                    continue;
                                };
                                let res = invoke_shell_module(
                                    &session,
                                    "interrupt",
                                    json!({ "sessionId": session_id }),
                                )
                                .await
                                .and_then(|v| ensure_success(&v));
                                if let Err(err) = res {
                                    if !send_error(&mut socket, err).await {
                                        break;
                                    }
                                }
                            }
                            ClientFrame::Close => {
                                state.closed = true;
                                stop_active_session(&session, &mut state).await;
                                let _ = send_frame(&mut socket, &ServerFrame::Closed).await;
                                let _ = socket.send(Message::Close(None)).await;
                                break;
                            }
                        },
                    },
                    Message::Ping(p) => {
                        if socket.send(Message::Pong(p)).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            _ = poll_tick.tick(), if state.should_poll() => {
                let Some(session_id) = state.session_id.clone() else {
                    continue;
                };
                let prev_cursor = state.cursor;
                let raw = match invoke_shell_module(
                    &session,
                    "poll",
                    json!({ "sessionId": session_id, "cursor": prev_cursor }),
                )
                .await
                {
                    Ok(v) => v,
                    Err(err) => {
                        state.poll_active = false;
                        if !send_error(&mut socket, err).await {
                            break;
                        }
                        continue;
                    }
                };
                let outcome = match parse_poll_response(&raw, prev_cursor) {
                    Ok(o) => o,
                    Err(err) => {
                        state.poll_active = false;
                        if !send_error(&mut socket, err).await {
                            break;
                        }
                        continue;
                    }
                };
                state.cursor = outcome.cursor;
                let (frames, next_awaiting) = poll_outcome_frames(&outcome, state.awaiting_exit);
                state.awaiting_exit = next_awaiting;
                let mut send_failed = false;
                for frame in frames {
                    if !send_frame(&mut socket, &frame).await {
                        send_failed = true;
                        break;
                    }
                }
                if send_failed {
                    break;
                }
            }
        }
    }

    stop_active_session(&session, &mut state).await;
}

pub async fn terminal_ws(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, ApiError> {
    let actor = st.authorize(&headers)?;
    let session = st.session(&id)?;
    st.audit(&actor.name, Some(&id), "ws.terminal", None, "ok", None);
    Ok(ws.on_upgrade(move |socket| run_terminal_socket(socket, session)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ws_core::encoding::b64_encode;

    #[test]
    fn parse_incoming_text_distinguishes_structured_invalid_and_legacy() {
        assert_eq!(
            parse_incoming_text(r#"{"type":"start","program":"/bin/sh","cols":120,"rows":40}"#),
            IncomingText::Structured(ClientFrame::Start {
                program: Some("/bin/sh".into()),
                workdir: None,
                cols: Some(120),
                rows: Some(40),
            })
        );
        assert_eq!(
            parse_incoming_text(r#"{"type":"stdin","data":"whoami"}"#),
            IncomingText::Structured(ClientFrame::Stdin {
                data: "whoami".into(),
            })
        );
        assert_eq!(
            parse_incoming_text(r#"{"type":"resize","cols":100,"rows":30}"#),
            IncomingText::Structured(ClientFrame::Resize {
                cols: 100,
                rows: 30,
            })
        );
        assert_eq!(
            parse_incoming_text(r#"{"type":"interrupt"}"#),
            IncomingText::Structured(ClientFrame::Interrupt)
        );
        assert_eq!(
            parse_incoming_text(r#"{"type":"close"}"#),
            IncomingText::Structured(ClientFrame::Close)
        );

        assert!(matches!(
            parse_incoming_text(r#"{"type":"unknown"}"#),
            IncomingText::InvalidFrame(_)
        ));
        assert!(matches!(
            parse_incoming_text(r#"{"type":"start","cols":"bad"}"#),
            IncomingText::InvalidFrame(_)
        ));

        assert_eq!(
            parse_incoming_text("whoami"),
            IncomingText::LegacyCmd("whoami".into())
        );
        assert_eq!(
            parse_incoming_text("ls -la /tmp"),
            IncomingText::LegacyCmd("ls -la /tmp".into())
        );
        assert_eq!(
            parse_incoming_text("123"),
            IncomingText::LegacyCmd("123".into())
        );
        assert_eq!(
            parse_incoming_text(r#"{"cmd":"id"}"#),
            IncomingText::LegacyCmd(r#"{"cmd":"id"}"#.into())
        );
    }

    #[test]
    fn parse_start_response_decodes_base64_lossy_and_builds_started_frame() {
        let raw_bytes = b"banner\xffok\n";
        let payload = json!({
            "success": true,
            "sessionId": "sess-1",
            "cwd": "/tmp",
            "prompt": "$ ",
            "outputBase64": b64_encode(raw_bytes),
            "running": false
        });
        let outcome = parse_start_response(&payload).unwrap();
        assert_eq!(outcome.session_id, "sess-1");
        assert_eq!(outcome.cursor, 0);
        assert!(!outcome.running);
        assert_eq!(outcome.output, String::from_utf8_lossy(raw_bytes));

        let serialized = serde_json::to_value(outcome.into_started_frame()).unwrap();
        assert_eq!(
            serialized,
            json!({
                "type": "started",
                "sessionId": "sess-1",
                "cwd": "/tmp",
                "prompt": "$ ",
                "output": "banner\u{fffd}ok\n"
            })
        );
    }

    #[test]
    fn parse_start_response_rejects_failure_and_missing_session_id() {
        let fail = json!({
            "success": false,
            "error": { "message": "spawn failed" }
        });
        assert!(parse_start_response(&fail)
            .unwrap_err()
            .contains("spawn failed"));

        let missing = json!({ "success": true, "cwd": "/" });
        assert!(parse_start_response(&missing)
            .unwrap_err()
            .contains("sessionId"));
    }

    #[test]
    fn parse_submit_response_handles_ok_busy_and_error() {
        assert_eq!(
            parse_submit_response(&json!({ "success": true, "running": true, "cursor": 42 }))
                .unwrap(),
            SubmitOutcome::Submitted {
                running: true,
                cursor: Some(42)
            }
        );
        assert_eq!(
            parse_submit_response(&json!({ "success": false, "busy": true })).unwrap(),
            SubmitOutcome::Busy
        );
        assert_eq!(
            parse_submit_response(
                &json!({ "success": false, "error": { "code": "BUSY", "message": "running" } })
            )
            .unwrap(),
            SubmitOutcome::Busy
        );
        assert_eq!(
            parse_submit_response(&json!({ "success": false, "message": "Session is busy" }))
                .unwrap(),
            SubmitOutcome::Busy
        );
        assert!(
            parse_submit_response(&json!({ "success": false, "message": "closed" }))
                .unwrap_err()
                .contains("closed")
        );
    }

    #[test]
    fn parse_poll_response_and_frames_emit_stdout_and_single_exit() {
        let poll_running = json!({
            "success": true,
            "cursor": 10,
            "outputBase64": b64_encode(b"line1\n"),
            "running": true,
            "exitCode": null,
            "prompt": ""
        });
        let outcome1 = parse_poll_response(&poll_running, 0).unwrap();
        let (frames1, awaiting1) = poll_outcome_frames(&outcome1, false);
        assert!(awaiting1);
        assert_eq!(
            serde_json::to_value(&frames1).unwrap(),
            json!([{
                "type": "stdout",
                "data": "line1\n",
                "cursor": 10,
                "running": true,
                "exit_code": null,
                "prompt": ""
            }])
        );

        let poll_done = json!({
            "success": true,
            "cursor": 16,
            "outputBase64": b64_encode(b"line2\n"),
            "running": false,
            "exitCode": 0,
            "prompt": "$ "
        });
        let outcome2 = parse_poll_response(&poll_done, outcome1.cursor).unwrap();
        let (frames2, awaiting2) = poll_outcome_frames(&outcome2, awaiting1);
        assert!(!awaiting2);
        assert_eq!(
            serde_json::to_value(&frames2).unwrap(),
            json!([
                {
                    "type": "stdout",
                    "data": "line2\n",
                    "cursor": 16,
                    "running": false,
                    "exit_code": 0,
                    "prompt": "$ "
                },
                {
                    "type": "exit",
                    "exit_code": 0,
                    "prompt": "$ "
                }
            ])
        );

        // Subsequent idle poll with empty output should not spam stdout or duplicate exit.
        let poll_idle = json!({
            "success": true,
            "cursor": 16,
            "outputBase64": "",
            "running": false,
            "exitCode": 0,
            "prompt": "$ "
        });
        let outcome3 = parse_poll_response(&poll_idle, outcome2.cursor).unwrap();
        let (frames3, awaiting3) = poll_outcome_frames(&outcome3, awaiting2);
        assert!(!awaiting3);
        assert!(frames3.is_empty());
    }

    #[test]
    fn parse_poll_response_falls_back_to_prev_cursor_and_rejects_bad_base64() {
        let missing_cursor = json!({
            "success": true,
            "outputBase64": "",
            "running": false,
            "exitCode": null,
            "prompt": "> "
        });
        let outcome = parse_poll_response(&missing_cursor, 77).unwrap();
        assert_eq!(outcome.cursor, 77);
        assert_eq!(outcome.prompt, "> ");

        let bad_b64 = json!({
            "success": true,
            "cursor": 80,
            "outputBase64": "!!!not-base64!!!",
            "running": false
        });
        assert!(parse_poll_response(&bad_b64, 77)
            .unwrap_err()
            .contains("outputBase64"));
    }

    #[test]
    fn build_start_args_omits_blank_optional_fields() {
        assert_eq!(build_start_args(None, Some("  ")), json!({}));
        assert_eq!(
            build_start_args(Some("/bin/bash"), Some("/var/tmp")),
            json!({ "program": "/bin/bash", "workdir": "/var/tmp" })
        );
    }

    #[test]
    fn server_frame_json_shapes_match_protocol() {
        assert_eq!(
            serde_json::to_value(ServerFrame::Resized { cols: 90, rows: 30 }).unwrap(),
            json!({ "type": "resized", "cols": 90, "rows": 30 })
        );
        assert_eq!(
            serde_json::to_value(ServerFrame::Closed).unwrap(),
            json!({ "type": "closed" })
        );
        assert_eq!(
            serde_json::to_value(ServerFrame::Error {
                message: "boom".into()
            })
            .unwrap(),
            json!({ "type": "error", "message": "boom" })
        );
    }
}
