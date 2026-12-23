//! Remote filesystem operations, chunked upload/download with progress & cancellation, and zip helpers.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use ws_core::encoding::{b64_decode, b64_encode, decode_text, sniff_text_encoding};
use ws_shell::{Operation, OperationResult, ShellSession};

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::{now_ms, BackendCore};
use crate::backend::ops::operation_result_to_value;
use crate::backend::types::{
    BackendError, BackendEvent, BackendResult, FileDownloadResult, FileEntry, FileReadResult,
    FileTransferRecord, UploadInput,
};

pub(crate) fn normalize_remote_path(path: &str) -> String {
    let trimmed = path.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        if bytes.len() == 2 {
            return format!("{trimmed}\\");
        }
        if bytes[2] == b'/' || bytes[2] == b'\\' {
            return trimmed.replace('/', "\\");
        }
    }
    trimmed.to_string()
}

pub(crate) async fn list_files(
    core: &BackendCore,
    id: &str,
    path: &str,
) -> BackendResult<Vec<FileEntry>> {
    let _ = require_auth(core)?;
    let target = if path.trim().is_empty() {
        "/".to_string()
    } else {
        normalize_remote_path(path)
    };
    let session = core.session(id)?;
    match session
        .execute(Operation::FileList { path: target })
        .await?
    {
        OperationResult::Files(entries) => Ok(entries),
        _ => Ok(Vec::new()),
    }
}

/// Hard cap for text/preview reads (editor opens at most the first 5 MiB).
pub(crate) const MAX_FILE_READ_BYTES: usize = 5 * 1024 * 1024;

fn parse_filemanager_read(value: &Value) -> Option<(Vec<u8>, usize, bool)> {
    let b64 = value
        .get("data_b64")
        .or_else(|| value.get("data"))
        .and_then(Value::as_str)?;
    let bytes = b64_decode(b64).ok()?;
    let total = value
        .get("size")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(bytes.len())
        .max(bytes.len());
    let truncated = value
        .get("truncated")
        .and_then(Value::as_bool)
        .unwrap_or(bytes.len() < total);
    Some((bytes, total, truncated))
}

/// Invoke `filemanager.read` with range parameters. Returns `None` when the
/// runtime does not understand ranged reads (e.g. legacy/mock drivers), so the
/// caller can fall back to `Operation::FileRead`.
async fn invoke_filemanager_read(
    session: &ShellSession,
    path: &str,
    offset: u64,
    max_bytes: u64,
    full: bool,
) -> BackendResult<Option<(Vec<u8>, usize, bool)>> {
    let params_json = json!({
        "method": "read",
        "args": {
            "path": path,
            "offset": offset,
            "maxBytes": max_bytes,
            "base64": true,
            "full": full,
        }
    })
    .to_string();
    match session
        .execute(Operation::ModuleInvoke {
            module: "filemanager".to_string(),
            params_json,
        })
        .await
    {
        Ok(OperationResult::Json { json }) => {
            let val: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
            if val.get("success").and_then(Value::as_bool) == Some(false) {
                return Ok(None);
            }
            Ok(parse_filemanager_read(&val))
        }
        Ok(_) => Ok(None),
        Err(_) => Ok(None),
    }
}

pub(crate) async fn read_file(
    core: &BackendCore,
    id: &str,
    path: &str,
) -> BackendResult<FileReadResult> {
    let _ = require_auth(core)?;
    let target = normalize_remote_path(path);
    if target.is_empty() {
        return Err(BackendError::Validation("file path cannot be empty".into()));
    }
    let session = core.session(id)?;
    let pref = session.client.profile.encoding;
    let (mut bytes, mut total_size, mut truncated) = if let Some(part) =
        invoke_filemanager_read(&session, &target, 0, MAX_FILE_READ_BYTES as u64, false).await?
    {
        part
    } else {
        match session
            .execute(Operation::FileRead {
                path: target.clone(),
            })
            .await?
        {
            OperationResult::FileData { data_b64 } => {
                let raw = b64_decode(&data_b64)?;
                let total = raw.len();
                let trunc = raw.len() > MAX_FILE_READ_BYTES;
                let data = if trunc {
                    raw[..MAX_FILE_READ_BYTES].to_vec()
                } else {
                    raw
                };
                (data, total, trunc)
            }
            other => {
                return Err(BackendError::Network(format!(
                    "unexpected file read response: {other:?}"
                )))
            }
        }
    };
    if bytes.len() > MAX_FILE_READ_BYTES {
        bytes.truncate(MAX_FILE_READ_BYTES);
        truncated = true;
    }
    if total_size < bytes.len() {
        total_size = bytes.len();
    }
    let (text, text_encoding) = match sniff_text_encoding(&bytes, pref) {
        Some(enc) => (Some(decode_text(&bytes, enc)), Some(enc)),
        None => (None, None),
    };
    Ok(FileReadResult {
        path: target,
        data: bytes,
        size: total_size,
        text,
        text_encoding,
        truncated,
    })
}

