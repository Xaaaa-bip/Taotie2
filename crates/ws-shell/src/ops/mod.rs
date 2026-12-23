//! High-level business operation wrappers over [`crate::ShellSession`].
//!
//! Organized by domain per `docs/PROJECT_TREE.md` §3.6:
//! - [`file_ops`]: directory listing, file read/write/mkdir/delete, and chunked transfer helpers.
//! - [`shell_ops`]: connectivity test, host info, command execution, netstat, and module invocation.
//! - [`tunnel_ops`]: generic byte-stream tunnel handle and placeholder send/recv interface.

pub mod file_ops;
pub mod shell_ops;
pub mod tunnel_ops;

pub use file_ops::{
    delete_file, download_file_chunked, download_file_chunks, join_b64_chunks, list_dir, mkdir,
    read_file_b64, read_file_bytes, split_b64_chunks, upload_file_chunked, write_file_b64,
    write_file_bytes, DEFAULT_CHUNK_SIZE,
};
pub use shell_ops::{cmd, cmd_stdout, ensure_info, info, invoke_module, netstat, test};
pub use tunnel_ops::{
    close_tunnel, open_tunnel, recv_bytes, send_bytes, TunnelConfig, TunnelHandle, TunnelState,
};
