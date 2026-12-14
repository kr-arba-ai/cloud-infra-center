//! 통합 구축 콘솔 화면 모델: 구성도 + 터미널 + 탭 패널.

use std::sync::Arc;

use askama::Template;
use askama_web::WebTemplate;

use super::{Shell, diagram};
use crate::{
    infra::{
        console::{CloudState, Console, JobStatus, LineKind},
        github, kubevip,
        workload::K8sRole,
    },
    routes::integrated::ConsoleQuery,
};

/// 하단 탭. 주소의 `?tab=` 값과 일대일.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Openstack,
    Kubernetes,
    Docker,
    Github,
    Haproxy,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Openstack,
        Tab::Kubernetes,
        Tab::Docker,
        Tab::Github,
        Tab::Haproxy,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Tab::Openstack => "os",
            Tab::Kubernetes => "k8s",
            Tab::Docker => "docker",
            Tab::Github => "gh",
            Tab::Haproxy => "lb",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Openstack => "OpenStack",
            Tab::Kubernetes => "Kubernetes",
            Tab::Docker => "Docker",
            Tab::Github => "GitHub CI/CD",
            Tab::Haproxy => "HAProxy",
        }
    }

    fn css(self) -> &'static str {
        match self {
            Tab::Openstack => "t-os",
            Tab::Kubernetes => "t-k8s",
            Tab::Docker => "t-dk",
            Tab::Github => "t-gh",
            Tab::Haproxy => "t-lb",
        }
    }

    pub fn from_key(key: Option<&str>) -> Tab {
        Tab::ALL
            .into_iter()
            .find(|tab| Some(tab.key()) == key)
            .unwrap_or(Tab::Openstack)
    }
}

pub struct TabLink {
    pub label: &'static str,
    pub css: &'static str,
    pub href: String,
    pub active: bool,
}

pub struct TermLine {
    pub css: &'static str,
    pub text: String,
}

/// 사양(flavor) 목록의 한 줄. 쓰는 VM 이 있으면 지울 수 없다.
pub struct FlavorRow {
    pub name: String,
    pub spec: String,
    /// 쓰고 있는 VM 수
    pub used_by: usize,
    pub deletable: bool,
}

pub struct ServerRow {
    pub name: String,
    pub status: String,
    pub host: String,
    pub address: String,
    pub floating: String,
    pub flavor: String,
    pub image: String,
    pub is_active: bool,
    pub is_shutoff: bool,
    pub select_href: String,
}

pub struct GaugeRow {
    pub name: String,
    pub up: bool,
    pub vcpu_text: String,
    pub vcpu_percent: u64,
    /// CPU 상한을 감안한 실사용 가능량(상한이 걸린 VM 이 없으면 빈 문자열)
    pub vcpu_eff: String,
    pub ram_text: String,
    pub ram_percent: u64,
}

/// 선택한 노드의 상세 설명 카드.
pub struct Detail {
    pub title: String,
    pub lines: Vec<String>,
    pub vm_name: Option<String>,
    pub vm_is_active: bool,
    pub vm_is_shutoff: bool,
}

/// Docker 탭: VM 하나와 그 안의 컨테이너.
/// Docker 탭에서 고칠 수 있게 보여 주는 Dockerfile 초안.
pub struct DockerDraftView {
    pub repo: String,
    pub label: String,
    pub dockerfile: String,
    pub port: u16,
}

pub struct DockerVm {
    pub name: String,
    pub floating: String,
    pub installed: bool,
    pub reachable: bool,
    pub containers: Vec<DockerContainerRow>,
}

pub struct DockerContainerRow {
    pub name: String,
    pub image: String,
    pub status: String,
    pub running: bool,
    /// 접속 주소(http://FIP:포트) — 포트가 열려 있을 때만
    pub url: String,
}

/// Kubernetes 탭
pub struct K8sCandidate {
    pub name: String,
    pub label: String,
}

pub struct K8sNodeRow {
    pub name: String,
    pub status: String,
    pub role: String,
}

pub struct K8sPodRow {
    pub name: String,
    pub phase: String,
    pub node: String,
    pub deletable: bool,
}

pub struct GhRunRow {
    pub title: String,
    pub sha: String,
    pub label: &'static str,
    pub css: &'static str,
    pub when: String,
    pub url: String,
}

pub struct K8sApp {
    pub name: String,
    pub ready: usize,
    pub total: usize,
}

