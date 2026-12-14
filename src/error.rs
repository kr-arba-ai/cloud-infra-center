//! 공통 오류. 지금은 "페이지 없음"만 있으면 충분하다.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::views::NotFoundView;

pub enum AppError {
    NotFound { path: String },
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::NotFound { path } => {
                (StatusCode::NOT_FOUND, NotFoundView::new(path)).into_response()
            }
        }
    }
}
