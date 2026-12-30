use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use serde_json::json;

use crate::state::{ApiError, AppState};

pub async fn events_ws(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, ApiError> {
    st.authorize(&headers)?;
    let mut rx = st.events.subscribe();
    Ok(ws.on_upgrade(move |socket| async move {
        let mut socket: WebSocket = socket;
        loop {
            tokio::select! {
                event = rx.recv() => {
                    match event {
                        Ok(ev) => {
                            let msg = json!({
                                "event": ev.event,
                                "shell_id": ev.shell_id,
                                "data": ev.data,
                                "ts_ms": ev.ts_ms,
                            })
                            .to_string();
                            if socket.send(Message::Text(msg.into())).await.is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                incoming = socket.recv() => {
                    match incoming {
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Ok(Message::Ping(p))) => {
                            let _ = socket.send(Message::Pong(p)).await;
                        }
                        _ => {}
                    }
                }
            }
        }
    }))
}
