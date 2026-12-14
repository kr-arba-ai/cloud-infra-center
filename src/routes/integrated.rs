//! 통합 구축 콘솔 `/integrated`.
//!
//! 화면(GET)은 공유 콘솔의 스냅샷만 읽는다. 작업(POST)은 입력을 검증한 뒤 백그라운드 작업으로
//! 시작하고 곧바로 화면으로 돌아간다(303). 진행 상황은 화면이 주기적으로 새로 고쳐 보여 준다.

use axum::{
    Form, Router,
    extract::{Path, Query, State},
    response::Redirect,
    routing::{get, post},
};
use serde::Deserialize;

use crate::{
    infra::{
        console::{CloudState, JobStep, Pending, ServerInfo, Subject},
        docker, dockerfile, github, kubernetes, kubevip, openstack,
        workload::K8sRole,
    },
    state::AppState,
    views::integrated::{IntegratedView, Tab},
};

#[derive(Deserialize, Default)]
pub struct ConsoleQuery {
    pub tab: Option<String>,
    pub select: Option<String>,
    pub notice: Option<String>,
}

async fn page(State(state): State<AppState>, Query(query): Query<ConsoleQuery>) -> IntegratedView {
    state.console.refresh_if_stale();
    if Tab::from_key(query.tab.as_deref()) == Tab::Github {
        state.console.gh_refresh_if_stale();
    }
    IntegratedView::new(&state.console, &query)
}

#[derive(Deserialize)]
pub struct CreateVmForm {
    pub name: String,
    pub flavor: String,
    pub image: String,
    /// 체크박스: 체크되면 "on" 이 온다
    pub floating: Option<String>,
}

pub(super) fn back(tab: Tab, notice: &str) -> Redirect {
    Redirect::to(&format!("/integrated?tab={}&notice={notice}", tab.key()))
}

async fn create_vm(State(state): State<AppState>, Form(form): Form<CreateVmForm>) -> Redirect {
    let console = &state.console;
    let Some(name) = openstack::vm_name(&form.name) else {
        return back(Tab::Openstack, "bad-name");
    };
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Openstack, "no-state");
    };
    if cloud.servers.iter().any(|server| server.name == name) {
        return back(Tab::Openstack, "exists");
    }
    // 사용자가 보낸 문자열을 그대로 쓰지 않고, 현재 클라우드에 있는 항목과 대조한다.
    let flavor = cloud
        .flavors
        .iter()
        .find(|f| f.name == form.flavor)
        .map(|f| f.name.clone());
    let image = cloud
        .images
        .iter()
        .find(|i| i.name == form.image)
        .map(|i| i.name.clone());
    let (Some(flavor), Some(image)) = (flavor, image) else {
        return back(Tab::Openstack, "bad-choice");
    };

    let script = openstack::create_vm_script(
        &console.config.project,
        &name,
        &flavor,
        &image,
        form.floating.is_some(),
    );
    let started = console
        .start_job(
            &format!("VM 생성 · {name}"),
            vec![JobStep::on_controller(&console.config.controller, script)],
        )
        .inspect(|_| {
            console.set_pending(vec![Pending::new(Subject::NewVm(name.clone()), "생성 중…")]);
        });
    back(
        Tab::Openstack,
        if started.is_ok() { "started" } else { "busy" },
    )
}

async fn vm_action(
    State(state): State<AppState>,
    Path((name, action)): Path<(String, String)>,
) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Openstack, "no-state");
    };
    if !cloud.servers.iter().any(|server| server.name == name) {
        return back(Tab::Openstack, "unknown-vm");
    }
    let Some(script) = openstack::server_action_script(&console.config.project, &action, &name)
    else {
        return back(Tab::Openstack, "bad-action");
    };
    let started = console
        .start_job(
            &format!("{action} · {name}"),
            vec![JobStep::on_controller(&console.config.controller, script)],
        )
        .inspect(|_| {
            let label = match action.as_str() {
                "stop" => "중지 중…",
                "start" => "시작 중…",
                "reboot" => "재부팅 중…",
                _ => "삭제 중…",
            };
            console.set_pending(vec![Pending::new(Subject::Vm(name.clone()), label)]);
        });
    back(
        Tab::Openstack,
        if started.is_ok() { "started" } else { "busy" },
    )
}

/// 새로 고침·지우기 폼이 보내는 현재 탭. 없으면 OpenStack.
#[derive(Deserialize, Default)]
pub struct TabForm {
    pub tab: Option<String>,
}

fn tab_of(form: &TabForm) -> Tab {
    Tab::ALL
        .into_iter()
        .find(|tab| Some(tab.key()) == form.tab.as_deref())
        .unwrap_or(Tab::Openstack)
}

/// 같은 탭으로 돌아오되 터미널 위치(#term)로 보내지 않는다. 보던 자리는 diagram.js 가 되살린다.
fn stay(tab: Tab, notice: &str) -> Redirect {
    Redirect::to(&format!("/integrated?tab={}&notice={notice}", tab.key()))
}

async fn refresh(State(state): State<AppState>, Form(form): Form<TabForm>) -> Redirect {
    state.console.refresh_now();
    stay(tab_of(&form), "refreshing")
}

async fn cancel_job(State(state): State<AppState>, Form(form): Form<TabForm>) -> Redirect {
    let notice = if state.console.cancel_job() {
        "cancelled"
    } else {
        "no-job"
    };
    stay(tab_of(&form), notice)
}

async fn clear_log(State(state): State<AppState>, Form(form): Form<TabForm>) -> Redirect {
    state.console.clear_log();
    stay(tab_of(&form), "cleared")
}

/// 이 VM이 Docker/K8s 작업 대상(켜져 있고, Floating IP가 있고, Ubuntu)일 때만 접속 주소를 돌려준다.
pub(super) fn vm_target<'a>(
    cloud: &'a CloudState,
    name: &str,
    vm_user: &str,
) -> Option<(&'a ServerInfo, String)> {
    let server = cloud
        .servers
        .iter()
        .find(|s| s.name == name && s.is_workload_target())?;
    let address = format!("{vm_user}@{}", server.floating_ip.as_ref()?);
    Some((server, address))
}

