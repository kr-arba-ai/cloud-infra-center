//! Kubernetes 페이지: 안내 · 구축 가이드 · 운영

use axum::{Router, routing::get};

use crate::state::AppState;

use crate::views::kubernetes::{KubernetesBuildView, KubernetesInfoView, KubernetesManageView};

async fn info() -> KubernetesInfoView {
    KubernetesInfoView::new()
}

async fn build() -> KubernetesBuildView {
    KubernetesBuildView::new()
}

async fn manage() -> KubernetesManageView {
    KubernetesManageView::new()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/k8s", get(info))
        .route("/k8s/build", get(build))
        .route("/k8s/manage", get(manage))
}