pub(crate) async fn write_file(
    core: &BackendCore,
    id: &str,
    path: &str,
    data: Vec<u8>,
) -> BackendResult<usize> {
    let actor = require_write(core)?;
    let target = normalize_remote_path(path);
    if target.is_empty() {
        return Err(BackendError::Validation("file path cannot be empty".into()));
    }
    let size = data.len();
    let session = core.session(id)?;
    session
        .execute(Operation::FileWrite {
            path: target.clone(),
            data_b64: b64_encode(&data),
        })
        .await?;
    core.audit(
        &actor.username,
        Some(id),
        "file.write",
        None,
        "ok",
        Some(&target),
    );
    Ok(size)
}

pub(crate) async fn set_file_attr(
    core: &BackendCore,
    id: &str,
    path: &str,
    attr_type: &str,
    attr: &str,
) -> BackendResult<Value> {
    let actor = require_write(core)?;
    let target = normalize_remote_path(path);
    if target.is_empty() {
        return Err(BackendError::Validation("file path cannot be empty".into()));
    }
    let clean_type = attr_type.trim();
    let clean_attr = attr.trim();
    if clean_type.is_empty() {
        return Err(BackendError::Validation("attr type cannot be empty".into()));
    }
    let session = core.session(id)?;
    let params = json!({
        "method": "setattr",
        "args": {
            "path": target,
            "type": clean_type,
            "attr": clean_attr,
        }
    });
    let raw = session
        .execute(Operation::ModuleInvoke {
            module: "filemanager".to_string(),
            params_json: params.to_string(),
        })
        .await?;
    let value = match raw {
        OperationResult::Json { json } => serde_json::from_str(&json).unwrap_or(Value::Null),
        other => operation_result_to_value(other),
    };
    let ok = value
        .get("success")
        .and_then(Value::as_bool)
        .or_else(|| value.get("ok").and_then(Value::as_bool))
        .unwrap_or(true);
    if !ok {
        let err = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("set file attribute failed");
        core.audit(
            &actor.username,
            Some(id),
            "file.attr",
            None,
            "error",
            Some(err),
        );
        return Err(BackendError::Network(err.to_string()));
    }
    core.audit(
        &actor.username,
        Some(id),
        "file.attr",
        None,
        "ok",
        Some(&format!("{clean_type}={clean_attr} {target}")),
    );
    Ok(value)
}

