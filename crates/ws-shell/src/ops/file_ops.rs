//! High-level file operations built on top of [`ShellSession`] and `ws_runtime::Operation`.

use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::{Result, WsError};
use ws_runtime::{FileEntry, Operation, OperationResult};

use crate::session::ShellSession;

/// Default raw-byte chunk size (64 KiB) used for chunked file transfers.
pub const DEFAULT_CHUNK_SIZE: usize = 64 * 1024;

/// List directory entries under `path`.
pub async fn list_dir(session: &ShellSession, path: &str) -> Result<Vec<FileEntry>> {
    match session
        .execute(Operation::FileList {
            path: path.to_string(),
        })
        .await?
    {
        OperationResult::Files(entries) => Ok(entries),
        other => Err(WsError::Session(format!(
            "unexpected file_list result: {other:?}"
        ))),
    }
}

/// Read a remote file and return its base64-encoded contents.
pub async fn read_file_b64(session: &ShellSession, path: &str) -> Result<String> {
    match session
        .execute(Operation::FileRead {
            path: path.to_string(),
        })
        .await?
    {
        OperationResult::FileData { data_b64 } => Ok(data_b64),
        other => Err(WsError::Session(format!(
            "unexpected file_read result: {other:?}"
        ))),
    }
}

/// Read a remote file and return its decoded raw bytes.
pub async fn read_file_bytes(session: &ShellSession, path: &str) -> Result<Vec<u8>> {
    let data_b64 = read_file_b64(session, path).await?;
    b64_decode(&data_b64)
}

/// Write base64-encoded contents to a remote file (overwriting any existing file).
pub async fn write_file_b64(session: &ShellSession, path: &str, data_b64: &str) -> Result<()> {
    match session
        .execute(Operation::FileWrite {
            path: path.to_string(),
            data_b64: data_b64.to_string(),
        })
        .await?
    {
        OperationResult::Ok => Ok(()),
        other => Err(WsError::Session(format!(
            "unexpected file_write result: {other:?}"
        ))),
    }
}

/// Write raw bytes to a remote file (base64-encoded over `Operation::FileWrite`).
pub async fn write_file_bytes(session: &ShellSession, path: &str, data: &[u8]) -> Result<()> {
    write_file_b64(session, path, &b64_encode(data)).await
}

/// Create a remote directory at `path`.
pub async fn mkdir(session: &ShellSession, path: &str) -> Result<()> {
    match session
        .execute(Operation::FileMkdir {
            path: path.to_string(),
        })
        .await?
    {
        OperationResult::Ok => Ok(()),
        other => Err(WsError::Session(format!(
            "unexpected file_mkdir result: {other:?}"
        ))),
    }
}

/// Delete a remote file or directory at `path`.
pub async fn delete_file(session: &ShellSession, path: &str) -> Result<()> {
    match session
        .execute(Operation::FileDelete {
            path: path.to_string(),
        })
        .await?
    {
        OperationResult::Ok => Ok(()),
        other => Err(WsError::Session(format!(
            "unexpected file_delete result: {other:?}"
        ))),
    }
}

/// Decode `data_b64` and split the raw bytes into `chunk_size`-byte chunks,
/// returning each chunk independently base64-encoded.
pub fn split_b64_chunks(data_b64: &str, chunk_size: usize) -> Result<Vec<String>> {
    if chunk_size == 0 {
        return Err(WsError::Validation(
            "chunk_size must be greater than 0".into(),
        ));
    }
    let raw = b64_decode(data_b64)?;
    Ok(raw.chunks(chunk_size).map(b64_encode).collect())
}

/// Decode and concatenate a sequence of base64-encoded byte chunks into a single
/// canonical base64 string.
pub fn join_b64_chunks(chunks: &[String]) -> Result<String> {
    let mut assembled = Vec::new();
    for chunk in chunks {
        let bytes = b64_decode(chunk)?;
        assembled.extend_from_slice(&bytes);
    }
    Ok(b64_encode(&assembled))
}

/// Upload base64-encoded file data to `path` using a `chunk_size`-byte chunking plan.
///
/// Because `ws_runtime::Operation::FileWrite` currently does not carry an `append`
/// flag (every `FileWrite` overwrites `path`), issuing separate `FileWrite` calls for
/// each chunk would truncate earlier chunks on overwrite-only drivers (`JsonDriver`).
/// Instead, this function validates and slices the decoded bytes
/// into `chunk_size` base64 chunks, reassembles the full payload to preserve exact
/// byte semantics, and commits it with a single `Operation::FileWrite`. Once
/// `Operation::FileWrite` adds native append support, each chunk can be streamed
/// sequentially (first chunk non-append, subsequent chunks append) without changing
/// this signature.
///
/// Returns the total number of raw bytes written.
pub async fn upload_file_chunked(
    session: &ShellSession,
    path: &str,
    data_b64: &str,
    chunk_size: usize,
) -> Result<usize> {
    if chunk_size == 0 {
        return Err(WsError::Validation(
            "chunk_size must be greater than 0".into(),
        ));
    }
    let raw = b64_decode(data_b64)?;
    let total_bytes = raw.len();
    let chunks: Vec<String> = raw.chunks(chunk_size).map(b64_encode).collect();
    let assembled_b64 = join_b64_chunks(&chunks)?;
    write_file_b64(session, path, &assembled_b64).await?;
    Ok(total_bytes)
}

/// Download a remote file and return its contents sliced into `chunk_size`-byte
/// base64-encoded chunks.
///
/// Note: `ws_runtime::Operation::FileRead` currently reads the entire file in a
/// single request (no offset/length parameters). The returned payload is validated
/// and partitioned into `chunk_size`-byte chunks locally so callers can adopt a
/// uniform chunked transfer interface.
pub async fn download_file_chunks(
    session: &ShellSession,
    path: &str,
    chunk_size: usize,
) -> Result<Vec<String>> {
    if chunk_size == 0 {
        return Err(WsError::Validation(
            "chunk_size must be greater than 0".into(),
        ));
    }
    let data_b64 = read_file_b64(session, path).await?;
    split_b64_chunks(&data_b64, chunk_size)
}

/// Download a remote file via [`download_file_chunks`] and reassemble the chunks
/// into a single canonical base64 string.
pub async fn download_file_chunked(
    session: &ShellSession,
    path: &str,
    chunk_size: usize,
) -> Result<String> {
    let chunks = download_file_chunks(session, path, chunk_size).await?;
    join_b64_chunks(&chunks)
}