pub(super) fn go(tab: Tab, started: Result<(), crate::infra::console::Busy>) -> Redirect {
    back(tab, if started.is_ok() { "started" } else { "busy" })
}

// ───────────── Docker ─────────────

#[derive(Deserialize)]
pub struct DockerInstallForm {
    pub vm: String,
}

async fn docker_install(
    State(state): State<AppState>,
    Form(form): Form<DockerInstallForm>,
) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Docker, "no-state");
    };
    let Some((_, target)) = vm_target(&cloud, &form.vm, &console.config.vm_user) else {
        return back(Tab::Docker, "bad-target");
    };
    go(
        Tab::Docker,
        console
            .start_job(
                &format!("Docker 설치 · {}", form.vm),
                vec![JobStep::on_vm(target, docker::install_script())],
            )
            .inspect(|_| {
                console.set_pending(vec![Pending::new(
                    Subject::Vm(form.vm.clone()),
                    "Docker 설치 중…",
                )]);
            }),
    )
}

#[derive(Deserialize)]
pub struct DockerRunForm {
    pub vm: String,
    pub name: String,
    pub image: String,
    pub port: String,
    pub container_port: Option<String>,
}

async fn docker_run(State(state): State<AppState>, Form(form): Form<DockerRunForm>) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Docker, "no-state");
    };
    let Some((server, target)) = vm_target(&cloud, &form.vm, &console.config.vm_user) else {
        return back(Tab::Docker, "bad-target");
    };
    let installed = cloud.workloads.get(&server.name).is_some_and(|w| w.docker);
    if !installed {
        return back(Tab::Docker, "no-docker");
    }
    let (Some(name), Some(image), Some(port)) = (
        docker::container_name(&form.name),
        docker::image_ref(&form.image),
        docker::host_port(&form.port),
    ) else {
        return back(Tab::Docker, "bad-container");
    };
    let container_port = form
        .container_port
        .as_deref()
        .and_then(docker::host_port)
        .unwrap_or(80);
    let container_port = if form
        .container_port
        .as_deref()
        .is_some_and(|p| p.trim() == "80")
    {
        80
    } else {
        container_port
    };
    let title = format!("컨테이너 실행 · {name} ({})", server.name);
    go(
        Tab::Docker,
        console
            .start_job(
                &title,
                vec![
                    JobStep::on_controller(
                        &console.config.controller,
                        openstack::open_ports_script(&console.config.project, port, port),
                    ),
                    JobStep::on_vm(
                        target,
                        docker::run_script(&name, &image, port, container_port),
                    ),
                ],
            )
            .inspect(|_| {
                console.set_pending(vec![Pending::new(
                    Subject::NewContainer {
                        vm: server.name.clone(),
                        name: name.clone(),
                        image: image.clone(),
                    },
                    "실행 준비 중…",
                )]);
            }),
    )
}

async fn docker_container_action(
    State(state): State<AppState>,
    Path((vm, name, action)): Path<(String, String, String)>,
) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Docker, "no-state");
    };
    let Some((server, target)) = vm_target(&cloud, &vm, &console.config.vm_user) else {
        return back(Tab::Docker, "bad-target");
    };
    let known = cloud
        .workloads
        .get(&server.name)
        .is_some_and(|w| w.containers.iter().any(|c| c.name == name));
    if !known {
        return back(Tab::Docker, "unknown-container");
    }
    let Some(script) = docker::action_script(&action, &name) else {
        return back(Tab::Docker, "bad-action");
    };
    go(
        Tab::Docker,
        console
            .start_job(
                &format!("docker {action} · {name}"),
                vec![JobStep::on_vm(target, script)],
            )
            .inspect(|_| {
                let label = match action.as_str() {
                    "stop" => "중지 중…",
                    "start" => "시작 중…",
                    "restart" => "재시작 중…",
                    _ => "삭제 중…",
                };
                console.set_pending(vec![Pending::new(
                    Subject::Container {
                        vm: server.name.clone(),
                        name: name.clone(),
                    },
                    label,
                )]);
            }),
    )
}

/// 앱(이름-해시 로 이어지는 Pod 들)의 지금 Pod 이름들.
fn app_pods(cloud: &CloudState, app: &str) -> Vec<String> {
    let prefix = format!("{app}-");
    cloud
        .workloads
        .values()
        .filter(|w| w.k8s == Some(K8sRole::Master))
        .flat_map(|w| w.pods.iter())
        .filter(|p| p.namespace == "default" && p.name.starts_with(&prefix))
        .map(|p| p.name.clone())
        .collect::<std::collections::BTreeSet<_>>() // 컨트롤 플레인마다 같은 목록을 들고 있으니 겹침을 없앤다
        .into_iter()
        .collect()
}

/// 새 Pod 들이 놓일 VM 이름들: 워커에 돌아가며 하나씩(워커가 없으면 마스터). 쿠버네티스가 고르게 퍼뜨리는 것과 같은 모양이다.
fn ghost_pod_nodes(cloud: &CloudState, count: u32) -> Vec<String> {
    let role = |s: &&ServerInfo, wanted: K8sRole| {
        cloud
            .workloads
            .get(&s.name)
            .is_some_and(|w| w.k8s == Some(wanted))
    };
    let mut names: Vec<String> = cloud
        .servers
        .iter()
        .filter(|s| role(s, K8sRole::Worker))
        .map(|s| s.name.clone())
        .collect();
    names.sort();
    if names.is_empty() {
        names = cloud
            .servers
            .iter()
            .filter(|s| role(s, K8sRole::Master))
            .map(|s| s.name.clone())
            .take(1)
            .collect();
    }
    if names.is_empty() {
        return Vec::new();
    }
    (0..count as usize)
        .map(|i| names[i % names.len()].clone())
        .collect()
}