pub(crate) async fn upload_file(
    core: &BackendCore,
    input: UploadInput,
) -> BackendResult<FileTransferRecord> {
    let actor = require_write(core)?;
    let remote_path = normalize_remote_path(&input.remote_path);
    if remote_path.is_empty() {
        return Err(BackendError::Validation(
            "remote_path cannot be empty".into(),
        ));
    }

    let mut file_reader = if let Some(local_path) = &input.local_path {
        Some(tokio::fs::File::open(local_path).await.map_err(|e| {
            BackendError::Internal(format!(
                "failed to read local file {}: {e}",
                local_path.display()
            ))
        })?)
    } else if input.data.is_none() {
        return Err(BackendError::Validation(
            "upload requires either local_path or data".into(),
        ));
    } else {
        None
    };
    let memory_bytes = input.data.clone().unwrap_or_default();
    let total: u64 = if let Some(reader) = file_reader.as_mut() {
        reader
            .metadata()
            .await
            .map_err(|e| BackendError::Internal(format!("failed reading upload metadata: {e}")))?
            .len()
    } else {
        memory_bytes.len() as u64
    };

    let local_name = input
        .local_name
        .or_else(|| {
            input
                .local_path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| {
            remote_path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("upload.bin")
                .to_string()
        });

    let transfer_id = uuid::Uuid::new_v4().to_string();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    core.transfer_cancels
        .insert(transfer_id.clone(), cancel_flag.clone());

    let mut rec = FileTransferRecord {
        id: transfer_id.clone(),
        shell_id: input.shell_id.clone(),
        direction: "upload".to_string(),
        remote_path: remote_path.clone(),
        local_name,
        bytes_done: 0,
        bytes_total: total,
        status: "running".to_string(),
        error: None,
        updated_at_ms: now_ms(),
    };
    core.transfers.insert(transfer_id.clone(), rec.clone());
    core.emit(BackendEvent::FileTransferProgress(rec.clone()));

    let chunk_size = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        st.get_shell(&input.shell_id, &core.vault)?
            .map(|p| p.chunk.upload_bytes.max(1))
            .unwrap_or(512 * 1024)
    };
    let session = core.session(&input.shell_id)?;

    let mut offset = 0u64;
    let mut chunk_idx = 0usize;
    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            rec.status = "cancelled".to_string();
            rec.updated_at_ms = now_ms();
            core.transfers.insert(transfer_id.clone(), rec.clone());
            core.transfer_cancels.remove(&transfer_id);
            core.emit(BackendEvent::FileTransferProgress(rec.clone()));
            return Ok(rec);
        }

        let chunk: Vec<u8> = if let Some(reader) = file_reader.as_mut() {
            let mut buf = vec![0u8; chunk_size];
            let mut filled = 0usize;
            while filled < chunk_size {
                let n = reader.read(&mut buf[filled..]).await.map_err(|e| {
                    BackendError::Internal(format!("failed reading upload file: {e}"))
                })?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            buf.truncate(filled);
            buf
        } else {
            let start = offset as usize;
            if start >= memory_bytes.len() {
                Vec::new()
            } else {
                let end = (start + chunk_size).min(memory_bytes.len());
                memory_bytes[start..end].to_vec()
            }
        };
        if chunk.is_empty() {
            break;
        }
        let part = b64_encode(&chunk);
        let op = if chunk_idx == 0 {
            Operation::FileWrite {
                path: remote_path.clone(),
                data_b64: part,
            }
        } else {
            // Subsequent chunks append so multi-chunk uploads concatenate cleanly.
            Operation::ModuleInvoke {
                module: "filemanager".to_string(),
                params_json: json!({
                    "method": "write",
                    "args": {
                        "path": remote_path.as_str(),
                        "data": part,
                        "append": true,
                        "base64": true,
                    }
                })
                .to_string(),
            }
        };

        if let Err(e) = session.execute(op).await {
            rec.status = "failed".to_string();
            rec.error = Some(e.to_string());
            rec.updated_at_ms = now_ms();
            core.transfers.insert(transfer_id.clone(), rec.clone());
            core.transfer_cancels.remove(&transfer_id);
            core.emit(BackendEvent::FileTransferProgress(rec.clone()));
            return Err(BackendError::from(e));
        }

        chunk_idx += 1;
        offset += chunk.len() as u64;
        rec.bytes_done = offset;
        rec.updated_at_ms = now_ms();
        core.transfers.insert(transfer_id.clone(), rec.clone());
        core.emit(BackendEvent::FileTransferProgress(rec.clone()));
        if offset >= total {
            break;
        }
    }

    rec.status = "done".to_string();
    rec.updated_at_ms = now_ms();
    core.transfers.insert(transfer_id.clone(), rec.clone());
    core.transfer_cancels.remove(&transfer_id);
    core.emit(BackendEvent::FileTransferProgress(rec.clone()));
    core.audit(
        &actor.username,
        Some(&input.shell_id),
        "file.upload",
        None,
        "ok",
        Some(&remote_path),
    );
    Ok(rec)
}

