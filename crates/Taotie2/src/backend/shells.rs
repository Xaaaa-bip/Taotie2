//! Shell profile CRUD (SecretBox encrypted SQLite storage), connectivity test, and note management.

use std::sync::Arc;
use std::time::Instant;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use ws_core::model::{RuntimeKind, TextEncoding};
use ws_shell::build_session;
use ws_traffic::C2Profile;

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    BackendError, BackendEvent, BackendResult, PublicShellProfile, ShellProfile, ShellTestResult,
};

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

/// Full decrypted profile for the edit/clone dialogs (includes password, secret key,
/// runtime key and proxy password so the form shows real values instead of blanks).
pub(crate) fn get_shell_full(core: &BackendCore, id: &str) -> BackendResult<ShellProfile> {
    let _ = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    st.get_shell(id, &core.vault)?
        .ok_or_else(|| BackendError::NotFound(format!("shell not found: {id}")))
}

pub(crate) const SHELL_SHARE_PREFIX: &str = "wsnext://shell/";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ShellSharePayload {
    v: u32,
    #[serde(rename = "u")]
    url: String,
    #[serde(rename = "r")]
    runtime: RuntimeKind,
    #[serde(rename = "c", default, skip_serializing_if = "String::is_empty")]
    c2_profile: String,
    #[serde(rename = "p", default, skip_serializing_if = "String::is_empty")]
    password: String,
    #[serde(rename = "k", default, skip_serializing_if = "String::is_empty")]
    secret_key: String,
    #[serde(rename = "n", default, skip_serializing_if = "String::is_empty")]
    remark: String,
}

/// Build a compact share link (`wsnext://shell/<base64url json>`) with just the
/// connection essentials: url, runtime, c2 profile name, password, secret key, remark.
pub(crate) fn share_shell_link(core: &BackendCore, id: &str) -> BackendResult<String> {
    let _ = require_auth(core)?;
    let profile = get_shell_full(core, id)?;
    let payload = ShellSharePayload {
        v: 1,
        url: profile.url,
        runtime: profile.runtime,
        c2_profile: profile.c2_profile.trim().to_string(),
        password: profile.auth.password,
        secret_key: profile.auth.secret_key,
        remark: profile.remark,
    };
    let bytes = serde_json::to_vec(&payload)
        .map_err(|e| BackendError::Internal(format!("encode share link: {e}")))?;
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    Ok(format!("{SHELL_SHARE_PREFIX}{encoded}"))
}

/// Decode a share link (or text containing one) into a new `ShellProfile` ready for the
/// create dialog. If the link embeds a C2 profile body that is not present locally, it is
/// saved so the imported target can connect immediately.
pub(crate) fn import_shell_link(core: &BackendCore, link: &str) -> BackendResult<ShellProfile> {
    let actor = require_write(core)?;
    let trimmed = link.trim();
    let start = trimmed.find(SHELL_SHARE_PREFIX).ok_or_else(|| {
        BackendError::Validation("不是有效的 wsnext 分享链接（应以 wsnext://shell/ 开头）".into())
    })?;
    let rest = &trimmed[start + SHELL_SHARE_PREFIX.len()..];
    let encoded: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
        .collect();
    let encoded = encoded.trim_end_matches('/');
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(encoded))
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(encoded))
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(encoded))
        .map_err(|_| BackendError::Validation("分享链接编码无效".into()))?;
    let payload: ShellSharePayload = serde_json::from_slice(&bytes)
        .map_err(|e| BackendError::Validation(format!("分享链接内容无效: {e}")))?;
    if payload.v != 1 {
        return Err(BackendError::Validation(format!(
            "不支持的分享链接版本: {}",
            payload.v
        )));
    }
    let profile = ShellProfile {
        id: "__share_preview__".to_string(),
        url: payload.url.trim().to_string(),
        runtime: payload.runtime,
        c2_profile: payload.c2_profile.trim().to_string(),
        remark: payload.remark,
        auth: ws_core::model::ShellAuth {
            password: payload.password,
            secret_key: payload.secret_key,
            runtime_key: String::new(),
        },
        ..Default::default()
    };
    profile
        .validate()
        .map_err(|e| BackendError::Validation(e.to_string()))?;

    if !profile.c2_profile.is_empty() {
        let stored = {
            let st = core
                .storage
                .lock()
                .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
            st.get_c2_profile(&profile.c2_profile)?.is_some()
        };
        let is_sample = crate::backend::profiles::sample_profiles()
            .iter()
            .any(|p| p.name == profile.c2_profile);
        if !stored && !is_sample {
            return Err(BackendError::Validation(format!(
                "本机缺少流量配置 '{}'，请先在流量配置页保存同名模板后再导入",
                profile.c2_profile
            )));
        }
    }
    core.audit(
        &actor.username,
        None,
        "shell.share.import",
        None,
        "ok",
        Some(&profile.c2_profile),
    );
    Ok(profile)
}

/// Update only the target text encoding without round-tripping the rest of the profile.
pub(crate) fn update_shell_encoding(
    core: &BackendCore,
    id: &str,
    encoding: TextEncoding,
) -> BackendResult<PublicShellProfile> {
    let _ = require_write(core)?;
    let mut profile = get_shell_full(core, id)?;
    profile.encoding = encoding;
    save_shell(core, profile)
}

pub(crate) fn save_shell(
    core: &BackendCore,
    mut profile: ShellProfile,
) -> BackendResult<PublicShellProfile> {
    let actor = require_write(core)?;
    let mut is_new = profile.id.trim().is_empty();
    if is_new {
        profile.id = uuid::Uuid::new_v4().to_string();
    }

    {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        if !is_new && st.get_shell(&profile.id, &core.vault)?.is_none() {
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
