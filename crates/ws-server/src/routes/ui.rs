use axum::routing::get;
use axum::Router;

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/", get(ui_index))
        .route("/ui", get(ui_index))
}

async fn ui_index() -> axum::response::Html<&'static str> {
    axum::response::Html(include_str!("../../static/index.html"))
}
