//! Shell / payload generator wrapping `ws_generator::GeneratorService`.

use std::path::PathBuf;

use ws_generator::{GenerateOutput, GenerateRequest, Vars};

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    BackendError, BackendResult, GeneratePayloadRequest, GeneratePayloadResponse, GeneratorCatalog,
    RegisterTemplateResult,
};

pub(crate) fn generator_catalog(core: &BackendCore) -> BackendResult<GeneratorCatalog> {
    let _ = require_auth(core)?;
    let templates = {
        let g = core
            .generator
            .lock()
            .map_err(|_| BackendError::Internal("generator lock poisoned".into()))?;
        g.template_names()
            .into_iter()
            // Payload generation only uses the self-developed wsnext single-file
            // payload plus any user-registered custom templates.
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let codecs = ws_traffic::java_chain_preset_names()
        .iter()
        .map(|s| s.to_string())
        .collect();
    let java_loader_codecs = Vec::new();
    let processors = ws_generator::processor_names()
        .iter()
        .map(|s| s.to_string())
        .collect();
    let c2_profiles = crate::backend::profiles::list_profile_names_with_samples(core)?;

    Ok(GeneratorCatalog {
        templates,
        codecs,
        java_loader_codecs,
        processors,
        c2_profiles,
    })
}

pub(crate) fn get_template_source(core: &BackendCore, name: &str) -> BackendResult<Vec<u8>> {
    let _ = require_auth(core)?;
    let g = core
        .generator
        .lock()
        .map_err(|_| BackendError::Internal("generator lock poisoned".into()))?;
    Ok(g.get_template(name)?.to_vec())
}

pub(crate) fn list_processors(
    core: &BackendCore,
    extension: Option<&str>,
) -> BackendResult<Vec<String>> {
    let _ = require_auth(core)?;
    let list = match extension.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ext) => ws_generator::processors_for_extension(ext)
            .into_iter()
            .map(|p| p.id().to_string())
            .collect(),
        None => ws_generator::processor_names()
            .iter()
            .map(|s| s.to_string())
            .collect(),
    };
    Ok(list)
}

pub(crate) fn register_template(
    core: &BackendCore,
    name: &str,
    data: Vec<u8>,
) -> BackendResult<RegisterTemplateResult> {
    let actor = require_write(core)?;
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err(BackendError::Validation(
            "template name cannot be empty".into(),
        ));
    }
    let size = data.len();
    {
        let mut g = core
            .generator
            .lock()
            .map_err(|_| BackendError::Internal("generator lock poisoned".into()))?;
        g.register_template(clean_name.to_string(), data);
    }
    core.audit(
        &actor.username,
        None,
        "generator.register",
        None,
        "ok",
        Some(clean_name),
    );
    Ok(RegisterTemplateResult {
        name: clean_name.to_string(),
        size,
    })
}

fn build_vars(raw: &std::collections::BTreeMap<String, String>) -> Vars {
    let mut vars = Vars::new();
    for (k, v) in raw {
        vars.insert(k.clone(), v.clone());
    }
    if let Some(v) = raw.get("key").or_else(|| raw.get("crypto_key")).cloned() {
        vars.insert("key", v.clone());
        vars.insert("crypto_key", v);
    }
    if let Some(v) = raw.get("pass").or_else(|| raw.get("bind_key")).cloned() {
        vars.insert("pass", v.clone());
        vars.insert("bind_key", v);
    }
    if let Some(v) = raw
        .get("runtimekey")
        .or_else(|| raw.get("runtime_key"))
        .or_else(|| raw.get("runtimeKey"))
        .cloned()
    {
        vars.insert("runtimekey", v.clone());
        vars.insert("runtime_key", v);
    }
    vars
}

