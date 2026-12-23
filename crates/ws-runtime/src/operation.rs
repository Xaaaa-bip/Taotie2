use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasicInfo {
    pub os: String,
    pub user: String,
    pub arch: String,
    pub hostname: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Modification time as Unix epoch seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<i64>,
    /// Formatted modification time (`yyyy-MM-dd HH:mm:ss`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
    /// Permission letters (e.g. `RW`, `RWX`, `F`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
}

/// Language-neutral operation issued to a runtime driver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Test,
    Info,
    Cmd {
        command: String,
    },
    Netstat,
    FileList {
        path: String,
    },
    FileRead {
        path: String,
    },
    FileWrite {
        path: String,
        data_b64: String,
    },
    FileMkdir {
        path: String,
    },
    FileDelete {
        path: String,
    },
    /// Invoke a runtime module (database proxy, tunnel, code runner, ...) with a JSON payload.
    ModuleInvoke {
        module: String,
        params_json: String,
    },
}

/// Result of an `Operation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationResult {
    Basic(BasicInfo),
    Cmd { exit_code: i32, stdout: String },
    Files(Vec<FileEntry>),
    FileData { data_b64: String },
    Text { text: String },
    Json { json: String },
    Ok,
}

impl OperationResult {
    pub fn into_stdout(self) -> Option<String> {
        match self {
            OperationResult::Cmd { stdout, .. } => Some(stdout),
            _ => None,
        }
    }

    pub fn into_text(self) -> Option<String> {
        match self {
            OperationResult::Text { text } => Some(text),
            OperationResult::Cmd { stdout, .. } => Some(stdout),
            OperationResult::Json { json } => Some(json),
            _ => None,
        }
    }
}
