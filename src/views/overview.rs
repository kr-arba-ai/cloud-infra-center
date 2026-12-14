//! 개요 페이지 `/`

use askama::Template;
use askama_web::WebTemplate;

use super::Shell;

#[derive(Template, WebTemplate)]
#[template(path = "pages/overview.html")]
pub struct OverviewView {
    pub shell: Shell,
}

impl OverviewView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/"),
        }
    }
}