/// HAProxy 탭: 설치된 HAProxy 한 대
pub struct LbRow {
    pub name: String,
    pub floating: String,
    pub active: bool,
    /// 2대 구성에서 맡은 일(담당·대기), 1대면 빈 문자열
    pub role: &'static str,
}

/// HAProxy 로 고를 수 있는 VM
pub struct LbChoice {
    pub name: String,
    pub label: String,
    pub first: bool,
    pub second: bool,
}

/// 하위 서버로 고를 수 있는 VM
pub struct LbServerOption {
    pub name: String,
    pub address: String,
    pub checked: bool,
    /// 등록된 서버의 상태(정상·중단), 등록 전이면 빈 문자열
    pub status: &'static str,
    pub css: &'static str,
}

#[derive(Default)]
pub struct LbView {
    pub nodes: Vec<LbRow>,
    pub choices: Vec<LbChoice>,
    pub servers: Vec<LbServerOption>,
    pub vip: String,
    pub vip_default: String,
    pub vip_external: String,
    pub listen: u16,
    pub port: u16,
    /// 접속 주소(없으면 빈 문자열)
    pub url: String,
}

fn lb_view(cloud: &CloudState) -> LbView {
    let info = |name: &str| cloud.workloads.get(name).and_then(|w| w.lb.as_ref());
    let k8s = |name: &str| cloud.workloads.get(name).is_some_and(|w| w.k8s.is_some());
    let mut servers: Vec<_> = cloud.servers.iter().collect();
    servers.sort_by(|a, b| a.name.cmp(&b.name));
    let installed: Vec<_> = servers
        .iter()
        .copied()
        .filter(|s| info(&s.name).is_some())
        .collect();
    let vip = installed
        .iter()
        .find_map(|s| info(&s.name).and_then(|l| l.vip.clone()))
        .unwrap_or_default();
    let nodes: Vec<LbRow> = installed
        .iter()
        .map(|s| {
            let lb = info(&s.name);
            LbRow {
                name: s.name.clone(),
                floating: s.floating_ip.clone().unwrap_or_default(),
                active: lb.is_some_and(|l| l.active),
                role: match lb {
                    Some(l) if l.vip.is_some() && l.held => "담당",
                    Some(l) if l.vip.is_some() => "대기",
                    _ => "",
                },
            }
        })
        .collect();

    // 지금 등록된 하위 서버(담당 HAProxy 의 것을 먼저 본다)
    let main = installed
        .iter()
        .find(|s| info(&s.name).is_some_and(|l| l.held))
        .or_else(|| installed.first())
        .and_then(|s| info(&s.name));
    let registered = |address: &str| {
        main.and_then(|l| l.backends.iter().find(|b| b.address == address))
    };

    let usable: Vec<_> = servers
        .iter()
        .copied()
        .filter(|s| s.is_workload_target() && !k8s(&s.name))
        .collect();
    let looks_proxy = |name: &str| name.contains("proxy") || name.starts_with("lb");
    let preferred: Vec<&str> = if installed.is_empty() {
        usable
            .iter()
            .filter(|s| looks_proxy(&s.name))
            .map(|s| s.name.as_str())
            .collect()
    } else {
        installed.iter().map(|s| s.name.as_str()).collect()
    };
    let choices = usable
        .iter()
        .map(|s| LbChoice {
            name: s.name.clone(),
            label: format!("{} · {}", s.name, s.private_ip),
            first: preferred.first() == Some(&s.name.as_str()),
            second: preferred.get(1) == Some(&s.name.as_str()),
        })
        .collect();

    let options = servers
        .iter()
        .filter(|s| info(&s.name).is_none() && !k8s(&s.name) && !s.private_ip.is_empty())
        .map(|s| {
            let found = registered(&s.private_ip);
            let (status, css) = match found {
                Some(b) if b.up => ("정상", "s-ACTIVE"),
                Some(_) => ("중단", "s-ERROR"),
                None => ("", ""),
            };
            LbServerOption {
                name: s.name.clone(),
                address: s.private_ip.clone(),
                checked: match main {
                    Some(_) => found.is_some(),
                    None => s.name.starts_with("web") && !looks_proxy(&s.name),
                },
                status,
                css,
            }
        })
        .collect();

    let listen = main.map(|l| l.port).filter(|p| *p > 0).unwrap_or(80);
    let port = main
        .and_then(|l| l.backends.first())
        .map_or(80, |b| b.port);
    let vip_external = cloud.floating_of(&vip).unwrap_or_default().to_string();
    let address = if !vip_external.is_empty() {
        vip_external.clone()
    } else if vip.is_empty() {
        nodes.first().map(|n| n.floating.clone()).unwrap_or_default()
    } else {
        String::new()
    };
    let url = match (address.is_empty(), listen) {
        (true, _) => String::new(),
        (false, 80) => format!("http://{address}/"),
        (false, p) => format!("http://{address}:{p}/"),
    };
    let mut used: Vec<&str> = cloud
        .servers
        .iter()
        .map(|s| s.private_ip.as_str())
        .collect();
    used.extend(cloud.floating.iter().map(|(fixed, _)| fixed.as_str()));
    used.extend(cloud.workloads.values().filter_map(|w| w.vip.as_deref()));
    let vip_default = cloud
        .servers
        .iter()
        .find(|s| !s.private_ip.is_empty())
        .map(|s| kubevip::suggest_vip(&s.private_ip, &used))
        .unwrap_or_default();

    LbView {
        nodes,
        choices,
        servers: options,
        vip,
        vip_default,
        vip_external,
        listen,
        port,
        url,
    }
}

