//! Docker 페이지 3종

use askama::Template;
use askama_web::WebTemplate;

use super::Shell;
use crate::content::{
    glossary::{CommandRow, DOCKER_CONTAINER_COMMANDS, DOCKER_TERMS, Term},
    steps::{DOCKER_STEPS, Step},
};

/// Dockerfile 한 줄과 그 줄이 만드는 레이어 색.
pub struct DockerfileLine {
    pub instruction: &'static str,
    pub color: &'static str,
    /// 레이어가 쌓이는 CSS 애니메이션 지연(초)
    pub delay: String,
}

const DOCKERFILE: [(&str, &str); 6] = [
    ("FROM node:20-alpine", "#64748b"),
    ("WORKDIR /app", "#2088f0"),
    ("COPY package*.json ./", "#4f5bd5"),
    ("RUN npm ci", "#7c3aed"),
    ("COPY . .", "#db2777"),
    (r#"CMD ["node","server.js"]"#, "#e8484f"),
];

fn dockerfile_lines() -> Vec<DockerfileLine> {
    DOCKERFILE
        .iter()
        .enumerate()
        .map(|(index, (instruction, color))| DockerfileLine {
            instruction,
            color,
            delay: format!("{:.2}", index as f64 * 0.5),
        })
        .collect()
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/docker_info.html")]
pub struct DockerInfoView {
    pub shell: Shell,
    pub terms: &'static [Term],
}

impl DockerInfoView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/docker"),
            terms: DOCKER_TERMS,
        }
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/docker_build.html")]
pub struct DockerBuildView {
    pub shell: Shell,
    pub steps: &'static [Step],
}

impl DockerBuildView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/docker/build"),
            steps: DOCKER_STEPS,
        }
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/docker_manage.html")]
pub struct DockerManageView {
    pub shell: Shell,
    pub dockerfile: Vec<DockerfileLine>,
    pub commands: &'static [CommandRow],
}

impl DockerManageView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/docker/manage"),
            dockerfile: dockerfile_lines(),
            commands: DOCKER_CONTAINER_COMMANDS,
        }
    }
}
