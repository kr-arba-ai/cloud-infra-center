//! Docker 페이지: 안내 · 구축 가이드 · 운영

use axum::{Router, routing::get};

use crate::state::AppState;

use crate::views::docker::{DockerBuildView, DockerInfoView, DockerManageView};

async fn info() -> DockerInfoView {
    DockerInfoView::new()
}

async fn build() -> DockerBuildView {
    DockerBuildView::new()
}

async fn manage() -> DockerManageView {
    DockerManageView::new()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/docker", get(info))
        .route("/docker/build", get(build))
        .route("/docker/manage", get(manage))
}