/// 배포하는 동안 구성도에 보일 "준비 중" 표시: 이미 있는 앱이면 그 Pod 들이 "갱신 중…", 처음이면 흐린 새 Pod 자리를 미리 잡는다.
fn deploy_pending(cloud: &CloudState, app: &str, replicas: u32, image: &str) -> Vec<Pending> {
    let existing = app_pods(cloud, app);
    if !existing.is_empty() {
        return existing
            .into_iter()
            .map(|p| Pending::new(Subject::Pod(p), "갱신 중…"))
            .collect();
    }
    ghost_pod_nodes(cloud, replicas)
        .into_iter()
        .enumerate()
        .map(|(i, node)| {
            Pending::new(
                Subject::NewPod {
                    node,
                    name: format!("{app}-새 Pod {}", i + 1),
                    image: image.to_string(),
                },
                "생성 중…",
            )
        })
        .collect()
}

// ───────────── Kubernetes ─────────────

/// 같은 키가 여러 번 오는 폼(체크박스 여러 개)을 위해 (키, 값) 쌍으로 받는다.
type FormPairs = Form<Vec<(String, String)>>;

fn field<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

async fn k8s_build(State(state): State<AppState>, Form(pairs): FormPairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Kubernetes, "no-state");
    };
    let user = &console.config.vm_user;
    let Some(master_name) = field(&pairs, "master") else {
        return back(Tab::Kubernetes, "bad-target");
    };
    let worker_names: Vec<&str> = pairs
        .iter()
        .filter(|(k, _)| k == "worker")
        .map(|(_, v)| v.as_str())
        .collect();
    let has_cplane = pairs.iter().any(|(k, _)| k == "cplane");
    if worker_names.is_empty() && !has_cplane {
        return back(Tab::Kubernetes, "need-worker");
    }
    let Some((master, master_target)) = vm_target(&cloud, master_name, user) else {
        return back(Tab::Kubernetes, "bad-target");
    };
    // 추가 컨트롤 플레인(선택): 마스터와 같은 방식으로 kubeadm join --control-plane 한다.
    let mut extra_cps: Vec<(&ServerInfo, String)> = Vec::new();
    for (_, name) in pairs.iter().filter(|(k, _)| k == "cplane") {
        match vm_target(&cloud, name, user) {
            Some((server, target))
                if server.name != master.name
                    && !extra_cps.iter().any(|(s, _)| s.name == server.name) =>
            {
                extra_cps.push((server, target));
            }
            _ => return back(Tab::Kubernetes, "bad-target"),
        }
    }
    let mut workers = Vec::new();
    for name in &worker_names {
        match vm_target(&cloud, name, user) {
            Some((server, target))
                if server.name != master.name
                    && !extra_cps.iter().any(|(s, _)| s.name == server.name)
                    && !workers
                        .iter()
                        .any(|(s, _): &(&ServerInfo, String)| s.name == server.name) =>
            {
                workers.push((server, target));
            }
            _ => return back(Tab::Kubernetes, "bad-target"),
        }
    }
    // kubeadm 요구사항: 컨트롤 플레인(마스터)만 vCPU 2개 이상. 워커는 1개여도 된다.
    let enough_cpu = |server: &ServerInfo| {
        cloud
            .flavors
            .iter()
            .any(|f| f.name == server.flavor && f.vcpus >= 2)
    };
    if !enough_cpu(master) || extra_cps.iter().any(|(s, _)| !enough_cpu(s)) {
        return back(Tab::Kubernetes, "k8s-flavor");
    }
    let already = |name: &str| cloud.workloads.get(name).is_some_and(|w| w.k8s.is_some());
    if already(&master.name)
        || workers.iter().any(|(s, _)| already(&s.name))
        || extra_cps.iter().any(|(s, _)| already(&s.name))
    {
        return back(Tab::Kubernetes, "k8s-exists");
    }
    let Some(init) = kubernetes::init_master_script(&master.private_ip) else {
        return back(Tab::Kubernetes, "bad-target");
    };

    let mut steps = vec![JobStep::on_vm(
        master_target.clone(),
        kubernetes::prepare_node_script(),
    )];
    for (_, target) in extra_cps.iter().chain(workers.iter()) {
        steps.push(JobStep::on_vm(
            target.clone(),
            kubernetes::prepare_node_script(),
        ));
    }
    steps.push(JobStep::on_vm(master_target.clone(), init));
    for (_, target) in &extra_cps {
        steps.push(JobStep::on_vm(
            master_target.clone(),
            kubernetes::print_control_plane_join_script(),
        ));
        steps.push(JobStep::on_vm_from_previous(target.clone(), |previous| {
            kubernetes::extract_control_plane_join_command(previous)
                .map(|command| kubernetes::join_script(&command))
        }));
    }
    for (_, target) in &workers {
        steps.push(JobStep::on_vm(
            master_target.clone(),
            kubernetes::print_join_command_script(),
        ));
        steps.push(JobStep::on_vm_from_previous(target.clone(), |previous| {
            kubernetes::extract_join_command(previous)
                .map(|command| kubernetes::join_script(&command))
        }));
    }
    go(
        Tab::Kubernetes,
        console
            .start_job(
                &format!("Kubernetes 클러스터 구축 · {}", master.name),
                steps,
            )
            .inspect(|_| {
                console.set_pending(
                    std::iter::once(master.name.clone())
                        .chain(extra_cps.iter().map(|(s, _)| s.name.clone()))
                        .chain(workers.iter().map(|(s, _)| s.name.clone()))
                        .map(|n| Pending::new(Subject::Vm(n), "K8s 구성 중…"))
                        .collect(),
                );
            }),
    )
}

