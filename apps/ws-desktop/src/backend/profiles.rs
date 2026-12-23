//! TrafficProfile / C2 Profile CRUD and YAML validation via `ws_traffic::C2Profile`.

use ws_traffic::{C2Profile, ResponseChannelKind};

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{BackendError, BackendResult, C2ProfileDoc, C2ProfileSummary};

fn format_chain(steps: &[ws_traffic::ChainStep]) -> String {
    if steps.is_empty() {
        return "(none)".to_string();
    }
    steps
        .iter()
        .map(|s| format!("{s:?}"))
        .collect::<Vec<_>>()
        .join(" -> ")
}

fn summarize_profile(name: &str, body: &str) -> C2ProfileSummary {
    match C2Profile::parse(name, body) {
        Ok(parsed) => {
            let response_channel = match &parsed.response_channel {
                ResponseChannelKind::Body => "body".to_string(),
                ResponseChannelKind::Header(h) => format!("header:{h}"),
                ResponseChannelKind::Cookie(c) => format!("cookie:{c}"),
            };
            C2ProfileSummary {
                name: parsed.name,
                valid: true,
                method: parsed.request_method,
                support_payloads: parsed.support_payloads,
                request_chain: format_chain(&parsed.request_chain),
                response_chain: format_chain(&parsed.response_chain),
                response_channel,
                error: None,
            }
        }
        Err(e) => C2ProfileSummary {
            name: name.to_string(),
            valid: false,
            method: String::new(),
            support_payloads: Vec::new(),
            request_chain: String::new(),
            response_chain: String::new(),
            response_channel: String::new(),
            error: Some(e.to_string()),
        },
    }
}

/// Stego-response sample (Godzilla-style image / PDF container on the response body).
fn stego_profile(name: &str, response_chain: &str) -> C2ProfileDoc {
    C2ProfileDoc {
        name: name.to_string(),
        body: format!(
            "name: {name}\n\
             supportPayload:\n  - java\n\
             requestEncryptionChain: \"xor->gzip->base64->json\"\n\
             responseDecryptionChain: \"{response_chain}\"\n\
             staticVars:\n  xorKey: \"689d8c242be5f6f0\"\n\
             request:\n  requestMethod: POST\n  requestHeaders:\n    Content-Type: application/json\n  requestBody: \"@@@CHANNEL\"\n\
             response:\n  responseCode: 200\n  responseBody: \"@@@CHANNEL\"\n"
        ),
    }
}

/// Built-in sample C2 profiles available without saving to storage first.
pub(crate) fn sample_profiles() -> Vec<C2ProfileDoc> {
    vec![
        C2ProfileDoc {
            name: "default_json".to_string(),
            body: concat!(
                "name: default_json\n",
                "supportPayload:\n  - java\n",
                "requestEncryptionChain: \"xor->gzip->base64->json\"\n",
                "responseDecryptionChain: \"xor->gzip->base64->json\"\n",
                "request:\n  requestMethod: POST\n  requestHeaders:\n    Content-Type: application/json\n",
                "  requestBody: \"@@@CHANNEL\"\n",
                "response:\n  responseCode: 200\n  responseBody: \"@@@CHANNEL\"\n",
            )
            .to_string(),
        },
        stego_profile("pngidat_stego", "base64->pngidat"),
        stego_profile("gifdata_stego", "base64->gifdata"),
        stego_profile("pdfstream_stego", "base64->pdfstream"),
        business_profile(
            "biz_oa_attachment_upload",
            include_str!("../../../../assets/profiles/business/biz_oa_attachment_upload.yaml"),
        ),
        business_profile(
            "biz_json_log_report",
            include_str!("../../../../assets/profiles/business/biz_json_log_report.yaml"),
        ),
        business_profile(
            "biz_login_aes_hex",
            include_str!("../../../../assets/profiles/business/biz_login_aes_hex.yaml"),
        ),
        business_profile(
            "biz_media_gif",
            include_str!("../../../../assets/profiles/business/biz_media_gif.yaml"),
        ),
        business_profile(
            "biz_report_pdf",
            include_str!("../../../../assets/profiles/business/biz_report_pdf.yaml"),
        ),
        business_profile(
            "biz_session_cookie",
            include_str!("../../../../assets/profiles/business/biz_session_cookie.yaml"),
        ),
        business_profile(
            "biz_openapi_header",
            include_str!("../../../../assets/profiles/business/biz_openapi_header.yaml"),
        ),
    ]
}

