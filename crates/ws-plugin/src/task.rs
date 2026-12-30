//! Async task manager with output paging and cancellation.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use ws_core::{Result, WsError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskStatus {
    pub id: String,
    pub kind: String,
    pub shell_id: Option<String>,
    pub state: TaskState,
    pub created_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub progress_done: u64,
    pub progress_total: Option<u64>,
    pub message: String,
    pub pages: usize,
    pub total_chars: usize,
    pub error: Option<String>,
    pub preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskPage {
    pub id: String,
    pub page: usize,
    pub pages: usize,
    pub content: String,
    pub state: TaskState,
}

pub(crate) struct TaskSlot {
    pub(crate) status: Mutex<TaskStatus>,
    pub(crate) pages: Mutex<Vec<String>>,
    pub(crate) cancel: AtomicBool,
}

/// Handle given to running tasks for progress reporting and cancellation checks.
#[derive(Clone)]
pub struct TaskHandle {
    slot: Arc<TaskSlot>,
}

impl TaskHandle {
    fn new(slot: Arc<TaskSlot>) -> Self {
        Self { slot }
    }

    /// A detached handle not registered with any `TaskManager` (sync execution).
    pub fn detached() -> Self {
        Self::new(Arc::new(TaskSlot {
            status: Mutex::new(TaskStatus {
                id: String::new(),
                kind: String::new(),
                shell_id: None,
                state: TaskState::Running,
                created_at_ms: 0,
                finished_at_ms: None,
                progress_done: 0,
                progress_total: None,
                message: String::new(),
                pages: 0,
                total_chars: 0,
                error: None,
                preview: None,
            }),
            pages: Mutex::new(Vec::new()),
            cancel: AtomicBool::new(false),
        }))
    }

    pub fn progress(&self, done: u64, total: Option<u64>, msg: &str) {
        if let Ok(mut st) = self.slot.status.lock() {
            st.progress_done = done;
            st.progress_total = total;
            st.message = msg.to_string();
        }
    }

    pub fn cancelled(&self) -> bool {
        self.slot.cancel.load(Ordering::Relaxed)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled()
    }
}