/// 이미 있는 클러스터에 컨트롤 플레인을 더한다(HA). 클러스터를 다시 만들지 않는다.
async fn k8s_add_control_plane(State(state): State<AppState>, Form(pairs): FormPairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Kubernetes, "no-state");
    };
    let user = &console.config.vm_user;
    let Some((master, master_target)) = k8s_master(&cloud, user) else {
        return back(Tab::Kubernetes, "bad-target");
    };
    let mut nodes: Vec<(&ServerInfo, String)> = Vec::new();
    for (_, name) in pairs.iter().filter(|(k, _)| k == "cplane") {
        match vm_target(&cloud, name, user) {
            Some((server, target))
                if server.name != master.name
                    && !nodes.iter().any(|(s, _)| s.name == server.name) =>
            {
                nodes.push((server, target));
            }
            _ => return back(Tab::Kubernetes, "bad-target"),
        }
    }
    if nodes.is_empty() {
        return back(Tab::Kubernetes, "need-worker");
    }
    let enough_cpu = |server: &ServerInfo| {
        cloud
            .flavors
            .iter()
            .any(|f| f.name == server.flavor && f.vcpus >= 2)
    };
    if nodes.iter().any(|(s, _)| !enough_cpu(s)) {
        return back(Tab::Kubernetes, "k8s-flavor");
    }
    let already = |name: &str| cloud.workloads.get(name).is_some_and(|w| w.k8s.is_some());
    if nodes.iter().any(|(s, _)| already(&s.name)) {
        return back(Tab::Kubernetes, "k8s-exists");
    }
    let Some(endpoint) = kubernetes::set_control_plane_endpoint_script(&master.private_ip) else {
        return back(Tab::Kubernetes, "bad-target");
    };
    let mut steps = Vec::new();
    for (_, target) in &nodes {
        steps.push(JobStep::on_vm(
            target.clone(),
            kubernetes::prepare_node_script(),
        ));
    }
    steps.push(JobStep::on_vm(master_target.clone(), endpoint));
    for (_, target) in &nodes {
        steps.push(JobStep::on_vm(
            master_target.clone(),
            kubernetes::print_control_plane_join_script(),
        ));
        steps.push(JobStep::on_vm_from_previous(target.clone(), |previous| {
            kubernetes::extract_control_plane_join_command(previous)
                .map(|command| kubernetes::join_script(&command))
        }));
    }
    go(
        Tab::Kubernetes,
        console
            .start_job(
                &format!(
                    "컨트롤 플레인 추가 · {}",
                    nodes
                        .iter()
                        .map(|(s, _)| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                steps,
            )
            .inspect(|_| {
                console.set_pending(
                    nodes
                        .iter()
                        .map(|(s, _)| Pending::new(Subject::Vm(s.name.clone()), "K8s 구성 중…"))
                        .collect(),
                );
            }),
    )
}

/// 컨트롤 플레인 앞에 kube-vip 의 가상 IP 를 둔다. 접속 주소를 바꾸는 작업이라 확인 체크가 있어야 시작한다.
async fn k8s_vip(State(state): State<AppState>, Form(pairs): FormPairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Kubernetes, "no-state");
    };
    let user = &console.config.vm_user;
    let Some((master, master_target)) = k8s_master(&cloud, user) else {
        return back(Tab::Kubernetes, "no-cluster");
    };
    if field(&pairs, "confirm").is_none() {
        return back(Tab::Kubernetes, "vip-confirm");
    }
    let vip = field(&pairs, "vip").unwrap_or_default().trim().to_string();
    // 이미 구성한 VIP 를 다시 적용하는 것(예: CP 추가 뒤)은 허용한다.
    let current = cloud.workloads.values().find_map(|w| w.vip.clone());
    let used: Vec<&str> = cloud
        .servers
        .iter()
        .map(|s| s.private_ip.as_str())
        .collect();
    if !kubevip::valid_vip(&vip, &master.private_ip, &used)
        || current.as_ref().is_some_and(|c| c != &vip)
    {
        return back(Tab::Kubernetes, "vip-bad");
    }
    // 클러스터에 든 노드 전부에 접속할 수 있어야 한다(하나라도 빠지면 주소가 섞인다).
    let role = |name: &str| cloud.workloads.get(name).and_then(|w| w.k8s);
    let mut planes: Vec<(String, String)> = Vec::new();
    let mut workers: Vec<(String, String)> = Vec::new();
    for server in &cloud.servers {
        let Some(kind) = role(&server.name) else {
            continue;
        };
        let Some((_, target)) = vm_target(&cloud, &server.name, user) else {
            return back(Tab::Kubernetes, "vip-nodes");
        };
        match kind {
            K8sRole::Master => planes.push((server.name.clone(), target)),
            K8sRole::Worker => workers.push((server.name.clone(), target)),
        }
    }
    planes.sort();
    workers.sort();
    let all_found = cloud.workloads.get(&master.name).is_some_and(|w| {
        !w.k8s_nodes.is_empty()
            && w.k8s_nodes.iter().all(|n| {
                planes
                    .iter()
                    .chain(&workers)
                    .any(|(name, _)| name == &n.name)
            })
    });
    if !all_found {
        return back(Tab::Kubernetes, "vip-nodes");
    }
    let names: Vec<&str> = planes.iter().map(|(n, _)| n.as_str()).collect();
    let Some(reserve) = openstack::reserve_vip_script(&console.config.project, &vip, &names) else {
        return back(Tab::Kubernetes, "vip-bad");
    };
    let balance = field(&pairs, "lb").is_some();
    // 외부 접속을 고르면 VIP 에 Floating IP 를 붙이고, 그 주소도 API 인증서에 넣는다.
    let external = field(&pairs, "fip").is_some();
    let project = &console.config.project;
    let controller = &console.config.controller;
    let mut steps = vec![JobStep::on_controller(controller, reserve)];
    for (_, target) in &planes {
        if external {
            let Some(floating) = openstack::vip_floating_script(project, &vip, false) else {
                return back(Tab::Kubernetes, "vip-bad");
            };
            steps.push(JobStep::on_controller(controller, floating));
            let vip = vip.clone();
            steps.push(JobStep::on_vm_from_previous(
                target.clone(),
                move |previous| {
                    kubevip::extract_floating(previous)
                        .map(|ip| kubevip::cert_script(&vip, Some(&ip)))
                },
            ));
        } else {
            steps.push(JobStep::on_vm(
                target.clone(),
                kubevip::cert_script(&vip, None),
            ));
        }
    }
    for (_, target) in &planes {
        steps.push(JobStep::on_vm(
            target.clone(),
            kubevip::install_script(&vip, balance),
        ));
    }
    for (_, target) in &planes {
        steps.push(JobStep::on_vm(
            target.clone(),
            kubevip::switch_script(&vip, true),
        ));
    }
    for (_, target) in &workers {
        steps.push(JobStep::on_vm(
            target.clone(),
            kubevip::switch_script(&vip, false),
        ));
    }
    steps.push(JobStep::on_vm(master_target, kubevip::finish_script(&vip)));
    if external && let Some(check) = openstack::vip_floating_script(project, &vip, true) {
        steps.push(JobStep::on_controller(controller, check));
    }
    go(
        Tab::Kubernetes,
        console
            .start_job(&format!("API VIP 구성 · {vip}"), steps)
            .inspect(|_| {
                console.set_pending(
                    planes
                        .iter()
                        .chain(&workers)
                        .map(|(n, _)| Pending::new(Subject::Vm(n.clone()), "VIP 구성 중…"))
                        .collect(),
                );
            }),
    )
}

