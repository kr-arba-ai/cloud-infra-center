//! 라우터 조립: 페이지 라우트 + /static + 404 + 압축·요청 로그.

use axum::{
    Router,
    extract::Request,
    http::{Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
};
use tower_http::{compression::CompressionLayer, services::ServeDir, trace::TraceLayer};

use crate::{
    config::Config,
    error::AppError,
    infra::{console::Console, exec::Executor},
    routes,
    state::AppState,
};

/// 실제 SSH 실행기를 쓰는 운영용 라우터.
pub fn build_router(config: &Config) -> Router {
    build_router_with(config, Executor::Ssh)
}

/// 실행기를 바꿔 끼울 수 있는 라우터. 테스트는 가짜 실행기를 넣는다.
pub fn build_router_with(config: &Config, executor: Executor) -> Router {
    let state = AppState {
        console: Console::new(config.into(), executor),
    };
    Router::new()
        .merge(routes::router())
        .nest_service("/static", ServeDir::new(&config.static_dir))
        .fallback(fallback)
        .layer(middleware::from_fn(reject_cross_origin_writes))
        .layer(middleware::from_fn(revalidate_static))
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// 정적 파일은 매번 서버에 새 것인지 물어보게 한다(ETag 로 바뀌지 않았으면 본문은 다시 받지 않는다).
/// 브라우저가 예전 diagram.js/app.css 를 붙들고 있어 화면이 이전 모양으로 보이는 일을 막는다.
async fn revalidate_static(request: Request, next: Next) -> Response {
    let is_static = request.uri().path().starts_with("/static/");
    let mut response = next.run(request).await;
    if is_static {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-cache"),
        );
    }
    response
}

/// 일치하는 라우트가 없을 때: 끝의 `/` 때문이면 없는 주소로 보내고, 아니면 404 페이지.
async fn fallback(uri: Uri) -> Response {
    let path = uri.path();
    if path.len() > 1 && path.ends_with('/') {
        return Redirect::permanent(path.trim_end_matches('/')).into_response();
    }
    AppError::NotFound {
        path: path.to_string(),
    }
    .into_response()
}

/// CSRF 방어. 이 서버는 실제 인프라를 바꾸는 POST를 받으므로, 브라우저가 다른 사이트에서
/// 보낸 쓰기 요청(Origin 이 Host 와 다름)은 거절한다. Origin 이 없는 요청(curl 등)은 통과한다.
async fn reject_cross_origin_writes(request: Request, next: Next) -> Response {
    let is_write = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if is_write {
        let header_text = |name| {
            request
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
        };
        if let Some(origin) = header_text(header::ORIGIN) {
            let origin_host = origin.split_once("://").map_or(origin, |(_, rest)| rest);
            if Some(origin_host) != header_text(header::HOST) {
                return (
                    StatusCode::FORBIDDEN,
                    "다른 사이트에서 보낸 요청은 허용되지 않습니다.",
                )
                    .into_response();
            }
        }
    }
    next.run(request).await
}