pub struct TaskManager {
    tasks: DashMap<String, Arc<TaskSlot>>,
    ttl: Duration,
    page_size: usize,
    next_id: AtomicU64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl TaskManager {
    pub fn new(ttl: Duration, page_size: usize) -> Self {
        Self {
            tasks: DashMap::new(),
            ttl,
            page_size: page_size.max(1),
            next_id: AtomicU64::new(1),
        }
    }

    pub fn page_size(&self) -> usize {
        self.page_size
    }

    /// Spawn a background task. `f` receives a task handle and returns JSON-serializable output.
    pub fn spawn_with<F, Fut>(&self, kind: &str, shell_id: Option<String>, f: F) -> String
    where
        F: FnOnce(TaskHandle) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        let id = format!("task-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let slot = Arc::new(TaskSlot {
            status: Mutex::new(TaskStatus {
                id: id.clone(),
                kind: kind.to_string(),
                shell_id,
                state: TaskState::Queued,
                created_at_ms: now_ms(),
                finished_at_ms: None,
                progress_done: 0,
                progress_total: None,
                message: String::new(),
                pages: 0,
                total_chars: 0,
                error: None,
                preview: None,
            }),
            pages: Mutex::new(Vec::new()),
            cancel: AtomicBool::new(false),
        });
        self.tasks.insert(id.clone(), slot.clone());
        let page_size = self.page_size;
        tokio::spawn(async move {
            if let Ok(mut st) = slot.status.lock() {
                st.state = TaskState::Running;
            }
            let handle = TaskHandle::new(slot.clone());
            let result = f(handle.clone()).await;
            let was_cancelled = slot.cancel.load(Ordering::Relaxed);
            let (pages, total_chars, preview, error) = match result {
                Ok(value) => {
                    let text = match &value {
                        Value::String(s) => s.clone(),
                        other => serde_json::to_string(other).unwrap_or_default(),
                    };
                    let total = text.chars().count();
                    let mut pages = Vec::new();
                    let mut preview = None;
                    if total <= page_size {
                        preview = Some(text);
                    } else {
                        let chars: Vec<char> = text.chars().collect();
                        for chunk in chars.chunks(page_size) {
                            pages.push(chunk.iter().collect::<String>());
                        }
                    }
                    (pages, total, preview, None)
                }
                Err(e) => (Vec::new(), 0, None, Some(e.to_string())),
            };
            let page_count = pages.len();
            *slot.pages.lock().unwrap() = pages;
            if let Ok(mut st) = slot.status.lock() {
                st.finished_at_ms = Some(now_ms());
                st.pages = page_count;
                st.total_chars = total_chars;
                st.preview = preview;
                st.error = error;
                st.state = if was_cancelled {
                    TaskState::Cancelled
                } else if st.error.is_some() {
                    TaskState::Failed
                } else {
                    TaskState::Done
                };
            }
        });
        id
    }

    pub fn status(&self, id: &str) -> Option<TaskStatus> {
        self.tasks
            .get(id)
            .and_then(|slot| slot.status.lock().ok().map(|s| s.clone()))
    }

    pub fn page(&self, id: &str, page: usize) -> Result<TaskPage> {
        let slot = self
            .tasks
            .get(id)
            .ok_or_else(|| WsError::NotFound(format!("task not found: {id}")))?;
        let pages = slot.pages.lock().unwrap();
        let status = slot.status.lock().unwrap().clone();
        if pages.is_empty() {
            if let Some(preview) = status.preview.clone() {
                if page == 0 {
                    return Ok(TaskPage {
                        id: id.to_string(),
                        page: 0,
                        pages: 1,
                        content: preview,
                        state: status.state,
                    });
                }
            }
            return Err(WsError::NotFound(format!("task {id} has no page {page}")));
        }
        let content = pages
            .get(page)
            .cloned()
            .ok_or_else(|| WsError::NotFound(format!("task {id} page {page} out of range")))?;
        Ok(TaskPage {
            id: id.to_string(),
            page,
            pages: pages.len(),
            content,
            state: status.state,
        })
    }

    pub fn cancel(&self, id: &str) -> bool {
        if let Some(slot) = self.tasks.get(id) {
            slot.cancel.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    pub fn list(&self) -> Vec<TaskStatus> {
        let mut out: Vec<TaskStatus> = self
            .tasks
            .iter()
            .filter_map(|e| e.value().status.lock().ok().map(|s| s.clone()))
            .collect();
        out.sort_by_key(|t| std::cmp::Reverse(t.created_at_ms));
        out
    }

    /// Remove finished tasks older than the TTL; returns the number evicted.
    pub fn evict_expired(&self) -> usize {
        let now = now_ms();
        let ttl_ms = self.ttl.as_millis() as u64;
        let expired: Vec<String> = self
            .tasks
            .iter()
            .filter_map(|e| {
                let st = e.value().status.lock().ok()?;
                let finished = st.finished_at_ms?;
                if now.saturating_sub(finished) > ttl_ms {
                    Some(e.key().clone())
                } else {
                    None
                }
            })
            .collect();
        let n = expired.len();
        for id in expired {
            self.tasks.remove(&id);
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn task_lifecycle_and_paging() {
        let mgr = TaskManager::new(Duration::from_secs(60), 10);
        let id = mgr.spawn_with("demo", Some("s1".into()), |handle| async move {
            handle.progress(1, Some(2), "half");
            Ok(Value::String("abcdefghijklmnopqrstuvwxyz".into()))
        });
        // Wait for completion.
        for _ in 0..100 {
            if mgr.status(&id).unwrap().state == TaskState::Done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let st = mgr.status(&id).unwrap();
        assert_eq!(st.state, TaskState::Done);
        assert_eq!(st.pages, 3);
        assert_eq!(st.total_chars, 26);
        assert_eq!(mgr.page(&id, 0).unwrap().content, "abcdefghij");
        assert_eq!(mgr.page(&id, 2).unwrap().content, "uvwxyz");
        assert!(mgr.page(&id, 3).is_err());
        assert_eq!(mgr.list().len(), 1);
    }

    #[tokio::test]
    async fn task_failure_and_cancel() {
        let mgr = TaskManager::new(Duration::from_secs(60), 100);
        let id = mgr.spawn_with("fail", None, |_h| async move {
            Err(WsError::Session("boom".into()))
        });
        for _ in 0..100 {
            if mgr.status(&id).unwrap().state == TaskState::Failed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let st = mgr.status(&id).unwrap();
        assert_eq!(st.state, TaskState::Failed);
        assert!(st.error.unwrap().contains("boom"));

        let id2 = mgr.spawn_with("wait", None, |handle| async move {
            loop {
                if handle.cancelled() {
                    return Ok(Value::Null);
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        assert!(mgr.cancel(&id2));
        for _ in 0..100 {
            if mgr.status(&id2).unwrap().state == TaskState::Cancelled {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(mgr.status(&id2).unwrap().state, TaskState::Cancelled);
    }

    #[test]
    fn evict_expired_removes_old() {
        let mgr = TaskManager::new(Duration::from_millis(0), 100);
        // Insert a finished task manually.
        let now = now_ms();
        let slot = Arc::new(TaskSlot {
            status: Mutex::new(TaskStatus {
                id: "old".into(),
                kind: "k".into(),
                shell_id: None,
                state: TaskState::Done,
                created_at_ms: now,
                finished_at_ms: Some(now.saturating_sub(1000)),
                progress_done: 0,
                progress_total: None,
                message: String::new(),
                pages: 0,
                total_chars: 0,
                error: None,
                preview: None,
            }),
            pages: Mutex::new(Vec::new()),
            cancel: AtomicBool::new(false),
        });
        mgr.tasks.insert("old".into(), slot);
        assert_eq!(mgr.evict_expired(), 1);
        assert!(mgr.status("old").is_none());
    }
}