#[derive(Template, WebTemplate)]
#[template(path = "pages/integrated.html")]
pub struct IntegratedView {
    pub shell: Shell,
    pub tab: Tab,
    pub tab_links: Vec<TabLink>,
    pub tab_key: &'static str,
    pub diagram: diagram::Diagram,
    pub has_state: bool,
    pub state_error: Option<String>,
    pub summary: String,
    pub detail: Option<Detail>,
    pub terminal: Vec<TermLine>,
    pub job: Option<JobStatus>,
    pub notice: Option<&'static str>,
    pub refresh_url: Option<String>,
    /// 선택된 노드가 있을 때만: 선택을 푸는 주소
    pub clear_href: Option<String>,
    pub servers: Vec<ServerRow>,
    pub gauges: Vec<GaugeRow>,
    pub flavors: Vec<(String, String)>,
    pub flavor_rows: Vec<FlavorRow>,
    pub images: Vec<String>,
    pub controller: String,
    pub project: String,
    pub docker_vms: Vec<DockerVm>,
    pub k8s_candidates: Vec<K8sCandidate>,
    pub k8s_has_cluster: bool,
    pub k8s_nodes: Vec<K8sNodeRow>,
    pub k8s_pods: Vec<K8sPodRow>,
    pub k8s_apps: Vec<K8sApp>,
    pub k8s_master_ip: String,
    /// 구성된 API VIP(없으면 빈 문자열), 담당 CP, 새로 구성할 때 채워 둘 주소
    pub k8s_vip: String,
    pub k8s_vip_holder: String,
    pub k8s_vip_default: String,
    /// VIP 에 붙은 Floating IP(없으면 빈 문자열)
    pub k8s_vip_external: String,
    /// GitHub 탭: 연결한 저장소(없으면 빈 문자열)
    pub gh_repo: String,
    pub gh_runs: Vec<GhRunRow>,
    pub gh_error: String,
    pub gh_fetching: bool,
    pub gh_image: String,
    pub gh_app: String,
    pub dk_draft: Option<DockerDraftView>,
    /// GitHub 이미지로 실행할 때 컨테이너 포트의 기본값
    pub dk_port: String,
    pub gh_pkg_url: String,
    pub gh_repo_url: String,
    pub lb: LbView,
}

