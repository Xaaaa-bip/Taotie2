//! Shell profile CRUD (SecretBox encrypted SQLite storage), connectivity test, and note management.

use std::sync::Arc;
use std::time::Instant;

use ws_shell::build_session;
use ws_traffic::C2Profile;

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    BackendError, BackendEvent, BackendResult, PublicShellProfile, ShellProfile, ShellTestResult,
};

fn merge_existing_secrets(
    st: &ws_storage::Storage,
    vault: &ws_core::crypto::SecretBox,
    profile: &mut ShellProfile,
) -> BackendResult<bool> {
    let Some(existing) = st.get_shell(&profile.id, vault)? else {
        return Ok(false);
    };
    // Preserve existing encrypted secrets when UI fields are left empty.
    if profile.auth.password.is_empty() {
        profile.auth.password = existing.auth.password;
    }
    if profile.auth.secret_key.is_empty() {
        profile.auth.secret_key = existing.auth.secret_key;
    }
    if profile.auth.runtime_key.is_empty() {
        profile.auth.runtime_key = existing.auth.runtime_key;
    }
    if profile.proxy.password.is_empty() {
        profile.proxy.password = existing.proxy.password;
    }
    Ok(true)
}

pub(crate) fn list_shells(core: &BackendCore) -> BackendResult<Vec<PublicShellProfile>> {
    let _ = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    let list = st.list_shells(&core.vault)?;
    Ok(list.iter().map(PublicShellProfile::from_profile).collect())
}

pub(crate) fn get_shell(core: &BackendCore, id: &str) -> BackendResult<PublicShellProfile> {
    let _ = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    let profile = st
        .get_shell(id, &core.vault)?
        .ok_or_else(|| BackendError::NotFound(format!("shell not found: {id}")))?;
    Ok(PublicShellProfile::from_profile(&profile))
}

pub(crate) fn save_shell(
    core: &BackendCore,
    mut profile: ShellProfile,
) -> BackendResult<PublicShellProfile> {
    let actor = require_write(core)?;
    let mut is_new = false;
    if profile.id.trim().is_empty() {
        profile.id = uuid::Uuid::new_v4().to_string();
        is_new = true;
    }

    {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        if !merge_existing_secrets(&st, &core.vault, &mut profile)? {
            is_new = true;
        }
        profile.validate()?;
        st.save_shell(&profile, &core.vault)?;
    }

    core.sessions.remove(&profile.id);
    let action = if is_new {
        "shell.create"
    } else {
        "shell.update"
    };
    core.audit(&actor.username, Some(&profile.id), action, None, "ok", None);
    core.emit(BackendEvent::ShellsChanged {
        shell_id: Some(profile.id.clone()),
        action: if is_new { "created" } else { "updated" }.to_string(),
    });
    Ok(PublicShellProfile::from_profile(&profile))
}

pub(crate) fn delete_shell(core: &BackendCore, id: &str) -> BackendResult<()> {
    let actor = require_write(core)?;
    let removed = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        st.delete_shell(id)?
    };
    core.sessions.remove(id);
    core.audit(
        &actor.username,
        Some(id),
        "shell.delete",
        None,
        if removed { "ok" } else { "not_found" },
        None,
    );
    if !removed {
        return Err(BackendError::NotFound(format!("shell not found: {id}")));
    }
    core.emit(BackendEvent::ShellsChanged {
        shell_id: Some(id.to_string()),
        action: "deleted".to_string(),
    });
    Ok(())
}

pub(crate) async fn test_shell(core: &BackendCore, id: &str) -> BackendResult<ShellTestResult> {
    let actor = require_auth(core)?;
    let session = core.session(id)?;
    session.invalidate().await;
    let started = Instant::now();
    match session.ensure().await {
        Ok(info) => {
            let latency_ms = started.elapsed().as_millis() as u64;
            core.audit(&actor.username, Some(id), "shell.test", None, "ok", None);
            core.emit(BackendEvent::ShellsChanged {
                shell_id: Some(id.to_string()),
                action: "tested".to_string(),
            });
            Ok(ShellTestResult {
                shell_id: id.to_string(),
                connected: true,
                info,
                latency_ms,
            })
        }
        Err(e) => {
            let msg = e.to_string();
            core.audit(
                &actor.username,
                Some(id),
                "shell.test",
                None,
                "error",
                Some(&msg),
            );
            Err(BackendError::from(e))
        }
    }
}

pub(crate) async fn test_shell_profile(
    core: &BackendCore,
    mut profile: ShellProfile,
) -> BackendResult<ShellTestResult> {
    let actor = require_auth(core)?;
    let original_id = profile.id.clone();
    if profile.id.trim().is_empty() {
        profile.id = "__preview__".to_string();
    }

    let c2 = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        let _ = merge_existing_secrets(&st, &core.vault, &mut profile)?;
        profile.validate()?;
        if !profile.c2_profile.trim().is_empty() {
            let name = profile.c2_profile.trim();
            let body = st.get_c2_profile(name).ok().flatten().or_else(|| {
                crate::backend::profiles::sample_profiles()
                    .into_iter()
                    .find(|p| p.name == name)
                    .map(|p| p.body)
            });
            match body {
                Some(body) => Some(
                    C2Profile::parse(name, &body)
                        .map(Arc::new)
                        .map_err(|e| BackendError::Validation(format!("c2 profile {name}: {e}")))?,
                ),
                None => {
                    return Err(BackendError::NotFound(format!(
                        "c2 profile not found: {name}"
                    )));
                }
            }
        } else {
            // 兼容旧记录：未绑定流量配置时退回旧版 cryption codec 直连路径。
            None
        }
    };

    let session = build_session(profile, c2)?;
    let started = Instant::now();
    let audit_id = (!original_id.trim().is_empty()).then_some(original_id.as_str());
    match session.ensure().await {
        Ok(info) => {
            let latency_ms = started.elapsed().as_millis() as u64;
            core.audit(
                &actor.username,
                audit_id,
                "shell.test_preview",
                None,
                "ok",
                None,
            );
            Ok(ShellTestResult {
                shell_id: original_id,
                connected: true,
                info,
                latency_ms,
            })
        }
        Err(e) => {
            let msg = e.to_string();
            core.audit(
                &actor.username,
                audit_id,
                "shell.test_preview",
                None,
                "error",
                Some(&msg),
            );
            Err(BackendError::from(e))
        }
    }
}

pub(crate) fn close_shell(core: &BackendCore, id: &str) -> BackendResult<bool> {
    let actor = require_write(core)?;
    let was_open = core.sessions.remove(id);
    core.audit(&actor.username, Some(id), "shell.close", None, "ok", None);
    core.emit(BackendEvent::ShellsChanged {
        shell_id: Some(id.to_string()),
        action: "closed".to_string(),
    });
    Ok(was_open)
}

pub(crate) fn get_note(core: &BackendCore, id: &str) -> BackendResult<String> {
    let _ = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    let profile = st
        .get_shell(id, &core.vault)?
        .ok_or_else(|| BackendError::NotFound(format!("shell not found: {id}")))?;
    Ok(profile.note)
}

pub(crate) fn save_note(core: &BackendCore, id: &str, note: String) -> BackendResult<()> {
    let actor = require_write(core)?;
    {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        let mut profile = st
            .get_shell(id, &core.vault)?
            .ok_or_else(|| BackendError::NotFound(format!("shell not found: {id}")))?;
        profile.note = note;
        st.save_shell(&profile, &core.vault)?;
    }
    core.audit(&actor.username, Some(id), "shell.note", None, "ok", None);
    Ok(())
}
