//! URL = 파일. 솔루션마다 파일 하나, 각 파일은 자기 URL의 핸들러만 가진다.

use axum::Router;

use crate::state::AppState;

pub mod docker;
pub mod haproxy;
pub mod integrated;
pub mod kubernetes;
pub mod openstack;
pub mod overview;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(overview::router())
        .merge(openstack::router())
        .merge(docker::router())
        .merge(kubernetes::router())
        .merge(integrated::router())
        .merge(haproxy::router())
}