fn notice_text(code: &str) -> Option<&'static str> {
    Some(match code {
        "started" => "작업을 시작했습니다. 아래 터미널에서 진행 상황을 볼 수 있습니다.",
        "cancelled" => {
            "진행 중이던 작업을 취소했습니다. 중간까지 진행된 VM은 일부만 설치된 상태일 수 있습니다."
        }
        "no-job" => "취소할 작업이 없습니다.",
        "busy" => "다른 작업이 진행 중입니다. 끝나길 기다리거나 터미널의 [작업 취소]를 누르세요.",
        "bad-name" => "이름은 소문자·숫자·하이픈만 쓸 수 있습니다(최대 30자).",
        "exists" => "같은 이름의 VM이 이미 있습니다.",
        "bad-choice" => "선택한 flavor 또는 이미지가 현재 클라우드에 없습니다.",
        "no-state" => "아직 클라우드 상태를 읽지 못했습니다. 잠시 뒤 다시 시도하세요.",
        "unknown-vm" => "그런 VM이 없습니다.",
        "bad-action" => "지원하지 않는 동작입니다.",
        "refreshing" => "상태를 다시 읽는 중입니다.",
        "bad-flavor" => {
            "범위: vCPU 1~4, 메모리 256~8192 MB, 디스크 1~100 GB, CPU 상한 10~99%(비우면 제한 없음)."
        }
        "unknown-flavor" => "지울 수 없는 사양입니다(없는 사양이거나 VM이 쓰는 중입니다).",
        "flavor-exists" => "같은 사양의 flavor가 이미 있습니다.",
        "same-flavor" => "이미 그 사양입니다.",
        "disk-shrink" => "디스크는 줄일 수 없습니다. 지금보다 크거나 같게 정하세요.",
        "bad-target" => {
            "선택한 VM은 사용할 수 없습니다. Ubuntu 이미지로 만든, 켜져 있고 Floating IP가 있는 VM이어야 합니다."
        }
        "no-docker" => {
            "이 VM에는 아직 Docker가 설치되지 않았습니다. 먼저 'Docker 설치'를 실행하세요."
        }
        "bad-container" => "컨테이너 이름·이미지·포트 형식을 확인하세요. (포트는 1024~65535)",
        "unknown-container" => "그런 컨테이너가 없습니다.",
        "need-worker" => "워커 VM을 하나 이상 선택하세요.",
        "k8s-flavor" => {
            "마스터(컨트롤 플레인)는 vCPU 2개 이상인 VM이어야 합니다(kubeadm 요구사항). 마스터를 2vCPU VM으로 고르세요. 워커는 1vCPU도 됩니다."
        }
        "k8s-exists" => "선택한 VM 중 이미 Kubernetes에 속한 것이 있습니다.",
        "vip-confirm" => "접속 주소를 바꾸는 작업입니다. 확인란을 체크한 뒤 실행하세요.",
        "vip-bad" => {
            "VIP 는 마스터와 같은 대역의 비어 있는 주소여야 합니다. 이미 구성한 VIP 가 있으면 같은 주소만 다시 적용할 수 있습니다."
        }
        "vip-nodes" => {
            "클러스터의 모든 노드에 접속할 수 있어야 합니다(켜짐 + Floating IP). 상태 새로고침 후 다시 시도하세요."
        }
        "no-cluster" => "아직 Kubernetes 클러스터가 없습니다. 먼저 클러스터를 구축하세요.",
        "bad-app" => "앱 이름(소문자·숫자·하이픈)·이미지·개수(1~10)를 확인하세요.",
        "unknown-pod" => "삭제할 수 있는 Pod(default 네임스페이스)가 아닙니다.",
        "cleared" => "터미널 기록을 지웠습니다.",
        "gh-saved" => "저장소를 연결했습니다. 최근 빌드를 읽는 중입니다.",
        "gh-bad-repo" => "저장소는 '소유자/이름' 형식으로 입력하세요. 예: kr-arba-ai/cic-k8s-test",
        "gh-no-repo" => "먼저 GitHub 저장소를 연결하세요.",
        "gh-scope" => {
            "클러스터가 비공개 이미지를 받으려면 토큰에 read:packages 권한이 필요합니다. 터미널에 '! gh auth refresh -h github.com -s read:packages' 를 입력해 권한을 추가하세요."
        }
        "gh-token" => {
            "gh 로그인 토큰을 읽지 못했습니다. 터미널에서 'gh auth status' 로 로그인 상태를 확인하세요."
        }
        "dk-scanned" => {
            "저장소를 읽어 Dockerfile 초안을 만들었습니다. 내용을 확인하고 고친 뒤 저장소에 넣으세요."
        }
        "dk-unknown" => {
            "지원하는 프로젝트(Node·Rust·Python·Go·정적 HTML)를 찾지 못했습니다. 저장소 최상위에 package.json, Cargo.toml, go.mod, requirements.txt, index.html 중 하나가 있어야 합니다."
        }
        "dk-scan-fail" => "저장소를 읽지 못했습니다. 이름과 gh 로그인(권한)을 확인하세요.",
        "dk-no-draft" => "먼저 저장소를 읽어 Dockerfile 초안을 만드세요.",
        "lb-same" => "HAProxy 로 쓸 VM 을 고르세요. 2대면 서로 다른 VM 이어야 합니다.",
        "lb-port" => "포트는 1~65535 사이의 숫자여야 합니다.",
        "lb-no-backend" => "하위 서버를 하나 이상 선택하세요(HAProxy VM 은 제외됩니다).",
        "lb-vip" => {
            "VIP 는 HAProxy VM 과 같은 대역의 비어 있는 주소여야 합니다. 이미 구성한 VIP 가 있으면 같은 주소만 다시 적용할 수 있습니다."
        }
        "lb-web" => {
            "시험용 웹 서버를 설치하려면 하위 서버가 Ubuntu 이미지이고, 켜져 있으며 Floating IP 가 있어야 합니다."
        }
        "lb-none" => "설치된 HAProxy 가 없습니다. 먼저 구성하세요.",
        "lb-confirm" => "확인란을 체크한 뒤 삭제하세요.",
        "dk-bad" => "Dockerfile 내용을 확인하세요(비어 있거나 너무 깁니다).",
        _ => return None,
    })
}