/// 클러스터의 마스터 VM(접속 주소 포함)을 찾는다.
fn k8s_master<'a>(cloud: &'a CloudState, vm_user: &str) -> Option<(&'a ServerInfo, String)> {
    cloud
        .servers
        .iter()
        .find(|s| {
            cloud
                .workloads
                .get(&s.name)
                .is_some_and(|w| w.k8s == Some(K8sRole::Master))
        })
        .and_then(|s| vm_target(cloud, &s.name, vm_user))
}

async fn k8s_deploy(State(state): State<AppState>, Form(pairs): FormPairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Kubernetes, "no-state");
    };
    let Some((_, target)) = k8s_master(&cloud, &console.config.vm_user) else {
        return back(Tab::Kubernetes, "no-cluster");
    };
    let (Some(name), Some(image), Some(replicas)) = (
        field(&pairs, "name").and_then(kubernetes::resource_name),
        field(&pairs, "image").and_then(docker::image_ref),
        field(&pairs, "replicas").and_then(kubernetes::replicas),
    ) else {
        return back(Tab::Kubernetes, "bad-app");
    };
    go(
        Tab::Kubernetes,
        console
            .start_job(
                &format!("앱 배포 · {name}"),
                vec![
                    JobStep::on_controller(
                        &console.config.controller,
                        openstack::open_ports_script(&console.config.project, 30000, 32767),
                    ),
                    JobStep::on_vm(
                        target,
                        kubernetes::deploy_script(&name, &image, replicas, 80),
                    ),
                ],
            )
            .inspect(|_| {
                console.set_pending(deploy_pending(&cloud, &name, replicas, &image));
            }),
    )
}

async fn k8s_scale(State(state): State<AppState>, Form(pairs): FormPairs) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Kubernetes, "no-state");
    };
    let Some((_, target)) = k8s_master(&cloud, &console.config.vm_user) else {
        return back(Tab::Kubernetes, "no-cluster");
    };
    let (Some(name), Some(replicas)) = (
        field(&pairs, "name").and_then(kubernetes::resource_name),
        field(&pairs, "replicas").and_then(kubernetes::replicas),
    ) else {
        return back(Tab::Kubernetes, "bad-app");
    };
    go(
        Tab::Kubernetes,
        console
            .start_job(
                &format!("스케일 · {name} → {replicas}"),
                vec![JobStep::on_vm(
                    target,
                    kubernetes::scale_script(&name, replicas),
                )],
            )
            .inspect(|_| {
                console.set_pending(
                    app_pods(&cloud, &name)
                        .into_iter()
                        .map(|p| Pending::new(Subject::Pod(p), "조정 중…"))
                        .collect(),
                );
            }),
    )
}

async fn k8s_delete_pod(State(state): State<AppState>, Path(pod): Path<String>) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Kubernetes, "no-state");
    };
    let Some((master, target)) = k8s_master(&cloud, &console.config.vm_user) else {
        return back(Tab::Kubernetes, "no-cluster");
    };
    // 실제로 default 네임스페이스에 있는 Pod만 지울 수 있다(시스템 Pod 보호).
    let known = cloud.workloads.get(&master.name).is_some_and(|w| {
        w.pods
            .iter()
            .any(|p| p.name == pod && p.namespace == "default")
    });
    if !known {
        return back(Tab::Kubernetes, "unknown-pod");
    }
    go(
        Tab::Kubernetes,
        console
            .start_job(
                &format!("Pod 삭제 · {pod}"),
                vec![JobStep::on_vm(target, kubernetes::delete_pod_script(&pod))],
            )
            .inspect(|_| {
                console.set_pending(vec![Pending::new(Subject::Pod(pod.clone()), "삭제 중…")]);
            }),
    )
}

async fn k8s_delete_app(State(state): State<AppState>, Path(name): Path<String>) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Kubernetes, "no-state");
    };
    let Some((_, target)) = k8s_master(&cloud, &console.config.vm_user) else {
        return back(Tab::Kubernetes, "no-cluster");
    };
    let Some(name) = kubernetes::resource_name(&name) else {
        return back(Tab::Kubernetes, "bad-app");
    };
    go(
        Tab::Kubernetes,
        console
            .start_job(
                &format!("앱 삭제 · {name}"),
                vec![JobStep::on_vm(target, kubernetes::delete_app_script(&name))],
            )
            .inspect(|_| {
                console.set_pending(
                    app_pods(&cloud, &name)
                        .into_iter()
                        .map(|p| Pending::new(Subject::Pod(p), "삭제 중…"))
                        .collect(),
                );
            }),
    )
}