pub(crate) async fn download_file(
    core: &BackendCore,
    id: &str,
    remote_path: &str,
    save_to: Option<PathBuf>,
) -> BackendResult<FileDownloadResult> {
    let actor = require_auth(core)?;
    let remote_path = normalize_remote_path(remote_path);
    if remote_path.is_empty() {
        return Err(BackendError::Validation(
            "remote_path cannot be empty".into(),
        ));
    }
    let transfer_id = uuid::Uuid::new_v4().to_string();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    core.transfer_cancels
        .insert(transfer_id.clone(), cancel_flag.clone());

    let local_name = save_to
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            remote_path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("download.bin")
                .to_string()
        });

    let mut rec = FileTransferRecord {
        id: transfer_id.clone(),
        shell_id: id.to_string(),
        direction: "download".to_string(),
        remote_path: remote_path.clone(),
        local_name,
        bytes_done: 0,
        bytes_total: 0,
        status: "running".to_string(),
        error: None,
        updated_at_ms: now_ms(),
    };
    core.transfers.insert(transfer_id.clone(), rec.clone());
    core.emit(BackendEvent::FileTransferProgress(rec.clone()));

    let session = core.session(id)?;
    let chunk_size = session.client.profile.chunk.download_bytes.max(1) as u64;

    let mut out_file = if let Some(dest) = &save_to {
        if let Some(parent) = dest.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        Some(tokio::fs::File::create(dest).await.map_err(|e| {
            BackendError::Internal(format!("failed creating {}: {e}", dest.display()))
        })?)
    } else {
        None
    };
    let mut collected: Vec<u8> = Vec::new();
    let mut offset = 0u64;
    let mut total_size = 0usize;
    let mut first = invoke_filemanager_read(&session, &remote_path, 0, chunk_size, false).await?;

    if first.is_some() {
        // Ranged/chunked download path (self-developed runtime): stream chunk by chunk.
        loop {
            if cancel_flag.load(Ordering::Relaxed) {
                rec.status = "cancelled".to_string();
                rec.updated_at_ms = now_ms();
                core.transfers.insert(transfer_id.clone(), rec);
                core.transfer_cancels.remove(&transfer_id);
                return Err(BackendError::Cancelled("download cancelled".into()));
            }
            let (chunk, total, _) = match first.take() {
                Some(v) => v,
                None => {
                    match invoke_filemanager_read(&session, &remote_path, offset, chunk_size, false)
                        .await?
                    {
                        Some(v) => v,
                        None => break,
                    }
                }
            };
            total_size = total;
            if chunk.is_empty() {
                break;
            }
            if let Some(f) = out_file.as_mut() {
                f.write_all(&chunk).await.map_err(|e| {
                    BackendError::Internal(format!("failed writing download file: {e}"))
                })?;
            } else {
                collected.extend_from_slice(&chunk);
            }
            offset += chunk.len() as u64;
            rec.bytes_done = offset;
            rec.bytes_total = total_size as u64;
            rec.updated_at_ms = now_ms();
            core.transfers.insert(transfer_id.clone(), rec.clone());
            core.emit(BackendEvent::FileTransferProgress(rec.clone()));
            if offset >= total_size as u64 {
                break;
            }
        }
    } else {
        // Fallback: single full read (legacy drivers / test mock).
        let file_res = read_file(core, id, &remote_path).await?;
        total_size = file_res.data.len();
        if let Some(f) = out_file.as_mut() {
            f.write_all(&file_res.data).await.map_err(|e| {
                BackendError::Internal(format!("failed writing download file: {e}"))
            })?;
        } else {
            collected.extend_from_slice(&file_res.data);
        }
        offset = total_size as u64;
        rec.bytes_done = offset;
        rec.bytes_total = total_size as u64;
    }
    if let Some(f) = out_file.as_mut() {
        let _ = f.flush().await;
    }
    if cancel_flag.load(Ordering::Relaxed) {
        rec.status = "cancelled".to_string();
        rec.updated_at_ms = now_ms();
        core.transfers.insert(transfer_id.clone(), rec);
        core.transfer_cancels.remove(&transfer_id);
        return Err(BackendError::Cancelled("download cancelled".into()));
    }
    rec.status = "done".to_string();
    rec.updated_at_ms = now_ms();
    core.transfers.insert(transfer_id.clone(), rec.clone());
    core.transfer_cancels.remove(&transfer_id);
    core.emit(BackendEvent::FileTransferProgress(rec.clone()));
    core.audit(
        &actor.username,
        Some(id),
        "file.download",
        None,
        "ok",
        Some(&remote_path),
    );
    Ok(FileDownloadResult {
        transfer: rec,
        path: remote_path,
        data: if save_to.is_some() {
            None
        } else {
            Some(collected)
        },
        saved_to: save_to,
        size: total_size,
    })
}

