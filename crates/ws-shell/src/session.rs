use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use tokio::sync::Mutex;

use ws_core::model::ShellProfile;
use ws_core::{Result, WsError};
use ws_traffic::TrafficCodec;
use ws_transport::RequestChannel;

use ws_runtime::{BasicInfo, Operation, OperationResult, RuntimeDriver, ShellClient};

/// Stateful wrapper around one target shell.
///
/// Initialization (`ensure`) is serialized with an async mutex; the `BasicInfo`
/// snapshot is cached after the first successful `Test` operation.
pub struct ShellSession {
    pub id: String,
    pub client: Arc<ShellClient>,
    driver: Arc<dyn RuntimeDriver>,
    init_lock: Mutex<()>,
    basic: Mutex<Option<BasicInfo>>,
}

impl ShellSession {
    pub fn new(
        profile: ShellProfile,
        codec: Arc<dyn TrafficCodec>,
        channel: Arc<dyn RequestChannel>,
        driver: Arc<dyn RuntimeDriver>,
    ) -> Self {
        let id = profile.id.clone();
        let client = Arc::new(ShellClient::new(profile, codec, channel));
        Self {
            id,
            client,
            driver,
            init_lock: Mutex::new(()),
            basic: Mutex::new(None),
        }
    }

    pub fn is_initialized(&self) -> bool {
        self.basic.try_lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Ensure the session is initialized (idempotent, serialized).
    pub async fn ensure(&self) -> Result<BasicInfo> {
        if let Some(b) = self.basic.lock().await.as_ref() {
            return Ok(b.clone());
        }
        let _guard = self.init_lock.lock().await;
        if let Some(b) = self.basic.lock().await.as_ref() {
            return Ok(b.clone());
        }
        let result = self.execute(Operation::Info).await?;
        let info = match result {
            OperationResult::Basic(b) => b,
            other => {
                return Err(WsError::Session(format!(
                    "unexpected test result from {}: {other:?}",
                    self.id
                )))
            }
        };
        *self.basic.lock().await = Some(info.clone());
        Ok(info)
    }

    pub async fn execute(&self, op: Operation) -> Result<OperationResult> {
        self.driver.execute(&self.client, op).await
    }

    pub async fn cmd(&self, command: &str) -> Result<String> {
        match self
            .execute(Operation::Cmd {
                command: command.to_string(),
            })
            .await?
        {
            OperationResult::Cmd { stdout, .. } => Ok(stdout),
            other => Err(WsError::Session(format!(
                "unexpected cmd result: {other:?}"
            ))),
        }
    }

    /// Drop cached initialization state (next call re-initializes).
    pub async fn invalidate(&self) {
        *self.basic.lock().await = None;
    }
}

/// Concurrent pool of sessions with idle TTL tracking.
pub struct SessionManager {
    sessions: DashMap<String, Arc<ShellSession>>,
    last_access: DashMap<String, Instant>,
    idle_ttl: Duration,
}

impl SessionManager {
    pub fn new(idle_ttl: Duration) -> Self {
        Self {
            sessions: DashMap::new(),
            last_access: DashMap::new(),
            idle_ttl,
        }
    }

    pub fn insert(&self, session: Arc<ShellSession>) {
        let id = session.id.clone();
        self.last_access.insert(id.clone(), Instant::now());
        self.sessions.insert(id, session);
    }

    pub fn get(&self, id: &str) -> Option<Arc<ShellSession>> {
        let s = self.sessions.get(id).map(|e| e.value().clone())?;
        self.last_access.insert(id.to_string(), Instant::now());
        Some(s)
    }

    pub fn remove(&self, id: &str) -> bool {
        self.last_access.remove(id);
        self.sessions.remove(id).is_some()
    }

    pub async fn ensure(&self, id: &str) -> Result<BasicInfo> {
        let s = self
            .get(id)
            .ok_or_else(|| WsError::NotFound(format!("session not found: {id}")))?;
        s.ensure().await
    }

    /// Remove and return sessions idle for longer than `idle_ttl`.
    pub fn evict_idle(&self) -> Vec<String> {
        let now = Instant::now();
        let expired: Vec<String> = self
            .last_access
            .iter()
            .filter(|e| now.duration_since(*e.value()) > self.idle_ttl)
            .map(|e| e.key().clone())
            .collect();
        for id in &expired {
            self.last_access.remove(id);
            self.sessions.remove(id);
        }
        expired
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
}