#[derive(Deserialize)]
pub struct FlavorForm {
    pub vcpus: String,
    pub ram: String,
    pub disk: String,
    #[serde(default)]
    pub cpu_limit: String,
}

async fn delete_flavor(State(state): State<AppState>, Path(name): Path<String>) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Openstack, "no-state");
    };
    if !cloud.flavors.iter().any(|f| f.name == name) {
        return back(Tab::Openstack, "unknown-flavor");
    }
    let Some(script) = openstack::delete_flavor_script(&console.config.project, &name) else {
        return back(Tab::Openstack, "unknown-flavor");
    };
    go(
        Tab::Openstack,
        console.start_job(
            &format!("사양 삭제 · {name}"),
            vec![JobStep::on_controller(&console.config.controller, script)],
        ),
    )
}

#[derive(Deserialize)]
pub struct CustomVmForm {
    pub name: String,
    pub vcpus: String,
    pub ram: String,
    pub disk: String,
    #[serde(default)]
    pub cpu_limit: String,
    pub image: String,
    pub floating: Option<String>,
}

/// 사양(vCPU·메모리·디스크)을 직접 정해 VM 을 한 번에 만든다. 같은 사양의 flavor 가 없으면 먼저 만든다.
async fn create_custom_vm(
    State(state): State<AppState>,
    Form(form): Form<CustomVmForm>,
) -> Redirect {
    let console = &state.console;
    let Some(name) = openstack::vm_name(&form.name) else {
        return back(Tab::Openstack, "bad-name");
    };
    let Some((flavor, vcpus, ram, disk, limit)) =
        openstack::custom_flavor(&form.vcpus, &form.ram, &form.disk, &form.cpu_limit)
    else {
        return back(Tab::Openstack, "bad-flavor");
    };
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Openstack, "no-state");
    };
    if cloud.servers.iter().any(|server| server.name == name) {
        return back(Tab::Openstack, "exists");
    }
    let Some(image) = cloud
        .images
        .iter()
        .find(|i| i.name == form.image)
        .map(|i| i.name.clone())
    else {
        return back(Tab::Openstack, "bad-choice");
    };
    let project = &console.config.project;
    let controller = &console.config.controller;
    let mut steps = Vec::new();
    if !cloud.flavors.iter().any(|f| f.name == flavor) {
        steps.push(JobStep::on_controller(
            controller,
            openstack::create_flavor_script(project, &flavor, vcpus, ram, disk, limit),
        ));
    }
    steps.push(JobStep::on_controller(
        controller,
        openstack::create_vm_script(project, &name, &flavor, &image, form.floating.is_some()),
    ));
    go(
        Tab::Openstack,
        console
            .start_job(&format!("VM 직접 만들기 · {name} ({flavor})"), steps)
            .inspect(|_| {
                console.set_pending(vec![Pending::new(Subject::NewVm(name.clone()), "생성 중…")]);
            }),
    )
}

async fn create_flavor(State(state): State<AppState>, Form(form): Form<FlavorForm>) -> Redirect {
    let console = &state.console;
    let Some((name, vcpus, ram, disk, limit)) =
        openstack::custom_flavor(&form.vcpus, &form.ram, &form.disk, &form.cpu_limit)
    else {
        return back(Tab::Openstack, "bad-flavor");
    };
    if console
        .snapshot()
        .cloud
        .is_some_and(|c| c.flavors.iter().any(|f| f.name == name))
    {
        return back(Tab::Openstack, "flavor-exists");
    }
    let script =
        openstack::create_flavor_script(&console.config.project, &name, vcpus, ram, disk, limit);
    go(
        Tab::Openstack,
        console.start_job(
            &format!("flavor 생성 · {name}"),
            vec![JobStep::on_controller(&console.config.controller, script)],
        ),
    )
}

#[derive(Deserialize)]
pub struct ResizeForm {
    pub name: String,
    pub vcpus: String,
    pub ram: String,
    pub disk: String,
    #[serde(default)]
    pub cpu_limit: String,
}

/// 기존 VM 의 사양을 바꾼다: 같은 사양의 flavor 가 없으면 만들고, resize 한 뒤 확정한다. VM 은 재부팅된다.
async fn resize_vm(State(state): State<AppState>, Form(form): Form<ResizeForm>) -> Redirect {
    let console = &state.console;
    let Some((flavor, vcpus, ram, disk, limit)) =
        openstack::custom_flavor(&form.vcpus, &form.ram, &form.disk, &form.cpu_limit)
    else {
        return back(Tab::Openstack, "bad-flavor");
    };
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Openstack, "no-state");
    };
    let Some(server) = cloud.servers.iter().find(|s| s.name == form.name) else {
        return back(Tab::Openstack, "unknown-vm");
    };
    if server.flavor == flavor {
        return back(Tab::Openstack, "same-flavor");
    }
    if cloud
        .flavors
        .iter()
        .any(|f| f.name == server.flavor && u64::from(disk) < f.disk_gb)
    {
        return back(Tab::Openstack, "disk-shrink");
    }
    let project = &console.config.project;
    let controller = &console.config.controller;
    let Some(resize) = openstack::resize_vm_script(project, &server.name, &flavor) else {
        return back(Tab::Openstack, "bad-name");
    };
    let mut steps = Vec::new();
    if !cloud.flavors.iter().any(|f| f.name == flavor) {
        steps.push(JobStep::on_controller(
            controller,
            openstack::create_flavor_script(project, &flavor, vcpus, ram, disk, limit),
        ));
    }
    steps.push(JobStep::on_controller(controller, resize));
    let vm = server.name.clone();
    go(
        Tab::Openstack,
        console
            .start_job(&format!("VM 사양 변경 · {vm} → {flavor}"), steps)
            .inspect(|_| {
                console.set_pending(vec![Pending::new(Subject::Vm(vm.clone()), "사양 변경 중…")]);
            }),
    )
}

