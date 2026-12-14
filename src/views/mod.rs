//! 템플릿에 넘기는 모델. 계산(활성 메뉴 표시, 좌표 계산 등)은 여기서 끝내고 템플릿은 출력만 한다.

use askama::Template;
use askama_web::WebTemplate;

use crate::content::{
    nav::{NAV, NavGroup},
    pages,
};

pub mod diagram;
pub mod docker;
pub mod integrated;
pub mod kubernetes;
pub mod openstack;
pub mod overview;

/// 메뉴 한 줄을 그릴 때 필요한 값.
pub struct NavLink {
    pub path: &'static str,
    pub label: &'static str,
    pub css: String,
}

pub struct NavSection {
    pub title: &'static str,
    pub links: Vec<NavLink>,
}

fn build_nav(current_path: &str) -> Vec<NavSection> {
    NAV.iter()
        .map(|group: &NavGroup| NavSection {
            title: group.title,
            links: group
                .items
                .iter()
                .map(|item| NavLink {
                    path: item.path,
                    label: item.label,
                    css: if item.path == current_path {
                        format!("{} on", item.css)
                    } else {
                        item.css.to_string()
                    },
                })
                .collect(),
        })
        .collect()
}

/// 모든 페이지가 공유하는 껍데기 정보(제목, 현재 경로, 메뉴).
pub struct Shell {
    pub title: &'static str,
    pub path: &'static str,
    pub nav: Vec<NavSection>,
}

impl Shell {
    /// 페이지 목록(`content::pages`)에 있는 경로로 만든다.
    pub fn for_path(path: &'static str) -> Self {
        let title = pages::find(path).map(|page| page.title).unwrap_or("");
        Self {
            title,
            path,
            nav: build_nav(path),
        }
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "not_found.html")]
pub struct NotFoundView {
    pub requested_path: String,
    pub nav: Vec<NavSection>,
}

impl NotFoundView {
    pub fn new(requested_path: String) -> Self {
        Self {
            requested_path,
            nav: build_nav(""),
        }
    }
}