impl IntegratedView {
    pub fn new(console: &Arc<Console>, query: &ConsoleQuery) -> Self {
        let tab = Tab::from_key(query.tab.as_deref());
        let snapshot = console.snapshot();
        let selected = query.select.clone().filter(|s| !s.is_empty());

        let link_for = move |tab: Tab, select: Option<&str>| match select {
            Some(id) => format!("/integrated?tab={}&select={id}", tab.key()),
            None => format!("/integrated?tab={}", tab.key()),
        };
        // 이미 선택된 노드를 다시 누르면 선택이 해제된다.
        let selected_for_link = selected.clone();
        let diagram_link = move |id: Option<&str>| {
            let next = if id == selected_for_link.as_deref() {
                None
            } else {
                id
            };
            link_for(tab, next)
        };

        let cloud = snapshot.cloud.clone().unwrap_or_default();
        let pending = snapshot
            .job
            .as_ref()
            .filter(|job| job.running)
            .map(|job| job.pending.as_slice())
            .unwrap_or_default();
        let (drawn, marks) = diagram::with_pending(&cloud, pending);
        let mut diagram = diagram::build(&drawn, selected.as_deref(), &diagram_link);
        diagram.mark_pending(&marks);
        diagram.set_controller_address(&console.config.controller);

        let tab_links = Tab::ALL
            .into_iter()
            .map(|t| TabLink {
                label: t.label(),
                css: t.css(),
                href: link_for(t, selected.as_deref()),
                active: t == tab,
            })
            .collect();

        let terminal = snapshot
            .log
            .iter()
            .map(|line| TermLine {
                css: match line.kind {
                    LineKind::Command => "t-cmd",
                    LineKind::Output => "t-out",
                    LineKind::Info => "t-info",
                    LineKind::Error => "t-err",
                },
                text: line.text.clone(),
            })
            .collect();

        let gh = console.gh_snapshot();
        let gh_runs: Vec<GhRunRow> = gh
            .runs
            .iter()
            .map(|r| {
                let (label, css) = match (r.status.as_str(), r.conclusion.as_str()) {
                    ("completed", "success") => ("성공", "s-ACTIVE"),
                    ("completed", "failure") => ("실패", "s-ERROR"),
                    ("completed", "cancelled") => ("취소됨", "s-SHUTOFF"),
                    ("completed", _) => ("종료", "s-SHUTOFF"),
                    ("in_progress", _) => ("빌드 중", "s-BUILD"),
                    _ => ("대기 중", "s-BUILD"),
                };
                GhRunRow {
                    title: r.title.clone(),
                    sha: r.sha.chars().take(7).collect(),
                    label,
                    css,
                    when: r
                        .created
                        .replace('T', " ")
                        .trim_end_matches('Z')
                        .chars()
                        .take(16)
                        .collect::<String>()
                        + " (UTC)",
                    url: r.url.clone(),
                }
            })
            .collect();
        let gh_waiting =
            tab == Tab::Github && (gh.fetching || gh.runs.iter().any(|r| r.status != "completed"));
        let gh_repo = gh.repo.clone().unwrap_or_default();
        let job_running = snapshot.job.as_ref().is_some_and(|job| job.running);
        let waiting_for_state = snapshot.cloud.is_none();
        // 작업이 도는 동안과 첫 상태를 기다리는 동안은 화면이 스스로 새로 고쳐진다(JS 없이 meta refresh).
        let refresh_url = (job_running || waiting_for_state || snapshot.refreshing || gh_waiting)
            .then(|| link_for(tab, selected.as_deref()));

        let servers = cloud
            .servers
            .iter()
            .map(|s| ServerRow {
                name: s.name.clone(),
                status: s.status.clone(),
                host: s.host.clone(),
                address: s.private_ip.clone(),
                floating: s.floating_ip.clone().unwrap_or_default(),
                flavor: s.flavor.clone(),
                image: s.image.clone(),
                is_active: s.status == "ACTIVE",
                is_shutoff: s.status == "SHUTOFF",
                select_href: link_for(tab, Some(&diagram::select_id_for_vm(&s.name))),
            })
            .collect();

        let percent = |used: u64, total: u64| {
            if total == 0 {
                0
            } else {
                (used * 100 / total).min(100)
            }
        };
        let gauges = cloud
            .computes
            .iter()
            .map(|c| GaugeRow {
                name: c.name.clone(),
                up: c.up,
                vcpu_text: format!("{}/{}", c.vcpus_used, c.vcpus),
                vcpu_percent: percent(c.vcpus_used, c.vcpus),
                vcpu_eff: cloud
                    .effective_vcpus(&c.name)
                    .map(|v| format!("상한 환산 {v:.1}"))
                    .unwrap_or_default(),
                ram_text: format!(
                    "{:.1}/{:.1} GB",
                    c.memory_mb_used as f64 / 1024.0,
                    c.memory_mb as f64 / 1024.0
                ),
                ram_percent: percent(c.memory_mb_used, c.memory_mb),
            })
            .collect();

        let flavor_rows = cloud
            .flavors
            .iter()
            .map(|f| {
                let used_by = cloud.servers.iter().filter(|s| s.flavor == f.name).count();
                FlavorRow {
                    name: f.name.clone(),
                    spec: format!("{}vCPU · {}MB · {}GB", f.vcpus, f.ram_mb, f.disk_gb),
                    used_by,
                    deletable: true,
                }
            })
            .collect::<Vec<_>>();
        let flavors = cloud
            .flavors
            .iter()
            .map(|f| {
                (
                    f.name.clone(),
                    format!(
                        "{} · {}vCPU/{}MB/{}GB",
                        f.name, f.vcpus, f.ram_mb, f.disk_gb
                    ),
                )
            })
            .collect();
        // 첫 항목이 기본 선택이므로 우분투 이미지를 맨 앞에 둔다.
        let mut images: Vec<String> = cloud.images.iter().map(|i| i.name.clone()).collect();
        images.sort_by_key(|n| !n.to_lowercase().contains("ubuntu"));

        let mut docker_vms: Vec<DockerVm> = cloud
            .servers
            .iter()
            .filter(|s| s.is_workload_target())
            .map(|s| {
                let work = cloud.workloads.get(&s.name);
                let floating = s.floating_ip.clone().unwrap_or_default();
                DockerVm {
                    name: s.name.clone(),
                    installed: work.is_some_and(|w| w.docker),
                    reachable: work.is_some_and(|w| w.reachable),
                    containers: work
                        .map(|w| {
                            w.containers
                                .iter()
                                .map(|c| DockerContainerRow {
                                    name: c.name.clone(),
                                    image: c.image.clone(),
                                    status: c.status.clone(),
                                    running: c.running,
                                    url: match (c.running, c.host_port) {
                                        (true, Some(port)) => format!("http://{floating}:{port}"),
                                        _ => String::new(),
                                    },
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    floating,
                }
            })
            .collect();
        // Docker 가 설치된 VM 을 먼저, 그 안에서는 이름순
        docker_vms.sort_by(|a, b| (!a.installed, &a.name).cmp(&(!b.installed, &b.name)));
        let k8s_candidates = cloud
            .servers
            .iter()
            .filter(|s| s.is_workload_target())
            .filter(|s| cloud.workloads.get(&s.name).is_none_or(|w| w.k8s.is_none()))
            .map(|s| {
                let cpus = cloud
                    .flavors
                    .iter()
                    .find(|f| f.name == s.flavor)
                    .map_or(0, |f| f.vcpus);
                K8sCandidate {
                    name: s.name.clone(),
                    label: format!("{} · {} · vCPU {}", s.name, s.flavor, cpus),
                }
            })
            .collect();
        let master = cloud.servers.iter().find(|s| {
            cloud
                .workloads
                .get(&s.name)
                .is_some_and(|w| w.k8s == Some(K8sRole::Master))
        });
        let master_work = master.and_then(|m| cloud.workloads.get(&m.name));
        let k8s_nodes = master_work
            .map(|w| {
                w.k8s_nodes
                    .iter()
                    .map(|n| K8sNodeRow {
                        name: n.name.clone(),
                        status: n.status.clone(),
                        role: if cloud
                            .workloads
                            .get(&n.name)
                            .is_some_and(|w| w.k8s == Some(K8sRole::Master))
                        {
                            "control-plane".into()
                        } else {
                            "worker".into()
                        },
                    })
                    .collect()
            })
            .unwrap_or_default();
        let user_pods: Vec<_> = master_work
            .map(|w| w.pods.iter().filter(|p| p.namespace == "default").collect())
            .unwrap_or_default();
        let k8s_pods = user_pods
            .iter()
            .map(|p| K8sPodRow {
                name: p.name.clone(),
                phase: p.phase.clone(),
                node: p.node.clone(),
                deletable: true,
            })
            .collect();
        // Pod 이름은 `앱이름-해시-해시` 형식이므로 마지막 두 조각을 떼어 앱을 모은다.
        let mut apps: Vec<K8sApp> = Vec::new();
        for pod in &user_pods {
            let parts: Vec<&str> = pod.name.rsplitn(3, '-').collect();
            let app = if parts.len() == 3 {
                parts[2]
            } else {
                pod.name.as_str()
            };
            let running = pod.phase == "Running";
            match apps.iter_mut().find(|a| a.name == app) {
                Some(a) => {
                    a.total += 1;
                    a.ready += usize::from(running);
                }
                None => apps.push(K8sApp {
                    name: app.to_string(),
                    ready: usize::from(running),
                    total: 1,
                }),
            }
        }
        Self {
            lb: lb_view(&cloud),
            docker_vms,
            k8s_candidates,
            k8s_has_cluster: master.is_some(),
            k8s_nodes,
            k8s_pods,
            k8s_apps: apps,
            k8s_vip: cloud
                .workloads
                .values()
                .find_map(|w| w.vip.clone())
                .unwrap_or_default(),
            k8s_vip_external: cloud
                .workloads
                .values()
                .find_map(|w| w.vip.as_deref())
                .and_then(|vip| cloud.floating_of(vip))
                .unwrap_or_default()
                .to_string(),
            k8s_vip_holder: cloud
                .workloads
                .iter()
                .filter(|(_, w)| w.vip_held)
                .map(|(n, _)| n.clone())
                .min()
                .unwrap_or_default(),
            k8s_vip_default: master.map_or_else(String::new, |m| {
                let used: Vec<&str> = cloud
                    .servers
                    .iter()
                    .map(|s| s.private_ip.as_str())
                    .collect();
                kubevip::suggest_vip(&m.private_ip, &used)
            }),
            k8s_master_ip: master
                .and_then(|m| m.floating_ip.clone())
                .unwrap_or_default(),
            gh_image: if gh_repo.is_empty() {
                String::new()
            } else {
                github::image_of(&gh_repo)
            },
            dk_draft: console.dk_draft().map(|d| DockerDraftView {
                repo: d.repo,
                label: d.label,
                dockerfile: d.dockerfile,
                port: d.port,
            }),
            dk_port: console
                .dk_draft()
                .map_or_else(|| "80".to_string(), |d| d.port.to_string()),
            gh_app: if gh_repo.is_empty() {
                String::new()
            } else {
                github::default_app_name(&gh_repo)
            },
            gh_pkg_url: if gh_repo.is_empty() {
                String::new()
            } else {
                format!(
                    "https://github.com/users/{}/packages/container/package/{}",
                    github::owner_of(&gh_repo),
                    github::name_of(&gh_repo).to_lowercase()
                )
            },
            gh_repo_url: if gh_repo.is_empty() {
                String::new()
            } else {
                format!("https://github.com/{gh_repo}")
            },
            gh_error: gh.error.clone().unwrap_or_default(),
            gh_fetching: gh.fetching,
            gh_runs,
            gh_repo,
            shell: Shell::for_path("/integrated"),
            tab,
            tab_links,
            tab_key: tab.key(),
            diagram,
            has_state: snapshot.cloud.is_some(),
            state_error: cloud.error.clone(),
            summary: format!("노드 {} · VM {}", cloud.computes.len(), cloud.servers.len()),
            detail: selected.as_deref().and_then(|id| detail_for(id, &cloud)),
            terminal,
            job: snapshot.job,
            notice: query.notice.as_deref().and_then(notice_text),
            refresh_url,
            clear_href: selected.as_ref().map(|_| link_for(tab, None)),
            servers,
            gauges,
            flavors,
            flavor_rows,
            images,
            controller: console.config.controller.clone(),
            project: console.config.project.clone(),
        }
    }
}

fn detail_for(id: &str, cloud: &CloudState) -> Option<Detail> {
    if id == "controller" {
        return Some(Detail {
            title: "controller".into(),
            lines: vec![
                "OpenStack 컨트롤러: Keystone(인증), Nova API·스케줄러, Neutron(네트워크), Glance(이미지), Horizon이 동작합니다.".into(),
                "VM은 올리지 않고 관리 역할만 합니다.".into(),
            ],
            vm_name: None,
            vm_is_active: false,
            vm_is_shutoff: false,
        });
    }
    if let Some(name) = id.strip_prefix("node:") {
        let node = cloud.computes.iter().find(|c| c.name == name)?;
        let count = cloud.servers.iter().filter(|s| s.host == name).count();
        return Some(Detail {
            title: format!("컴퓨트 노드 · {}", node.name),
            lines: vec![
                format!(
                    "IP {} · 상태 {}",
                    node.ip,
                    if node.up { "up" } else { "down" }
                ),
                format!(
                    "VM {count}개 · vCPU {}/{} · 메모리 {}/{} MB",
                    node.vcpus_used, node.vcpus, node.memory_mb_used, node.memory_mb
                ),
                "이 노드의 KVM에서 VM이 실제로 실행됩니다.".into(),
            ],
            vm_name: None,
            vm_is_active: false,
            vm_is_shutoff: false,
        });
    }
    if let Some(rest) = id.strip_prefix("ct:") {
        let (vm, name) = rest.split_once('/')?;
        let container = cloud
            .workloads
            .get(vm)?
            .containers
            .iter()
            .find(|c| c.name == name)?;
        let server = cloud.servers.iter().find(|s| s.name == vm)?;
        let fip = server.floating_ip.clone().unwrap_or_default();
        let mut lines = vec![
            format!("이미지 {} · 상태 {}", container.image, container.status),
            format!("실행 위치: {vm} (Docker)"),
        ];
        if let Some(port) = container.host_port {
            lines.push(format!("외부 접속: http://{fip}:{port} — 이 PC → 외부망 → 라우터 → arba-net → {vm} → 컨테이너"));
        }
        return Some(Detail {
            title: format!("컨테이너 · {name}"),
            lines,
            vm_name: None,
            vm_is_active: false,
            vm_is_shutoff: false,
        });
    }
    if let Some(pod_name) = id.strip_prefix("pod:") {
        let pod = cloud
            .workloads
            .values()
            .flat_map(|w| w.pods.iter())
            .find(|p| p.name == pod_name)?;
        return Some(Detail {
            title: format!("Pod · {}", pod.name),
            lines: vec![
                format!(
                    "이미지 {} · 상태 {} · 노드 {}",
                    pod.image, pod.phase, pod.node
                ),
                "Deployment가 개수를 유지합니다. Pod를 지우면 새 Pod가 만들어집니다(자가 치유)."
                    .into(),
            ],
            vm_name: None,
            vm_is_active: false,
            vm_is_shutoff: false,
        });
    }
    let name = id.strip_prefix("vm:")?;
    let server = cloud.servers.iter().find(|s| s.name == name)?;
    Some(Detail {
        title: server.name.clone(),
        lines: vec![
            format!(
                "상태 {} · 노드 {} · {} · {}",
                server.status, server.host, server.flavor, server.image
            ),
            format!(
                "내부 IP {}{}",
                server.private_ip,
                server
                    .floating_ip
                    .as_ref()
                    .map(|f| format!(" · Floating IP {f}"))
                    .unwrap_or_default()
            ),
        ],
        vm_name: Some(server.name.clone()),
        vm_is_active: server.status == "ACTIVE",
        vm_is_shutoff: server.status == "SHUTOFF",
    })
}
