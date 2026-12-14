//! Kubernetes 페이지 3종

use askama::Template;
use askama_web::WebTemplate;

use super::Shell;
use crate::content::{
    glossary::{CommandRow, KUBECTL_COMMANDS, KUBERNETES_OBJECTS, Term},
    steps::{KUBERNETES_STEPS, Step},
};

#[derive(Template, WebTemplate)]
#[template(path = "pages/k8s_info.html")]
pub struct KubernetesInfoView {
    pub shell: Shell,
    pub objects: &'static [Term],
}

impl KubernetesInfoView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/k8s"),
            objects: KUBERNETES_OBJECTS,
        }
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/k8s_build.html")]
pub struct KubernetesBuildView {
    pub shell: Shell,
    pub steps: &'static [Step],
}

impl KubernetesBuildView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/k8s/build"),
            steps: KUBERNETES_STEPS,
        }
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/k8s_manage.html")]
pub struct KubernetesManageView {
    pub shell: Shell,
    pub commands: &'static [CommandRow],
}

impl KubernetesManageView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/k8s/manage"),
            commands: KUBECTL_COMMANDS,
        }
    }
}