fn business_profile(name: &str, yaml: &str) -> C2ProfileDoc {
    C2ProfileDoc {
        name: name.to_string(),
        body: yaml.to_string(),
    }
}

/// Resolve a C2 profile YAML body by name from storage, falling back to built-in samples.
pub(crate) fn resolve_profile_body(core: &BackendCore, name: &str) -> BackendResult<String> {
    let stored = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        st.get_c2_profile(name)?
    };
    if let Some(body) = stored {
        return Ok(body);
    }
    if let Some(sample) = sample_profiles().into_iter().find(|p| p.name == name) {
        return Ok(sample.body);
    }
    Err(BackendError::NotFound(format!(
        "c2 profile not found: {name}"
    )))
}

pub(crate) fn list_c2_profiles(core: &BackendCore) -> BackendResult<Vec<String>> {
    let _ = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    Ok(st.list_c2_profiles()?)
}

/// All C2 profile names usable for payload generation: stored profiles first,
/// then built-in samples not yet saved under the same name.
pub(crate) fn list_profile_names_with_samples(core: &BackendCore) -> BackendResult<Vec<String>> {
    let mut names = list_c2_profiles(core)?;
    for sample in sample_profiles() {
        if !names.contains(&sample.name) {
            names.push(sample.name);
        }
    }
    Ok(names)
}

pub(crate) fn get_c2_profile(core: &BackendCore, name: &str) -> BackendResult<C2ProfileDoc> {
    let _ = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    let body = st
        .get_c2_profile(name)?
        .ok_or_else(|| BackendError::NotFound(format!("c2 profile not found: {name}")))?;
    Ok(C2ProfileDoc {
        name: name.to_string(),
        body,
    })
}

pub(crate) fn validate_c2_profile(
    core: &BackendCore,
    name: &str,
    body: &str,
) -> BackendResult<C2ProfileSummary> {
    let _ = require_auth(core)?;
    if name.trim().is_empty() {
        return Err(BackendError::Validation(
            "profile name cannot be empty".into(),
        ));
    }
    Ok(summarize_profile(name.trim(), body))
}

pub(crate) fn save_c2_profile(
    core: &BackendCore,
    name: &str,
    body: &str,
) -> BackendResult<C2ProfileSummary> {
    let actor = require_write(core)?;
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err(BackendError::Validation(
            "profile name cannot be empty".into(),
        ));
    }
    let _ = C2Profile::parse(clean_name, body)?;
    let affected_ids: Vec<String> = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        st.save_c2_profile(clean_name, body)?;
        st.list_shells(&core.vault)
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.c2_profile.trim() == clean_name)
            .map(|s| s.id)
            .collect()
    };
    for id in affected_ids {
        core.sessions.remove(&id);
    }
    core.audit(
        &actor.username,
        None,
        "c2profile.save",
        None,
        "ok",
        Some(clean_name),
    );
    Ok(summarize_profile(clean_name, body))
}

pub(crate) fn delete_c2_profile(core: &BackendCore, name: &str) -> BackendResult<bool> {
    let actor = require_write(core)?;
    let clean_name = name.trim();
    let (removed, affected_ids) = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        let removed = st.delete_c2_profile(name)?;
        let ids: Vec<String> = if removed {
            st.list_shells(&core.vault)
                .unwrap_or_default()
                .into_iter()
                .filter(|s| s.c2_profile.trim() == clean_name)
                .map(|s| s.id)
                .collect()
        } else {
            Vec::new()
        };
        (removed, ids)
    };
    for id in affected_ids {
        core.sessions.remove(&id);
    }
    core.audit(
        &actor.username,
        None,
        "c2profile.delete",
        None,
        "ok",
        Some(name),
    );
    Ok(removed)
}
