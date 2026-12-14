//! OpenStack 페이지: 안내 · 구축 가이드 · 노드/VM 관리

use axum::{Router, routing::get};

use crate::state::AppState;

use crate::views::openstack::{OpenstackBuildView, OpenstackInfoView, OpenstackManageView};

async fn info() -> OpenstackInfoView {
    OpenstackInfoView::new()
}

async fn build() -> OpenstackBuildView {
    OpenstackBuildView::new()
}

async fn manage() -> OpenstackManageView {
    OpenstackManageView::new()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/openstack", get(info))
        .route("/openstack/build", get(build))
        .route("/openstack/manage", get(manage))
}
