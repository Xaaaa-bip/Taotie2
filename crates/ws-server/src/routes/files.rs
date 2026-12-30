use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode};
use ws_shell::{Operation, OperationResult};

use crate::state::{req_str, ApiError};

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/api/shells/{id}/files", get(files_list))
        .route("/api/shells/{id}/files/read", get(files_read))
        .route("/api/shells/{id}/files/download", get(files_download))
        .route("/api/shells/{id}/files/write", post(files_write))
        .route("/api/shells/{id}/files/upload", post(files_upload))
        .route("/api/shells/{id}/files/mkdir", post(files_mkdir))
        .route("/api/shells/{id}/files/delete", post(files_delete))
}

async fn files_list(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let path = q.get("path").cloned().unwrap_or_else(|| "/".to_string());
    let session = st.session(&id)?;
    match session.execute(Operation::FileList { path }).await? {
        OperationResult::Files(entries) => Ok(Json(json!({ "entries": entries }))),
        other => Ok(Json(json!({ "entries": [], "raw": format!("{other:?}") }))),
    }
}

async fn files_read(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let path = q
        .get("path")
        .cloned()
        .ok_or_else(|| ApiError::bad_request("missing query parameter: path"))?;
    let session = st.session(&id)?;
    match session
        .execute(Operation::FileRead { path: path.clone() })
        .await?
    {
        OperationResult::FileData { data_b64 } => {
            let bytes = b64_decode(&data_b64).unwrap_or_default();
            let text = String::from_utf8(bytes.clone()).ok();
            Ok(Json(
                json!({ "path": path, "data_b64": data_b64, "size": bytes.len(), "text": text }),
            ))
        }
        other => Err(ApiError::internal(format!("unexpected result: {other:?}"))),
    }
}

async fn files_download(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    files_read(State(st), headers, Path(id), Query(q)).await
}

async fn files_write(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let path = req_str(&body, "path")?;
    let data_b64 = req_str(&body, "data_b64")?;
    let bytes = b64_decode(&data_b64)?;
    let session = st.session(&id)?;
    session
        .execute(Operation::FileWrite {
            path: path.clone(),
            data_b64,
        })
        .await?;
    st.audit(
        &actor.name,
        Some(&id),
        "file.write",
        None,
        "ok",
        Some(&path),
    );
    st.emit(
        "shells",
        Some(&id),
        json!({ "action": "file.write", "path": path, "size": bytes.len() }),
    );
    Ok(Json(json!({ "ok": true, "size": bytes.len() })))
}

async fn files_upload(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let path = req_str(&body, "path")?;
    let data_b64 = req_str(&body, "data_b64")?;
    let bytes = b64_decode(&data_b64)?;
    let chunk = st
        .get_profile(&id)
        .map(|p| p.chunk.upload_bytes.max(1))
        .unwrap_or(512 * 1024);
    let session = st.session(&id)?;
    let mut offset = 0usize;
    let mut chunks = 0usize;
    loop {
        let end = (offset + chunk).min(bytes.len());
        let part = b64_encode(&bytes[offset..end]);
        session
            .execute(Operation::FileWrite {
                path: path.clone(),
                data_b64: part,
            })
            .await?;
        chunks += 1;
        offset = end;
        if offset >= bytes.len() {
            break;
        }
    }
    st.audit(
        &actor.name,
        Some(&id),
        "file.upload",
        None,
        "ok",
        Some(&path),
    );
    Ok(Json(
        json!({ "ok": true, "size": bytes.len(), "chunks": chunks }),
    ))
}

async fn files_mkdir(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let path = req_str(&body, "path")?;
    let session = st.session(&id)?;
    session
        .execute(Operation::FileMkdir { path: path.clone() })
        .await?;
    st.audit(
        &actor.name,
        Some(&id),
        "file.mkdir",
        None,
        "ok",
        Some(&path),
    );
    Ok(Json(json!({ "ok": true })))
}

async fn files_delete(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let path = req_str(&body, "path")?;
    let session = st.session(&id)?;
    session
        .execute(Operation::FileDelete { path: path.clone() })
        .await?;
    st.audit(
        &actor.name,
        Some(&id),
        "file.delete",
        None,
        "ok",
        Some(&path),
    );
    Ok(Json(json!({ "ok": true })))
}
