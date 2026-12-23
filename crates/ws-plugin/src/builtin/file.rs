use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::Result;
use ws_shell::{Operation, OperationResult};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{meta, param_str};

// ---------------------------------------------------------------------------
// File plugins
// ---------------------------------------------------------------------------

pub struct FileListPlugin;

#[async_trait]
impl Plugin for FileListPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "file.list",
            "List directory",
            "file",
            "List files in a directory",
            AccessMode::ReadOnly,
            schema_object(json!({ "path": { "type": "string" } }), &["path"]),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let path = param_str(&params, "path")?;
        match ctx.exec(Operation::FileList { path }).await? {
            OperationResult::Files(entries) => Ok(PluginOutput::Json(json!({
                "count": entries.len(),
                "entries": entries,
            }))),
            other => Ok(PluginOutput::Json(
                json!({ "result": format!("{other:?}") }),
            )),
        }
    }
}

pub struct FileReadPlugin;

#[async_trait]
impl Plugin for FileReadPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "file.read",
            "Read file",
            "file",
            "Read a remote file (base64)",
            AccessMode::ReadOnly,
            schema_object(json!({ "path": { "type": "string" } }), &["path"]),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let path = param_str(&params, "path")?;
        match ctx.exec(Operation::FileRead { path }).await? {
            OperationResult::FileData { data_b64 } => {
                Ok(PluginOutput::Json(json!({ "data_b64": data_b64 })))
            }
            other => Ok(PluginOutput::Json(
                json!({ "result": format!("{other:?}") }),
            )),
        }
    }
}

pub struct FileWritePlugin;

#[async_trait]
impl Plugin for FileWritePlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "file.write",
            "Write file",
            "file",
            "Write a remote file (base64 content)",
            AccessMode::Mutating,
            schema_object(
                json!({ "path": { "type": "string" }, "data_b64": { "type": "string" } }),
                &["path", "data_b64"],
            ),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let path = param_str(&params, "path")?;
        let data_b64 = param_str(&params, "data_b64")?;
        ctx.exec(Operation::FileWrite { path, data_b64 }).await?;
        Ok(PluginOutput::Json(json!({ "ok": true })))
    }
}

pub struct FileMkdirPlugin;

#[async_trait]
impl Plugin for FileMkdirPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "file.mkdir",
            "Create directory",
            "file",
            "Create a remote directory",
            AccessMode::Mutating,
            schema_object(json!({ "path": { "type": "string" } }), &["path"]),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let path = param_str(&params, "path")?;
        ctx.exec(Operation::FileMkdir { path }).await?;
        Ok(PluginOutput::Json(json!({ "ok": true })))
    }
}

pub struct FileDeletePlugin;

#[async_trait]
impl Plugin for FileDeletePlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "file.delete",
            "Delete file",
            "file",
            "Delete a remote file",
            AccessMode::Mutating,
            schema_object(json!({ "path": { "type": "string" } }), &["path"]),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let path = param_str(&params, "path")?;
        ctx.exec(Operation::FileDelete { path }).await?;
        Ok(PluginOutput::Json(json!({ "ok": true })))
    }
}

pub struct FileUploadPlugin;

#[async_trait]
impl Plugin for FileUploadPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "file.upload_b64",
            "Upload file (base64)",
            "file",
            "Upload content given as base64 to a remote path",
            AccessMode::Mutating,
            schema_object(
                json!({ "path": { "type": "string" }, "data_b64": { "type": "string" } }),
                &["path", "data_b64"],
            ),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let path = param_str(&params, "path")?;
        let data_b64 = param_str(&params, "data_b64")?;
        let data = b64_decode(&data_b64)?;
        let chunk = ctx.session.client.profile.chunk.upload_bytes.max(1);
        let total = data.len() as u64;
        let mut offset = 0usize;
        let mut first = true;
        while offset < data.len() || first {
            if task.cancelled() {
                return Ok(PluginOutput::Json(
                    json!({ "cancelled": true, "written": offset }),
                ));
            }
            let end = (offset + chunk).min(data.len());
            let part = &data[offset..end];
            let part_b64 = b64_encode(part);
            let target = path.clone();
            ctx.exec(Operation::FileWrite {
                path: target,
                data_b64: part_b64,
            })
            .await?;
            offset = end;
            first = false;
            task.progress(offset as u64, Some(total.max(1)), "uploading");
            if offset >= data.len() {
                break;
            }
        }
        Ok(PluginOutput::Json(json!({ "written": offset })))
    }
}
