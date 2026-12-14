//! HAProxy 탭의 작업: 구성, 하위 서버 바꾸기, 삭제.

use std::net::Ipv4Addr;

use axum::{
    Form, Router,
    extract::State,
    response::Redirect,
    routing::post,
};

use super::integrated::{back, go, vm_target};
use crate::{
    infra::{
        console::{CloudState, JobStep, Pending, ServerInfo, Subject},
        haproxy::{self, Server},
        kubevip, openstack,
    },
    state::AppState,
    views::integrated::Tab,
};

/// 같은 이름이 여러 번 오는 폼(체크박스)은 (이름, 값) 목록으로 읽는다.
type Pairs = Form<Vec<(String, String)>>;

fn field<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

fn port_of(pairs: &[(String, String)], key: &str) -> Option<u16> {
    field(pairs, key)?.parse().ok().filter(|p| *p > 0)
}

fn private_ip(server: &ServerInfo) -> Option<Ipv4Addr> {
    server.private_ip.parse().ok()
}

/// 체크한 하위 서버. HAProxy VM 자신은 넣지 않는다.
fn chosen<'a>(
    cloud: &'a CloudState,
    pairs: &[(String, String)],
    balancers: &[String],
) -> Vec<(&'a ServerInfo, Server)> {
    cloud
        .servers
        .iter()
        .filter(|s| pairs.iter().any(|(k, v)| k == "backend" && v == &s.name))
        .filter(|s| !balancers.contains(&s.name))
        .filter_map(|s| {
            let server = Server {
                name: s.name.clone(),
                address: private_ip(s)?,
            };
            Some((s, server))
        })
        .collect()
}

/// 하위 서버에 시험용 웹 서버를 설치하는 단계. 접속할 수 없는 VM 이 있으면 None.
fn web_steps(
    cloud: &CloudState,
    backends: &[(&ServerInfo, Server)],
    vm_user: &str,
) -> Option<Vec<JobStep>> {
    backends
        .iter()
        .map(|(s, _)| {
            let (_, target) = vm_target(cloud, &s.name, vm_user)?;
            Some(JobStep::on_vm(target, haproxy::test_web_script()))
        })
        .collect()
}

fn pending(names: &[String], label: &str) -> Vec<Pending> {
    names
        .iter()
        .map(|n| Pending::new(Subject::Vm(n.clone()), label))
        .collect()
}

async fn setup(State(state): State<AppState>, Form(form): Pairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Haproxy, "no-state");
    };
    let user = &console.config.vm_user;
    let mut names: Vec<String> = Vec::new();
    for key in ["lb1", "lb2"] {
        if let Some(name) = field(&form, key) {
            names.push(name.to_string());
        }
    }
    if names.is_empty() || (names.len() == 2 && names[0] == names[1]) {
        return back(Tab::Haproxy, "lb-same");
    }
    // 켜져 있고 접속할 수 있으며, 쿠버네티스 노드가 아닌 VM 만 HAProxy 로 쓴다.
    let mut balancers: Vec<(String, Ipv4Addr)> = Vec::new();
    for name in &names {
        let in_cluster = cloud.workloads.get(name).is_some_and(|w| w.k8s.is_some());
        let target = vm_target(&cloud, name, user)
            .and_then(|(server, target)| Some((target, private_ip(server)?)));
        match target {
            Some(found) if !in_cluster => balancers.push(found),
            _ => return back(Tab::Haproxy, "bad-target"),
        }
    }
    let backends = chosen(&cloud, &form, &names);
    let (Some(listen), Some(port)) = (port_of(&form, "listen"), port_of(&form, "port")) else {
        return back(Tab::Haproxy, "lb-port");
    };
    if backends.is_empty() {
        return back(Tab::Haproxy, "lb-no-backend");
    }
    let servers: Vec<Server> = backends.iter().map(|(_, s)| s.clone()).collect();
    let Some(setup_script) = haproxy::setup_script(listen, port, &servers) else {
        return back(Tab::Haproxy, "bad-target");
    };

    // 2대면 VIP 가 필요하다: 같은 대역의 비어 있는 주소(이미 쓰던 VIP 는 다시 적용할 수 있다).
    let mut vip: Option<Ipv4Addr> = None;
    if balancers.len() == 2 {
        let current = cloud
            .workloads
            .values()
            .find_map(|w| w.lb.as_ref().and_then(|l| l.vip.clone()));
        let k8s_vip = cloud.workloads.values().find_map(|w| w.vip.clone());
        let mut used: Vec<&str> = cloud
            .servers
            .iter()
            .map(|s| s.private_ip.as_str())
            .collect();
        used.extend(k8s_vip.as_deref());
        let text = field(&form, "vip").unwrap_or_default();
        let master = balancers[0].1.to_string();
        let ok = kubevip::valid_vip(text, &master, &used)
            && current.as_deref().is_none_or(|c| c == text);
        match text.parse() {
            Ok(ip) if ok => vip = Some(ip),
            _ => return back(Tab::Haproxy, "lb-vip"),
        }
    }

    let project = &console.config.project;
    let controller = &console.config.controller;
    let mut steps = vec![JobStep::on_controller(
        controller,
        openstack::open_ports_script(project, listen, listen),
    )];
    if let Some(vip) = vip {
        let vip = vip.to_string();
        let members: Vec<&str> = names.iter().map(String::as_str).collect();
        let Some(reserve) =
            openstack::reserve_port_script(project, &vip, &members, haproxy::VIP_PORT)
        else {
            return back(Tab::Haproxy, "lb-vip");
        };
        steps.push(JobStep::on_controller(controller, reserve));
    }
    if field(&form, "web").is_some() && port == 80 {
        let Some(web) = web_steps(&cloud, &backends, user) else {
            return back(Tab::Haproxy, "lb-web");
        };
        steps.extend(web);
    }
    for (target, _) in &balancers {
        steps.push(JobStep::on_vm(target.clone(), setup_script.clone()));
    }
    if let Some(vip) = vip {
        for (index, (target, own)) in balancers.iter().enumerate() {
            let peer = balancers[1 - index].1;
            steps.push(JobStep::on_vm(
                target.clone(),
                haproxy::keepalived_script(vip, *own, peer, index == 0),
            ));
        }
        if field(&form, "fip").is_some() {
            steps.push(JobStep::on_controller(
                controller,
                haproxy::floating_script(project, vip),
            ));
        }
    }
    let mut touched = names.clone();
    touched.extend(servers.iter().map(|s| s.name.clone()));
    go(
        Tab::Haproxy,
        console
            .start_job(&format!("HAProxy 구성 · {}", names.join(", ")), steps)
            .inspect(|_| console.set_pending(pending(&touched, "HAProxy 구성 중…"))),
    )
}

