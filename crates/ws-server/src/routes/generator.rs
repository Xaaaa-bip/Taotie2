use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode};

use crate::state::{req_str, ApiError};

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/api/generator/templates", get(gen_templates))
        .route("/api/generator/register", post(gen_register))
        .route("/api/webshell/generate", post(gen_webshell))
}

async fn gen_templates(
    State(st): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let g = st
        .generator
        .lock()
        .map_err(|_| ApiError::internal("generator lock poisoned"))?;
    Ok(Json(json!({ "templates": g.template_names() })))
}

async fn gen_register(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let name = req_str(&body, "name")?;
    let data_b64 = req_str(&body, "data_b64")?;
    let data = b64_decode(&data_b64)?;
    {
        let mut g = st
            .generator
            .lock()
            .map_err(|_| ApiError::internal("generator lock poisoned"))?;
        g.register_template(name.clone(), data.clone());
    }
    st.audit(
        &actor.name,
        None,
        "generator.register",
        None,
        "ok",
        Some(&name),
    );
    Ok(Json(
        json!({ "ok": true, "name": name, "size": data.len() }),
    ))
}

async fn gen_webshell(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize(&headers)?;
    let template = req_str(&body, "template")?;
    let processor = body
        .get("processor")
        .and_then(|v| v.as_str())
        .unwrap_or("none")
        .to_string();
    let filename = body
        .get("filename")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let g = st
        .generator
        .lock()
        .map_err(|_| ApiError::internal("generator lock poisoned"))?;
    let out = if let Some(vars_obj) = body.get("vars").and_then(|v| v.as_object()) {
        let mut vars = ws_generator::Vars::new();
        for (k, v) in vars_obj {
            vars.insert(k.clone(), v.as_str().unwrap_or("").to_string());
        }
        let rendered = g.render_text_template(&template, &vars)?;
        let name = filename.unwrap_or_else(|| {
            template
                .rsplit('/')
                .next()
                .unwrap_or("output.bin")
                .to_string()
        });
        let ext = name.rsplit('.').next().unwrap_or("").to_string();
        let mut bytes = rendered.into_bytes();
        if let Some(p) = ws_generator::find_processor(&processor, &ext) {
            bytes = p.process(&bytes, &ext)?;
        }
        ws_generator::GenerateOutput {
            bytes,
            filename: name,
            warnings: Vec::new(),
            info: Vec::new(),
        }
    } else {
        let mut replacements = Vec::new();
        if let Some(arr) = body.get("replacements").and_then(|v| v.as_array()) {
            for pair in arr {
                if let Some(p) = pair.as_array() {
                    if p.len() == 2 {
                        replacements.push((
                            p[0].as_str().unwrap_or("").to_string(),
                            p[1].as_str().unwrap_or("").to_string(),
                        ));
                    }
                }
            }
        }
        let req = ws_generator::GenerateRequest {
            template,
            replacements,
            filename,
        };
        g.generate_with_processor(&req, &processor)?
    };
    st.audit(
        &actor.name,
        None,
        "generator.generate",
        None,
        "ok",
        Some(&out.filename),
    );
    Ok(Json(json!({
        "filename": out.filename,
        "size": out.bytes.len(),
        "warnings": out.warnings,
        "data_b64": b64_encode(&out.bytes),
    })))
}
