//! Shell / payload generator wrapping `ws_generator::GeneratorService`.

use std::path::PathBuf;

use ws_generator::{GenerateOutput, GenerateRequest, Vars};

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    BackendError, BackendResult, GenerateInfoEntry, GeneratePayloadRequest,
    GeneratePayloadResponse, GeneratorCatalog, RegisterTemplateResult,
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
    let nodejs_c2_profiles = c2_profiles
        .iter()
        .filter(|name| {
            crate::backend::profiles::resolve_profile_body(core, name)
                .ok()
                .and_then(|body| ws_traffic::C2Profile::parse(name, &body).ok())
                .is_some_and(|profile| ws_generator::nodejs_profile_supported(&profile))
        })
        .cloned()
        .collect();

    Ok(GeneratorCatalog {
        templates,
        codecs,
        java_loader_codecs,
        processors,
        c2_profiles,
        nodejs_c2_profiles,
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

    let template_trimmed = req.template.trim();
    let is_memshell = template_trimmed.contains("/memshell/") || template_trimmed == "memshell";
    let is_wsnext = template_trimmed == "wsnext" || template_trimmed.starts_with("wsnext/");
    let out = if is_memshell {
        let c2_name = req
            .c2_profile
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::Validation("内存马生成需要通过 C2 流量配置(profile)生成".into())
            })?;
        let body = crate::backend::profiles::resolve_profile_body(core, c2_name)?;
        let parsed = ws_traffic::C2Profile::parse(c2_name, &body)?;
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
        let getvar = |k: &str| {
            req.vars
                .get(k)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let container = getvar("memshell_container")
            .or_else(|| getvar("container"))
            .unwrap_or_else(|| "tomcat".to_string());
        let component = getvar("memshell_component")
            .or_else(|| getvar("component"))
            .unwrap_or_else(|| "filter".to_string());
        let output_format = getvar("memshell_output_format")
            .or_else(|| getvar("outputFormat"))
            .unwrap_or_else(|| {
                if default_filename.to_ascii_lowercase().ends_with(".txt") {
                    "base64".to_string()
                } else {
                    "class".to_string()
                }
            });
        let output_base64 = matches!(
            output_format.to_ascii_lowercase().as_str(),
            "base64" | "b64" | "txt"
        );
        let opts = ws_generator::JavaMemshellOptions {
            container: container.clone(),
            component: component.clone(),
            url_pattern: getvar("memshell_url_pattern")
                .or_else(|| getvar("urlPattern"))
                .unwrap_or_default(),
            filter_name: getvar("memshell_filter_name")
                .or_else(|| getvar("filterName"))
                .unwrap_or_default(),
            header_key: getvar("memshell_header_key")
                .or_else(|| getvar("headerKey"))
                .unwrap_or_default(),
            header_value: getvar("memshell_header_value")
                .or_else(|| getvar("headerValue"))
                .unwrap_or_default(),
            runtime_key: getvar("memshell_runtime_key")
                .or_else(|| getvar("runtimeKey"))
                .unwrap_or_default(),
            output_base64,
        };
        let ext = if output_base64 { "txt" } else { "class" };
        let file_name = if req
            .filename
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            if default_filename.ends_with(".tpl") || !default_filename.contains('.') {
                format!("{container}_{component}.{ext}")
            } else {
                default_filename.clone()
            }
        } else {
            format!("{container}_{component}.{ext}")
        };
        ws_generator::render_java_memshell(&parsed, &key, &bind_key, &opts, Some(&file_name))?
    } else if is_wsnext {
        let template_trimmed = req.template.trim();
        let template_family = ws_family::family_for_template(template_trimmed);
        let raw_ext = if default_filename.contains('.') && !default_filename.ends_with(".tpl") {
            default_filename
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        } else {
            String::new()
        };
        let known_container = ws_family::family_for_container(&raw_ext);
        let container = match (template_family, known_container) {
            (Some(fam), Some(_)) => {
                let allowed = fam
                    .containers
                    .iter()
                    .any(|c| c.ext == raw_ext && c.kind == ws_family::ContainerKind::Wsnext);
                if !allowed {
                    return Err(BackendError::Validation(format!(
                        "{} 模板仅支持 {} 文件类型，当前为 .{raw_ext}",
                        fam.short_name(),
                        fam.payload_exts().join("/")
                    )));
                }
                raw_ext.clone()
            }
            (Some(fam), None) => fam
                .containers
                .iter()
                .find(|c| c.kind == ws_family::ContainerKind::Wsnext)
                .map(|c| c.ext.to_string())
                .unwrap_or_else(|| "jsp".to_string()),
            (None, Some(cf)) => {
                if cf.id == ws_family::FamilyId::NetCore {
                    return Err(BackendError::Validation(
                        "cshtml 文件类型仅支持 .NET Core 模板".into(),
                    ));
                }
                raw_ext.clone()
            }
            (None, None) => "jsp".to_string(),
        };
        let container_family = ws_family::family_for_container(&container);
        let is_csharp_container =
            container_family.map(|f| f.id) == Some(ws_family::FamilyId::CSharp);
        let is_netcore_container =
            container_family.map(|f| f.id) == Some(ws_family::FamilyId::NetCore);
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
        let csharp_opts = if (is_csharp_container || is_netcore_container) && req.obfuscate {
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
            info: Vec::new(),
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

    let mut generation_info: Vec<GenerateInfoEntry> = out
        .info
        .iter()
        .map(|(label, value)| GenerateInfoEntry {
            label: label.clone(),
            value: value.clone(),
        })
        .collect();
    if generation_info.is_empty() && !out.filename.trim().is_empty() {
        generation_info.push(GenerateInfoEntry {
            label: "模板".to_string(),
            value: req.template.clone(),
        });
        if let Some(profile) = req
            .c2_profile
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            generation_info.push(GenerateInfoEntry {
                label: "流量配置".to_string(),
                value: profile.to_string(),
            });
        } else if is_wsnext {
            generation_info.push(GenerateInfoEntry {
                label: "加密链".to_string(),
                value: req
                    .codec
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "xor".to_string()),
            });
        }
        let ext = out
            .filename
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let target = match ext.as_str() {
            "jsp" | "jspx" => "Java WebShell",
            "aspx" | "ashx" => "C# (.NET Framework)",
            "asmx" | "soap" => "C# ASMX/SOAP",
            "cshtml" => ".NET Core",
            other if !other.is_empty() => other,
            _ => "未知",
        };
        generation_info.push(GenerateInfoEntry {
            label: "目标环境".to_string(),
            value: target.to_string(),
        });
    }
    generation_info.push(GenerateInfoEntry {
        label: "输出文件".to_string(),
        value: out.filename.clone(),
    });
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
        generation_info,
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