// ───────────── GitHub ─────────────

#[derive(Deserialize)]
pub struct GhRepoForm {
    pub repo: String,
}

async fn gh_set_repo(State(state): State<AppState>, Form(form): Form<GhRepoForm>) -> Redirect {
    if !state.console.set_gh_repo(&form.repo) {
        return back(Tab::Github, "gh-bad-repo");
    }
    state.console.gh_refresh_now();
    back(Tab::Github, "gh-saved")
}

async fn gh_refresh(State(state): State<AppState>) -> Redirect {
    state.console.gh_refresh_now();
    back(Tab::Github, "refreshing")
}

/// 연결한 저장소의 빌드 워크플로를 수동으로 시작한다.
async fn gh_build(State(state): State<AppState>) -> Redirect {
    let console = &state.console;
    let Some(repo) = console.gh_snapshot().repo else {
        return back(Tab::Github, "gh-no-repo");
    };
    let Some(script) = github::trigger_script(&repo) else {
        return back(Tab::Github, "gh-bad-repo");
    };
    go(
        Tab::Github,
        console.start_job(
            &format!("GitHub 빌드 시작 · {repo}"),
            vec![JobStep::on_local(script)],
        ),
    )
}

#[derive(Deserialize)]
pub struct GhDeployForm {
    pub name: String,
    pub replicas: String,
    pub port: String,
}

/// ghcr.io 의 최신 비공개 이미지로 앱을 배포하거나, 이미 있으면 새 이미지로 갱신한다.
async fn gh_deploy(State(state): State<AppState>, Form(form): Form<GhDeployForm>) -> Redirect {
    let console = &state.console;
    let Some(repo) = console.gh_snapshot().repo else {
        return back(Tab::Github, "gh-no-repo");
    };
    let (Some(app), Some(replicas), Some(port)) = (
        kubernetes::resource_name(&form.name),
        kubernetes::replicas(&form.replicas),
        docker::host_port(&form.port)
            .or_else(|| form.port.trim().parse::<u16>().ok().filter(|p| *p >= 1)),
    ) else {
        return back(Tab::Github, "bad-app");
    };
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Github, "no-state");
    };
    let Some((_, target)) = k8s_master(&cloud, &console.config.vm_user) else {
        return back(Tab::Github, "no-cluster");
    };
    // 비공개 이미지를 받으려면 토큰에 read:packages 권한이 있어야 한다.
    let status = console.local_quiet("gh auth status 2>&1\n").await;
    if !github::has_read_packages(&status.text) {
        return back(Tab::Github, "gh-scope");
    }
    let token_out = console.local_quiet("gh auth token\n").await;
    let Some(token) = github::clean_token(&token_out.text) else {
        return back(Tab::Github, "gh-token");
    };
    let image = github::image_of(&repo);
    let Some(script) = github::deploy_script(
        &app,
        &image,
        github::owner_of(&repo),
        &token,
        replicas,
        port,
    ) else {
        return back(Tab::Github, "bad-app");
    };
    go(
        Tab::Github,
        console
            .start_job(
                &format!("GitHub 이미지 배포 · {app}"),
                vec![JobStep::on_vm(target, script)],
            )
            .inspect(|_| {
                console.set_pending(deploy_pending(&cloud, &app, replicas, &image));
            }),
    )
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/integrated", get(page))
        .route("/integrated/os/create", post(create_vm))
        .route("/integrated/os/vm/{name}/{action}", post(vm_action))
        .route("/integrated/os/create-custom", post(create_custom_vm))
        .route("/integrated/os/flavor", post(create_flavor))
        .route("/integrated/os/resize", post(resize_vm))
        .route("/integrated/os/flavor/{name}/delete", post(delete_flavor))
        .route("/integrated/docker/install", post(docker_install))
        .route("/integrated/docker/run", post(docker_run))
        .route("/integrated/docker/uninstall", post(docker_uninstall))
        .route("/integrated/docker/gen/scan", post(dk_scan))
        .route("/integrated/docker/gen/commit", post(dk_commit))
        .route("/integrated/docker/gh-run", post(dk_gh_run))
        .route(
            "/integrated/docker/container/{vm}/{name}/{action}",
            post(docker_container_action),
        )
        .route("/integrated/k8s/build", post(k8s_build))
        .route("/integrated/k8s/add-cp", post(k8s_add_control_plane))
        .route("/integrated/k8s/vip", post(k8s_vip))
        .route("/integrated/k8s/deploy", post(k8s_deploy))
        .route("/integrated/k8s/scale", post(k8s_scale))
        .route("/integrated/k8s/delete-pod/{pod}", post(k8s_delete_pod))
        .route("/integrated/k8s/delete-app/{name}", post(k8s_delete_app))
        .route("/integrated/gh/repo", post(gh_set_repo))
        .route("/integrated/gh/refresh", post(gh_refresh))
        .route("/integrated/gh/build", post(gh_build))
        .route("/integrated/gh/deploy", post(gh_deploy))
        .route("/integrated/refresh", post(refresh))
        .route("/integrated/log/clear", post(clear_log))
        .route("/integrated/job/cancel", post(cancel_job))
}

// ───────────── Docker 탭: 저장소 → Dockerfile → 이미지 → 도커 노드 ─────────────

#[derive(Deserialize)]
pub struct DkScanForm {
    pub repo: String,
}

