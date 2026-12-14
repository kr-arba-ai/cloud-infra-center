//! 모든 핸들러가 공유하는 애플리케이션 상태.

use std::sync::Arc;

use crate::infra::console::Console;

#[derive(Clone)]
pub struct AppState {
    pub console: Arc<Console>,
}
