use std::sync::Arc;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::state::{req_str, ApiError};
use crate::tunnels::socks5::Socks5Credentials;
use crate::tunnels::{
    DirectTcpConnector, SessionTunnelConnector, TargetAddr, TunnelConnector, TunnelKind, TunnelSpec,
};

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/api/tunnels/list", get(list_tunnels))
        .route("/api/tunnels/start", post(start_tunnel))
        .route("/api/tunnels/stop", post(stop_tunnel))
}

async fn list_tunnels(
    State(st): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let tunnels = st.tunnels.list();
    let count = tunnels.len();
    Ok(Json(json!({ "tunnels": tunnels, "count": count })))
}

async fn start_tunnel(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;

    let kind_raw = req_str(&body, "kind")?;
    let kind = match kind_raw.trim().to_ascii_lowercase().as_str() {
        "socks5" => TunnelKind::Socks5,
        "forward" | "port_forward" => TunnelKind::Forward,
        other => {
            return Err(ApiError::bad_request(format!(
                "invalid tunnel kind '{other}' (expected 'socks5' or 'forward')"
            )));
        }
    };

    let listen = req_str(&body, "listen")?.trim().to_string();
    if listen.is_empty() {
        return Err(ApiError::bad_request("listen address must not be empty"));
    }

    let id = body
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let target_str = body
        .get("target")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let username = body
        .get("username")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let password = body
        .get("password")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);

    let socks5_auth = match (username, password) {
        (None, None) => None,
        (Some(u), Some(p)) if !u.is_empty() && !p.is_empty() => {
            if kind != TunnelKind::Socks5 {
                return Err(ApiError::bad_request(
                    "username/password authentication is only supported for socks5 tunnels",
                ));
            }
            Some(Socks5Credentials {
                username: u,
                password: p,
            })
        }
        _ => {
            return Err(ApiError::bad_request(
                "both non-empty username and password are required for socks5 auth",
            ));
        }
    };

    let shell_id = match body.get("shell_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Some(_) => {
            return Err(ApiError::bad_request("shell_id must be a string"));
        }
    };

    let fixed_target = match kind {
        TunnelKind::Forward => {
            let t = target_str.as_deref().ok_or_else(|| {
                ApiError::bad_request("missing required string field for forward tunnel: target")
            })?;
            Some(TargetAddr::parse(t)?)
        }
        TunnelKind::Socks5 => target_str.as_deref().map(TargetAddr::parse).transpose()?,
    };

    let connector: Arc<dyn TunnelConnector> = match shell_id {
        Some(sid) => {
            let session = st.session(&sid)?;
            match fixed_target {
                Some(addr) => Arc::new(SessionTunnelConnector::fixed(session, addr)),
                None => Arc::new(SessionTunnelConnector::dynamic(session)),
            }
        }
        None => match fixed_target {
            Some(addr) => Arc::new(DirectTcpConnector::fixed(addr)),
            None => Arc::new(DirectTcpConnector::dynamic()),
        },
    };

    let spec = TunnelSpec {
        id,
        kind,
        listen,
        target: target_str,
        socks5_auth,
    };

    let info = st.tunnels.start(spec, connector).await?;
    st.audit(
        &actor.name,
        None,
        "tunnel.start",
        None,
        "ok",
        Some(&info.id),
    );
    st.emit(
        "tunnels",
        None,
        json!({ "action": "started", "tunnel": info }),
    );
    Ok(Json(json!(info)))
}

async fn stop_tunnel(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let id = req_str(&body, "id")?.trim().to_string();
    if id.is_empty() {
        return Err(ApiError::bad_request("tunnel id must not be empty"));
    }

    match st.tunnels.stop(&id).await {
        Ok(info) => {
            st.audit(&actor.name, None, "tunnel.stop", None, "ok", Some(&info.id));
            st.emit(
                "tunnels",
                None,
                json!({ "action": "stopped", "tunnel": info }),
            );
            Ok(Json(json!({ "ok": true, "tunnel": info })))
        }
        Err(e) => {
            st.audit(&actor.name, None, "tunnel.stop", None, "error", Some(&id));
            Err(e.into())
        }
    }
}