pub(crate) async fn mkdir(core: &BackendCore, id: &str, path: &str) -> BackendResult<()> {
    let actor = require_write(core)?;
    let target = normalize_remote_path(path);
    if target.is_empty() {
        return Err(BackendError::Validation("path cannot be empty".into()));
    }
    let session = core.session(id)?;
    session
        .execute(Operation::FileMkdir {
            path: target.clone(),
        })
        .await?;
    core.audit(
        &actor.username,
        Some(id),
        "file.mkdir",
        None,
        "ok",
        Some(&target),
    );
    Ok(())
}

pub(crate) async fn delete_file(core: &BackendCore, id: &str, path: &str) -> BackendResult<()> {
    let actor = require_write(core)?;
    let target = normalize_remote_path(path);
    if target.is_empty() {
        return Err(BackendError::Validation("path cannot be empty".into()));
    }
    let session = core.session(id)?;
    session
        .execute(Operation::FileDelete {
            path: target.clone(),
        })
        .await?;
    core.audit(
        &actor.username,
        Some(id),
        "file.delete",
        None,
        "ok",
        Some(&target),
    );
    Ok(())
}

pub(crate) fn list_transfers(core: &BackendCore) -> BackendResult<Vec<FileTransferRecord>> {
    let _ = require_auth(core)?;
    let mut items: Vec<FileTransferRecord> =
        core.transfers.iter().map(|e| e.value().clone()).collect();
    items.sort_by_key(|a| std::cmp::Reverse(a.updated_at_ms));
    Ok(items)
}

pub(crate) fn cancel_transfer(core: &BackendCore, transfer_id: &str) -> BackendResult<()> {
    let _ = require_write(core)?;
    if let Some(flag) = core.transfer_cancels.get(transfer_id) {
        flag.store(true, Ordering::Relaxed);
        return Ok(());
    }
    if let Some(mut rec) = core.transfers.get_mut(transfer_id) {
        if rec.status == "running" || rec.status == "queued" {
            rec.status = "cancelled".to_string();
            rec.updated_at_ms = now_ms();
            core.emit(BackendEvent::FileTransferProgress(rec.clone()));
            return Ok(());
        }
    }
    Err(BackendError::NotFound(format!(
        "active transfer not found: {transfer_id}"
    )))
}

// ---------------------------------------------------------------------------
// Zip inspection / compress / extract
// ---------------------------------------------------------------------------

/// Parse PKZIP central directory entries directly from zip bytes as a fallback when no
/// remote `zip_list` module exists on the target runtime.
pub(crate) fn parse_zip_central_directory(bytes: &[u8]) -> Option<Vec<Value>> {
    // End of central directory signature: 0x06054b50 ("PK\x05\x06")
    if bytes.len() < 22 {
        return None;
    }
    let min_offset = bytes.len().saturating_sub(65_557);
    let mut eocd_pos = None;
    for i in (min_offset..=bytes.len() - 22).rev() {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd_pos = Some(i);
            break;
        }
    }
    let eocd = eocd_pos?;
    let total_entries = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;

    let mut pos = cd_offset;
    let mut out = Vec::new();
    for _ in 0..total_entries {
        if pos + 46 > bytes.len() || bytes[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        let method = u16::from_le_bytes([bytes[pos + 10], bytes[pos + 11]]);
        let compressed_size = u32::from_le_bytes([
            bytes[pos + 20],
            bytes[pos + 21],
            bytes[pos + 22],
            bytes[pos + 23],
        ]);
        let size = u32::from_le_bytes([
            bytes[pos + 24],
            bytes[pos + 25],
            bytes[pos + 26],
            bytes[pos + 27],
        ]);
        let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 30], bytes[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[pos + 32], bytes[pos + 33]]) as usize;
        let name_start = pos + 46;
        let name_end = name_start + name_len;
        if name_end > bytes.len() {
            break;
        }
        let name = String::from_utf8_lossy(&bytes[name_start..name_end]).into_owned();
        out.push(json!({
            "name": name,
            "size": size,
            "compressed": compressed_size,
            "method": method,
        }));
        pos = name_end + extra_len + comment_len;
    }
    Some(out)
}