/// 지금 HAProxy 가 설치된 VM 이름(이름순).
fn balancers(cloud: &CloudState) -> Vec<String> {
    let mut names: Vec<String> = cloud
        .workloads
        .iter()
        .filter(|(_, w)| w.lb.is_some())
        .map(|(n, _)| n.clone())
        .collect();
    names.sort();
    names
}

/// 하위 서버 목록을 바꿔 모든 HAProxy 에 다시 적용한다.
async fn backends(State(state): State<AppState>, Form(form): Pairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Haproxy, "no-state");
    };
    let user = &console.config.vm_user;
    let names = balancers(&cloud);
    if names.is_empty() {
        return back(Tab::Haproxy, "lb-none");
    }
    let backends = chosen(&cloud, &form, &names);
    let Some(port) = port_of(&form, "port") else {
        return back(Tab::Haproxy, "lb-port");
    };
    if backends.is_empty() {
        return back(Tab::Haproxy, "lb-no-backend");
    }
    let servers: Vec<Server> = backends.iter().map(|(_, s)| s.clone()).collect();
    let mut steps = Vec::new();
    if field(&form, "web").is_some() && port == 80 {
        let Some(web) = web_steps(&cloud, &backends, user) else {
            return back(Tab::Haproxy, "lb-web");
        };
        steps.extend(web);
    }
    for name in &names {
        let listen = cloud
            .workloads
            .get(name)
            .and_then(|w| w.lb.as_ref())
            .map(|l| l.port)
            .filter(|p| *p > 0)
            .unwrap_or(80);
        let (Some((_, target)), Some(script)) = (
            vm_target(&cloud, name, user),
            haproxy::setup_script(listen, port, &servers),
        ) else {
            return back(Tab::Haproxy, "bad-target");
        };
        steps.push(JobStep::on_vm(target, script));
    }
    go(
        Tab::Haproxy,
        console
            .start_job("HAProxy 하위 서버 적용", steps)
            .inspect(|_| console.set_pending(pending(&names, "설정 적용 중…"))),
    )
}

async fn remove(State(state): State<AppState>, Form(form): Pairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Haproxy, "no-state");
    };
    if field(&form, "confirm").is_none() {
        return back(Tab::Haproxy, "lb-confirm");
    }
    let names = balancers(&cloud);
    let mut steps = Vec::new();
    for name in &names {
        let Some((_, target)) = vm_target(&cloud, name, &console.config.vm_user) else {
            return back(Tab::Haproxy, "bad-target");
        };
        steps.push(JobStep::on_vm(target, haproxy::uninstall_script()));
    }
    if steps.is_empty() {
        return back(Tab::Haproxy, "lb-none");
    }
    let vip = cloud
        .workloads
        .values()
        .find_map(|w| w.lb.as_ref().and_then(|l| l.vip.as_deref()))
        .and_then(|v| v.parse().ok());
    if let Some(vip) = vip {
        steps.push(JobStep::on_controller(
            &console.config.controller,
            haproxy::release_script(&console.config.project, vip),
        ));
    }
    go(
        Tab::Haproxy,
        console
            .start_job("HAProxy 삭제", steps)
            .inspect(|_| console.set_pending(pending(&names, "삭제 중…"))),
    )
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/integrated/lb/setup", post(setup))
        .route("/integrated/lb/backends", post(backends))
        .route("/integrated/lb/remove", post(remove))
}