pub(crate) fn generate_payload(
    core: &BackendCore,
    req: GeneratePayloadRequest,
) -> BackendResult<GeneratePayloadResponse> {
    let actor = require_auth(core)?;
    if req.template.trim().is_empty() {
        return Err(BackendError::Validation(
            "template name cannot be empty".into(),
        ));
    }
    let processor = req
        .processor
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("none");
    let default_filename = req
        .filename
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            req.template
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("output.bin")
                .to_string()
        });

    let g = core
        .generator
        .lock()
        .map_err(|_| BackendError::Internal("generator lock poisoned".into()))?;

    let is_wsnext = req.template.trim() == "wsnext" || req.template.trim().starts_with("wsnext/");
    let out = if is_wsnext {
        let container = default_filename
            .rsplit('.')
            .next()
            .filter(|e| {
                matches!(
                    *e,
                    "jsp" | "jspx" | "aspx" | "ashx" | "asmx" | "soap" | "cshtml" | "html" | "js"
                )
            })
            .unwrap_or("jsp")
            .to_string();
        let template_trimmed = req.template.trim();
        let is_csharp_container = matches!(container.as_str(), "aspx" | "ashx" | "asmx" | "soap");
        if template_trimmed.starts_with("wsnext/csharp/") && !is_csharp_container {
            return Err(BackendError::Validation(format!(
                "C# 模板仅支持 aspx/ashx/asmx/soap 文件类型，当前为 .{container}"
            )));
        }
        if template_trimmed.starts_with("wsnext/java/") && is_csharp_container {
            return Err(BackendError::Validation(format!(
                "Java 模板仅支持 jsp/jspx 文件类型，当前为 .{container}"
            )));
        }
        let file_name = if default_filename.ends_with(".tpl") || !default_filename.contains('.') {
            format!("server.{container}")
        } else {
            default_filename.clone()
        };
        let chain = req
            .codec
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("xor")
            .to_string();
        let key = req
            .vars
            .get("key")
            .or_else(|| req.vars.get("crypto_key"))
            .cloned()
            .unwrap_or_default();
        let bind_key = req
            .vars
            .get("pass")
            .or_else(|| req.vars.get("bind_key"))
            .cloned()
            .unwrap_or_default();
        let runtime_key = req
            .vars
            .get("runtimekey")
            .or_else(|| req.vars.get("runtime_key"))
            .cloned()
            .unwrap_or_default();
        let c2_name = req
            .c2_profile
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let csharp_opts = if is_csharp_container && req.obfuscate {
            Some(req.csharp_obfuscate.unwrap_or_default())
        } else {
            None
        };
        let csharp_opts = csharp_opts.as_ref();
        if let Some(name) = c2_name {
            let body = crate::backend::profiles::resolve_profile_body(core, name)?;
            let parsed = ws_traffic::C2Profile::parse(name, &body)?;
            g.generate_wsnext_payload_profile(
                &container,
                &parsed,
                &key,
                &bind_key,
                &runtime_key,
                req.obfuscate,
                Some(processor),
                csharp_opts,
                Some(&file_name),
            )?
        } else {
            g.generate_wsnext_payload(
                &container,
                &chain,
                &chain,
                &key,
                &bind_key,
                &runtime_key,
                req.obfuscate,
                Some(processor),
                csharp_opts,
                Some(&file_name),
            )?
        }
    } else if !req.vars.is_empty() || req.replacements.is_empty() {
        let vars = build_vars(&req.vars);
        let rendered = g.render_text_template(&req.template, &vars)?;
        let ext = default_filename.rsplit('.').next().unwrap_or("");
        let mut bytes = rendered.into_bytes();
        if let Some(p) = ws_generator::find_processor(processor, ext) {
            bytes = p.process(&bytes, ext)?;
        } else {
            return Err(BackendError::Validation(format!(
                "unknown processor: {processor}"
            )));
        }
        GenerateOutput {
            bytes,
            filename: default_filename,
            warnings: Vec::new(),
        }
    } else {
        let gen_req = GenerateRequest {
            template: req.template.clone(),
            replacements: req.replacements.clone(),
            filename: Some(default_filename),
        };
        g.generate_with_processor(&gen_req, processor)?
    };
    drop(g);

    let preview = std::str::from_utf8(&out.bytes).ok().map(str::to_string);
    let size = out.bytes.len();
    core.audit(
        &actor.username,
        None,
        "generator.generate",
        None,
        "ok",
        Some(&out.filename),
    );
    Ok(GeneratePayloadResponse {
        filename: out.filename,
        size,
        warnings: out.warnings,
        data: out.bytes,
        preview,
    })
}

pub(crate) async fn save_generated_file(
    core: &BackendCore,
    path: PathBuf,
    data: Vec<u8>,
) -> BackendResult<usize> {
    let actor = require_write(core)?;
    if let Some(parent) = path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let len = data.len();
    tokio::fs::write(&path, &data).await.map_err(|e| {
        BackendError::Internal(format!("failed to save file {}: {e}", path.display()))
    })?;
    core.audit(
        &actor.username,
        None,
        "generator.save",
        None,
        "ok",
        Some(&path.display().to_string()),
    );
    Ok(len)
}
