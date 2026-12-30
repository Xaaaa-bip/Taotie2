use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use ws_shell::{Operation, OperationResult};

use crate::state::{req_str, ApiError};

use super::{audit_digest, Shared};

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/api/shells/{id}/cmd", post(exec_cmd))
        .route("/api/shells/{id}/info", get(shell_info))
        .route("/api/shells/{id}/netstat", get(shell_netstat))
}

async fn exec_cmd(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let command = req_str(&body, "command")?;
    let session = st.session(&id)?;
    match session.execute(Operation::Cmd { command }).await {
        Ok(OperationResult::Cmd { exit_code, stdout }) => {
            st.audit(
                &actor.name,
                Some(&id),
                "shell.exec",
                Some(&audit_digest("cmd", &body)),
                "ok",
                None,
            );
            st.emit("shells", Some(&id), json!({ "action": "exec" }));
            Ok(Json(json!({ "exit_code": exit_code, "stdout": stdout })))
        }
        Ok(other) => Ok(Json(json!({ "result": format!("{other:?}") }))),
        Err(e) => {
            st.audit(
                &actor.name,
                Some(&id),
                "shell.exec",
                None,
                "error",
                Some(&e.to_string()),
            );
            Err(ApiError::from(e))
        }
    }
}

async fn shell_info(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let session = st.session(&id)?;
    let info = session.ensure().await?;
    Ok(Json(json!({ "shell_id": id, "info": info })))
}

async fn shell_netstat(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let session = st.session(&id)?;
    match session.execute(Operation::Netstat).await? {
        OperationResult::Text { text } => Ok(Json(json!({ "text": text }))),
        other => Ok(Json(json!({ "text": format!("{other:?}") }))),
    }
}
