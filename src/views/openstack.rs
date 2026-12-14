//! OpenStack 페이지 3종

use askama::Template;
use askama_web::WebTemplate;

use super::Shell;
use crate::content::{
    glossary::{CommandRow, OPENSTACK_NODE_COMMANDS, OPENSTACK_TERMS, OPENSTACK_VM_COMMANDS, Term},
    steps::{OPENSTACK_STEPS, Step},
};

/// 서비스 맵 SVG에서 노드 하나. 좌표는 서버에서 계산해 문자열로 넘긴다.
pub struct ServiceNode {
    pub name: &'static str,
    pub role: &'static str,
    pub x: String,
    pub y: String,
    pub rect_x: String,
    pub rect_y: String,
    pub label_y: String,
    pub role_y: String,
    pub delay: String,
}

/// (이름, 역할, 각도) — 각도는 중심(API 버스) 기준 배치용
const SERVICES: [(&str, &str, f64); 6] = [
    ("Keystone", "인증 · 권한", -90.0),
    ("Nova", "컴퓨트(VM)", -30.0),
    ("Neutron", "네트워크", 30.0),
    ("Glance", "이미지", 90.0),
    ("Cinder", "블록 스토리지", 150.0),
    ("Horizon", "웹 대시보드", 210.0),
];

pub const MAP_CENTER_X: f64 = 300.0;
pub const MAP_CENTER_Y: f64 = 190.0;
const MAP_RADIUS: f64 = 140.0;

fn service_nodes() -> Vec<ServiceNode> {
    SERVICES
        .iter()
        .enumerate()
        .map(|(index, (name, role, angle))| {
            let radians = angle.to_radians();
            let x = MAP_CENTER_X + MAP_RADIUS * radians.cos();
            let y = MAP_CENTER_Y + MAP_RADIUS * radians.sin() * 0.95;
            ServiceNode {
                name,
                role,
                x: format!("{x:.1}"),
                y: format!("{y:.1}"),
                rect_x: format!("{:.1}", x - 46.0),
                rect_y: format!("{:.1}", y - 24.0),
                label_y: format!("{:.1}", y - 3.0),
                role_y: format!("{:.1}", y + 14.0),
                delay: format!("{:.2}", index as f64 * 0.12),
            }
        })
        .collect()
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/openstack_info.html")]
pub struct OpenstackInfoView {
    pub shell: Shell,
    pub nodes: Vec<ServiceNode>,
    pub terms: &'static [Term],
}

impl OpenstackInfoView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/openstack"),
            nodes: service_nodes(),
            terms: OPENSTACK_TERMS,
        }
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/openstack_build.html")]
pub struct OpenstackBuildView {
    pub shell: Shell,
    pub steps: &'static [Step],
}

impl OpenstackBuildView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/openstack/build"),
            steps: OPENSTACK_STEPS,
        }
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/openstack_manage.html")]
pub struct OpenstackManageView {
    pub shell: Shell,
    pub vm_commands: &'static [CommandRow],
    pub node_commands: &'static [CommandRow],
}

impl OpenstackManageView {
    pub fn new() -> Self {
        Self {
            shell: Shell::for_path("/openstack/manage"),
            vm_commands: OPENSTACK_VM_COMMANDS,
            node_commands: OPENSTACK_NODE_COMMANDS,
        }
    }
}