/// 저장소를 읽어 프로젝트 종류를 알아내고 Dockerfile 초안을 만든다.
async fn dk_scan(State(state): State<AppState>, Form(form): Form<DkScanForm>) -> Redirect {
    let console = &state.console;
    let Some(repo) = github::valid_repo(&form.repo) else {
        return back(Tab::Docker, "gh-bad-repo");
    };
    let Some(script) = dockerfile::scan_script(&repo) else {
        return back(Tab::Docker, "gh-bad-repo");
    };
    let out = console.local_quiet(&script).await;
    let (files, pkg, cargo) = dockerfile::parse_scan(&out.text);
    if files.is_empty() {
        return back(Tab::Docker, "dk-scan-fail");
    }
    console.set_gh_repo(&repo);
    let Some(kind) = dockerfile::detect(&files) else {
        console.set_dk_draft(None);
        return back(Tab::Docker, "dk-unknown");
    };
    let (text, port) = dockerfile::suggest(kind, &files, &pkg, &cargo);
    let exists = files.iter().any(|f| f == "Dockerfile");
    console.set_dk_draft(Some(dockerfile::Draft {
        repo,
        label: if exists {
            format!("{} (저장소에 Dockerfile 이 이미 있음)", kind.label())
        } else {
            kind.label().to_string()
        },
        dockerfile: text,
        port,
    }));
    back(Tab::Docker, "dk-scanned")
}

#[derive(Deserialize)]
pub struct DkCommitForm {
    pub dockerfile: String,
    pub port: String,
    #[serde(default)]
    pub overwrite: String,
}

/// 화면에서 확인·수정한 Dockerfile 을 저장소에 넣는다(push 되면 이미지가 자동으로 빌드된다).
async fn dk_commit(State(state): State<AppState>, Form(form): Form<DkCommitForm>) -> Redirect {
    let console = &state.console;
    let Some(mut draft) = console.dk_draft() else {
        return back(Tab::Docker, "dk-no-draft");
    };
    let text = form.dockerfile.replace("\r\n", "\n");
    let Some(script) = dockerfile::commit_script(&draft.repo, &text, !form.overwrite.is_empty())
    else {
        return back(Tab::Docker, "dk-bad");
    };
    draft.dockerfile = text;
    if let Some(port) = docker::host_port(&form.port) {
        draft.port = port;
    }
    let title = format!("Dockerfile 을 저장소에 넣기 · {}", draft.repo);
    console.set_dk_draft(Some(draft));
    go(
        Tab::Docker,
        console.start_job(&title, vec![JobStep::on_local(script)]),
    )
}

#[derive(Deserialize)]
pub struct DkGhRunForm {
    pub vm: String,
    pub name: String,
    pub port: String,
    pub container_port: String,
}

/// ghcr.io 의 비공개 이미지를 도커 노드에 받아 컨테이너로 실행한다.
async fn dk_gh_run(State(state): State<AppState>, Form(form): Form<DkGhRunForm>) -> Redirect {
    let console = &state.console;
    let Some(repo) = console.gh_snapshot().repo else {
        return back(Tab::Docker, "gh-no-repo");
    };
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Docker, "no-state");
    };
    let Some((server, target)) = vm_target(&cloud, &form.vm, &console.config.vm_user) else {
        return back(Tab::Docker, "bad-target");
    };
    if !cloud.workloads.get(&server.name).is_some_and(|w| w.docker) {
        return back(Tab::Docker, "no-docker");
    }
    let (Some(name), Some(port), Some(container_port)) = (
        docker::container_name(&form.name),
        docker::host_port(&form.port),
        form.container_port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p >= 1),
    ) else {
        return back(Tab::Docker, "bad-container");
    };
    let status = console.local_quiet("gh auth status 2>&1\n").await;
    if !github::has_read_packages(&status.text) {
        return back(Tab::Docker, "gh-scope");
    }
    let token_out = console.local_quiet("gh auth token\n").await;
    let Some(token) = github::clean_token(&token_out.text) else {
        return back(Tab::Docker, "gh-token");
    };
    let image = github::image_of(&repo);
    let Some(script) = github::docker_run_script(
        &name,
        &image,
        &github::owner_of(&repo),
        &token,
        port,
        container_port,
    ) else {
        return back(Tab::Docker, "bad-container");
    };
    let title = format!("GitHub 이미지로 컨테이너 실행 · {name} ({})", server.name);
    go(
        Tab::Docker,
        console
            .start_job(
                &title,
                vec![
                    JobStep::on_controller(
                        &console.config.controller,
                        openstack::open_ports_script(&console.config.project, port, port),
                    ),
                    JobStep::on_vm(target, script),
                ],
            )
            .inspect(|_| {
                console.set_pending(vec![Pending::new(
                    Subject::NewContainer {
                        vm: server.name.clone(),
                        name: name.clone(),
                        image: image.clone(),
                    },
                    "실행 준비 중…",
                )]);
            }),
    )
}

#[derive(Deserialize)]
pub struct DockerUninstallForm {
    pub vm: String,
    #[serde(default)]
    pub data: String,
}

/// VM 에서 Docker 를 지운다(선택하면 컨테이너·이미지 데이터까지).
async fn docker_uninstall(
    State(state): State<AppState>,
    Form(form): Form<DockerUninstallForm>,
) -> Redirect {
    let console = &state.console;
    let Some(cloud) = console.snapshot().cloud else {
        return back(Tab::Docker, "no-state");
    };
    let Some((server, target)) = vm_target(&cloud, &form.vm, &console.config.vm_user) else {
        return back(Tab::Docker, "bad-target");
    };
    if !cloud.workloads.get(&server.name).is_some_and(|w| w.docker) {
        return back(Tab::Docker, "no-docker");
    }
    let name = server.name.clone();
    go(
        Tab::Docker,
        console
            .start_job(
                &format!("Docker 삭제 · {name}"),
                vec![JobStep::on_vm(
                    target,
                    docker::uninstall_script(!form.data.is_empty()),
                )],
            )
            .inspect(|_| {
                console.set_pending(vec![Pending::new(
                    Subject::Vm(name.clone()),
                    "Docker 삭제 중…",
                )]);
            }),
    )
}