pub(crate) async fn zip_list(
    core: &BackendCore,
    shell_id: &str,
    archive_path: &str,
) -> BackendResult<Value> {
    let actor = require_auth(core)?;
    let archive_path = normalize_remote_path(archive_path);
    if archive_path.is_empty() {
        return Err(BackendError::Validation(
            "archive_path cannot be empty".into(),
        ));
    }
    let session = core.session(shell_id)?;
    let params_json = json!({ "path": archive_path.as_str() }).to_string();
    match session
        .execute(Operation::ModuleInvoke {
            module: "zip_list".to_string(),
            params_json,
        })
        .await
    {
        Ok(res) => Ok(operation_result_to_value(res)),
        Err(ws_core::WsError::NotFound(_)) => {
            let file = read_file(core, shell_id, &archive_path).await?;
            let entries = parse_zip_central_directory(&file.data).ok_or_else(|| {
                BackendError::Validation(format!("{archive_path} is not a valid PKZIP archive"))
            })?;
            core.audit(
                &actor.username,
                Some(shell_id),
                "zip.list",
                None,
                "ok",
                Some(&archive_path),
            );
            Ok(json!({ "archive": archive_path, "entries": entries }))
        }
        Err(e) => Err(BackendError::from(e)),
    }
}

pub(crate) async fn zip_compress(
    core: &BackendCore,
    shell_id: &str,
    source_path: &str,
    archive_path: &str,
    compression_level: u8,
) -> BackendResult<Value> {
    let actor = require_write(core)?;
    let source_path = normalize_remote_path(source_path);
    let archive_path = normalize_remote_path(archive_path);
    if source_path.is_empty() || archive_path.is_empty() {
        return Err(BackendError::Validation(
            "source_path and archive_path cannot be empty".into(),
        ));
    }
    let session = core.session(shell_id)?;
    let params_json = json!({
        "sourcePath": source_path.as_str(),
        "archivePath": archive_path.as_str(),
        "compressionLevel": compression_level.min(9),
    })
    .to_string();
    let res = session
        .execute(Operation::ModuleInvoke {
            module: "zip_compress".to_string(),
            params_json,
        })
        .await?;
    core.audit(
        &actor.username,
        Some(shell_id),
        "zip.compress",
        None,
        "ok",
        Some(&archive_path),
    );
    Ok(operation_result_to_value(res))
}

pub(crate) async fn zip_extract(
    core: &BackendCore,
    shell_id: &str,
    archive_path: &str,
    dest_path: &str,
) -> BackendResult<Value> {
    let actor = require_write(core)?;
    let archive_path = normalize_remote_path(archive_path);
    let dest_path = normalize_remote_path(dest_path);
    if archive_path.is_empty() || dest_path.is_empty() {
        return Err(BackendError::Validation(
            "archive_path and dest_path cannot be empty".into(),
        ));
    }
    let session = core.session(shell_id)?;
    let params_json = json!({
        "archivePath": archive_path.as_str(),
        "destPath": dest_path.as_str(),
    })
    .to_string();
    let res = session
        .execute(Operation::ModuleInvoke {
            module: "zip_extract".to_string(),
            params_json,
        })
        .await?;
    core.audit(
        &actor.username,
        Some(shell_id),
        "zip.extract",
        None,
        "ok",
        Some(&archive_path),
    );
    Ok(operation_result_to_value(res))
}
