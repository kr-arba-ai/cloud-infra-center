//! 개요 페이지 `/`

use axum::{Router, routing::get};

use crate::state::AppState;

use crate::views::overview::OverviewView;

async fn overview() -> OverviewView {
    OverviewView::new()
}

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(overview))
}
