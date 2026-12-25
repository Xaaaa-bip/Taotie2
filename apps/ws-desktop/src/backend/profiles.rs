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

/// Business-like PDF report export profile: JSON export request (AES-128 -> hex) with a
/// real PDF-1.4 attachment response (base64 -> pdfstream). No `json` chain step is used,
/// so no bind/password key appears in the request envelope.
fn pdfstream_profile() -> C2ProfileDoc {
    C2ProfileDoc {
        name: "pdfstream_stego".to_string(),
        body: concat!(
            "name: pdfstream_stego\n",
            "supportPayload:\n  - java\n  - dotnet\n",
            "requestEncryptionChain: \"aes128->hex\"\n",
            "responseDecryptionChain: \"base64->pdfstream\"\n",
            "staticVars:\n  aes128Key: \"d2f6a8b4c0e91537\"\n",
            "basicConfig:\n  mergeBasicHeader: true\n  mergeResponseCookie: true\n  enabledBalanceUris: false\n",
            "  uris:\n    - /api/report/export/pdf\n    - /bi/reports/download\n    - /api/v1/statement/export\n",
            "request:\n  requestMethod: POST\n  requestBodyEnum: RAW\n  requestHeaders:\n",
            "    User-Agent: \"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36\"\n",
            "    Accept: \"application/pdf,application/json;q=0.9,*/*;q=0.8\"\n",
            "    Accept-Language: \"zh-CN,zh;q=0.9\"\n",
            "    Content-Type: \"application/json;charset=UTF-8\"\n",
            "    Origin: \"https://bi.example-corp.cn\"\n",
            "    Referer: \"https://bi.example-corp.cn/report-center/list\"\n",
            "    X-Requested-With: \"XMLHttpRequest\"\n",
            "  requestBody: '{\"reportId\":\"RPT-2026-1224-001\",\"template\":\"monthly-settlement\",\"format\":\"pdf\",\"pageRange\":\"1-12\",\"clientVersion\":\"3.8.2\",\"digest\":\"@@@CHANNEL\"}'\n",
            "response:\n  responseCode: 200\n  responseBody: \"@@@CHANNEL\"\n  responseHeaders:\n",
            "    Content-Type: \"application/pdf\"\n",
            "    Content-Disposition: \"attachment; filename=\\\"monthly-settlement-20261224.pdf\\\"\"\n",
            "    Cache-Control: \"no-store\"\n",
            "coreConfig:\n  enabledErrRetry: true\n  errRetryNum: 5\n",
        ).to_string(),
    }
}

/// Business-like image upload / thumbnail profile: JSON image payload (xor -> base64)
/// answered with a real PNG image (base64 -> pngidat).
fn pngidat_profile() -> C2ProfileDoc {
    C2ProfileDoc {
        name: "pngidat_stego".to_string(),
        body: concat!(
            "name: pngidat_stego\n",
            "supportPayload:\n  - java\n  - dotnet\n",
            "requestEncryptionChain: \"xor->base64\"\n",
            "responseDecryptionChain: \"base64->pngidat\"\n",
            "staticVars:\n  xorKey: \"5e9a1c3f7b2d4086\"\n",
            "basicConfig:\n  mergeBasicHeader: true\n  mergeResponseCookie: true\n  enabledBalanceUris: false\n",
            "  uris:\n    - /api/asset/thumbnail/render\n    - /api/image/watermark/apply\n    - /media-studio/preview/card\n",
            "request:\n  requestMethod: POST\n  requestBodyEnum: RAW\n  requestHeaders:\n",
            "    User-Agent: \"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36\"\n",
            "    Accept: \"image/png,image/*,*/*;q=0.8\"\n",
            "    Accept-Language: \"zh-CN,zh;q=0.9\"\n",
            "    Content-Type: \"application/json;charset=UTF-8\"\n",
            "    Origin: \"https://media.example-corp.cn\"\n",
            "    Referer: \"https://media.example-corp.cn/media-studio/index.html\"\n",
            "  requestBody: '{\"assetId\":\"img-7f3c92d1a4\",\"scene\":\"thumbnail\",\"width\":640,\"height\":360,\"quality\":85,\"imageData\":\"@@@CHANNEL\"}'\n",
            "response:\n  responseCode: 200\n  responseBody: \"@@@CHANNEL\"\n  responseHeaders:\n",
            "    Content-Type: \"image/png\"\n",
            "    Cache-Control: \"no-cache\"\n",
            "coreConfig:\n  enabledErrRetry: true\n  errRetryNum: 5\n",
        ).to_string(),
    }
}

/// Business-like media preview profile: binary upload request (xor -> hex) answered
/// with a GIF89a preview image (base64 -> gifdata).
fn gifdata_profile() -> C2ProfileDoc {
    C2ProfileDoc {
        name: "gifdata_stego".to_string(),
        body: concat!(
            "name: gifdata_stego\n",
            "supportPayload:\n  - java\n  - dotnet\n",
            "requestEncryptionChain: \"xor->hex\"\n",
            "responseDecryptionChain: \"base64->gifdata\"\n",
            "staticVars:\n  xorKey: \"a7c3e9f1b5d20468\"\n",
            "basicConfig:\n  mergeBasicHeader: true\n  mergeResponseCookie: true\n  enabledBalanceUris: false\n",
            "  uris:\n    - /api/media/preview/frame\n    - /api/video/cover/generate\n    - /media-studio/player/thumb\n",
            "request:\n  requestMethod: POST\n  requestBodyEnum: RAW\n  requestHeaders:\n",
            "    User-Agent: \"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36\"\n",
            "    Accept: \"image/avif,image/webp,image/apng,image/gif,image/*,*/*;q=0.8\"\n",
            "    Accept-Language: \"zh-CN,zh;q=0.9\"\n",
            "    Content-Type: \"application/octet-stream\"\n",
            "    Origin: \"https://media.example-corp.cn\"\n",
            "    Referer: \"https://media.example-corp.cn/media-studio/player.html\"\n",
            "  requestBody: \"@@@CHANNEL\"\n",
            "response:\n  responseCode: 200\n  responseBody: \"@@@CHANNEL\"\n  responseHeaders:\n",
            "    Content-Type: \"image/gif\"\n",
            "    Cache-Control: \"no-cache\"\n",
            "coreConfig:\n  enabledErrRetry: true\n  errRetryNum: 5\n",
        ).to_string(),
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
        pdfstream_profile(),
        pngidat_profile(),
        gifdata_profile(),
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
            "biz_openapi_order_json",
            include_str!("../../../../assets/profiles/business/biz_openapi_order_json.yaml"),
        ),
        business_profile(
            "biz_workbench_session_json",
            include_str!("../../../../assets/profiles/business/biz_workbench_session_json.yaml"),
        ),
        business_profile(
            "biz_soap_order_xml",
            include_str!("../../../../assets/profiles/business/biz_soap_order_xml.yaml"),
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
