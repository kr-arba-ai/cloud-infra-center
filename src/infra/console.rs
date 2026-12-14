//! 콘솔이 공유하는 상태: 작업 로그, 진행 중인 작업, 클라우드 상태 캐시.
//!
//! 작업은 한 번에 하나만 돈다(실제 인프라를 바꾸는 명령이 겹치지 않도록).
//! 화면은 이 객체의 `snapshot()` 만 읽으므로 SSH가 느려도 페이지는 바로 열린다.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use super::{
    exec::{Executor, LOCAL_TARGET},
    github::{self, GhRun},
    haproxy,
    openstack,
    workload::{self, Workload},
};
use crate::config::Config;

const LOG_CAPACITY: usize = 500;
/// 이 시간이 지난 상태는 페이지를 열 때 백그라운드에서 다시 읽는다.
const STATE_MAX_AGE: Duration = Duration::from_secs(15);
/// 작업이 없을 때 페이지를 열면 이 정도만 지나도 상태를 다시 읽는다.
const PAGE_MAX_AGE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    /// `$ ` 로 시작하는, 실제로 실행된 명령
    Command,
    Output,
    Info,
    Error,
}

#[derive(Clone)]
pub struct LogLine {
    pub kind: LineKind,
    pub text: String,
}

/// 진행 중인 작업이 건드리는 대상. 구성도에서 흐리게 물결치며 "준비 중"으로 보인다.
#[derive(Clone, Debug)]
pub enum Subject {
    /// 아직 없는 VM(만드는 중)
    NewVm(String),
    Vm(String),
    /// 아직 없는 컨테이너(실행하는 중)
    NewContainer {
        vm: String,
        name: String,
        image: String,
    },
    Container {
        vm: String,
        name: String,
    },
    /// 아직 없는 Pod(배포하는 중). node 는 놓일 VM 이름
    NewPod {
        node: String,
        name: String,
        /// 올라갈 이미지(알면 카드에 같이 보인다, 모르면 빈 문자열)
        image: String,
    },
    Pod(String),
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub subject: Subject,
    /// 카드에 보일 말(예: "생성 중…")
    pub label: String,
}

impl Pending {
    pub fn new(subject: Subject, label: &str) -> Self {
        Self {
            subject,
            label: label.to_string(),
        }
    }
}

#[derive(Clone)]
pub struct JobStatus {
    pub title: String,
    pub running: bool,
    /// 끝난 뒤의 결과 (성공 여부)
    pub succeeded: Option<bool>,
    /// 이 작업이 건드리는 대상들(구성도에 "준비 중"으로 보인다)
    pub pending: Vec<Pending>,
}

#[derive(Clone, Default)]
pub struct ServerInfo {
    pub id: String,
    pub name: String,
    pub status: String,
    pub host: String,
    pub flavor: String,
    pub image: String,
    pub private_ip: String,
    pub floating_ip: Option<String>,
}

impl CloudState {
    /// 한 컴퓨트 노드의 VM 들이 CPU 상한까지 감안해 실제로 쓸 수 있는 vCPU 양(상한이 걸린 VM 이 하나라도 있을 때만).
    pub fn effective_vcpus(&self, host: &str) -> Option<f64> {
        let mut limited = false;
        let mut total = 0.0;
        for server in self.servers.iter().filter(|s| s.host == host) {
            let vcpus = self
                .flavors
                .iter()
                .find(|f| f.name == server.flavor)
                .map_or(0, |f| f.vcpus) as f64;
            match super::openstack::cpu_limit_of(&server.flavor) {
                Some(percent) => {
                    limited = true;
                    total += vcpus * f64::from(percent) / 100.0;
                }
                None => total += vcpus,
            }
        }
        limited.then_some(total)
    }
}

#[derive(Clone, Default)]
pub struct FlavorInfo {
    pub name: String,
    pub vcpus: u64,
    pub ram_mb: u64,
    pub disk_gb: u64,
}

#[derive(Clone, Default)]
pub struct ImageInfo {
    pub name: String,
}

#[derive(Clone, Default)]
pub struct ComputeNode {
    pub name: String,
    pub ip: String,
    pub up: bool,
    pub vcpus: u64,
    pub vcpus_used: u64,
    pub memory_mb: u64,
    pub memory_mb_used: u64,
}

/// 실제 OpenStack에서 읽어 온 현재 상태.
#[derive(Clone, Default)]
pub struct CloudState {
    pub servers: Vec<ServerInfo>,
    pub flavors: Vec<FlavorInfo>,
    pub images: Vec<ImageInfo>,
    pub computes: Vec<ComputeNode>,
    /// (내부 주소, Floating IP) 목록. VM 에 붙지 않은 것(예: API VIP)도 들어 있다.
    pub floating: Vec<(String, String)>,
    /// VM 이름 → VM 안에서 조사한 결과 (Docker 컨테이너, K8s 노드·Pod)
    pub workloads: HashMap<String, Workload>,
    /// 읽기에 실패했을 때의 이유 (이전 값이 있으면 같이 보여 준다)
    pub error: Option<String>,
}

impl CloudState {
    /// 내부 주소에 붙은 Floating IP.
    pub fn floating_of(&self, fixed: &str) -> Option<&str> {
        self.floating
            .iter()
            .find(|(f, ip)| f == fixed && !ip.is_empty())
            .map(|(_, ip)| ip.as_str())
    }
}

impl ServerInfo {
    /// SSH로 들어가 Docker/K8s 작업을 할 수 있는 VM인가: 켜져 있고, Floating IP가 있고, Ubuntu 이미지.
    pub fn is_workload_target(&self) -> bool {
        self.status == "ACTIVE"
            && self.floating_ip.is_some()
            && self.image.to_lowercase().contains("ubuntu")
    }
}

/// 작업의 한 단계: 어느 서버에서 어떤 스크립트를 실행할지.
pub struct JobStep {
    /// `user@host`
    pub target: String,
    /// 랩 VM이면 true (호스트 키를 기억하지 않는다)
    pub lab_vm: bool,
    /// 앞 단계의 출력을 받아 스크립트를 만든다. 만들 수 없으면(None) 작업을 중단한다.
    pub script: Box<dyn FnOnce(&str) -> Option<String> + Send>,
}

impl JobStep {
    pub fn on_controller(target: &str, script: String) -> Self {
        Self {
            target: target.to_string(),
            lab_vm: false,
            script: Box::new(move |_| Some(script)),
        }
    }

    /// 이 PC 에서 직접 실행하는 단계(예: gh).
    pub fn on_local(script: String) -> Self {
        Self {
            target: LOCAL_TARGET.to_string(),
            lab_vm: false,
            script: Box::new(move |_| Some(script)),
        }
    }

    pub fn on_vm(target: String, script: String) -> Self {
        Self {
            target,
            lab_vm: true,
            script: Box::new(move |_| Some(script)),
        }
    }

    /// 앞 단계 출력에서 값을 뽑아 쓰는 단계(예: join 명령).
    pub fn on_vm_from_previous(
        target: String,
        script: impl FnOnce(&str) -> Option<String> + Send + 'static,
    ) -> Self {
        Self {
            target,
            lab_vm: true,
            script: Box::new(script),
        }
    }
}

/// 화면이 읽는 복사본.
pub struct Snapshot {
    pub log: Vec<LogLine>,
    pub job: Option<JobStatus>,
    pub cloud: Option<CloudState>,
    pub refreshing: bool,
    pub cloud_age_secs: Option<u64>,
}

struct Inner {
    log: VecDeque<LogLine>,
    job: Option<JobStatus>,
    cloud: Option<(Instant, CloudState)>,
    refreshing: bool,
    /// 진행 중인 작업을 중간에 끊는 손잡이
    abort: Option<tokio::task::AbortHandle>,
    /// 연결한 GitHub 저장소(소유자/이름)
    gh_repo: Option<String>,
    /// 마지막으로 읽은 빌드 목록(또는 읽지 못한 이유)
    gh_runs: Option<(Instant, Result<Vec<GhRun>, String>)>,
    gh_fetching: bool,
    /// Docker 탭에서 만든 Dockerfile 초안(저장소에 넣기 전까지 들고 있는다)
    dk_draft: Option<super::dockerfile::Draft>,
}

/// 화면이 읽는 GitHub 상태 복사본.
pub struct GhSnapshot {
    pub repo: Option<String>,
    pub runs: Vec<GhRun>,
    pub error: Option<String>,
    pub fetching: bool,
}

/// 연결한 저장소를 기억해 두는 파일(서버를 다시 켜도 유지). 실제 SSH 실행기일 때만 쓴다.
const GH_REPO_FILE: &str = ".cic-gh-repo";

pub struct Console {
    pub config: ConsoleConfig,
    executor: Executor,
    inner: Mutex<Inner>,
}

/// 콘솔이 필요한 설정만 모은 값.
#[derive(Clone)]
pub struct ConsoleConfig {
    pub controller: String,
    pub project: String,
    pub vm_user: String,
}

impl From<&Config> for ConsoleConfig {
    fn from(config: &Config) -> Self {
        Self {
            controller: config.controller_ssh.clone(),
            project: config.openstack_project.clone(),
            vm_user: config.vm_user.clone(),
        }
    }
}

pub struct Busy;

impl Console {
    pub fn new(config: ConsoleConfig, executor: Executor) -> Arc<Self> {
        let executor_kind = executor.clone();
        Arc::new(Self {
            config,
            executor,
            inner: Mutex::new(Inner {
                log: VecDeque::new(),
                job: None,
                cloud: None,
                refreshing: false,
                abort: None,
                gh_repo: if matches!(executor_kind, Executor::Ssh) {
                    std::fs::read_to_string(GH_REPO_FILE)
                        .ok()
                        .and_then(|text| github::valid_repo(&text))
                } else {
                    None
                },
                gh_runs: None,
                gh_fetching: false,
                dk_draft: None,
            }),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn snapshot(&self) -> Snapshot {
        let inner = self.lock();
        Snapshot {
            log: inner.log.iter().cloned().collect(),
            job: inner.job.clone(),
            cloud: inner.cloud.as_ref().map(|(_, state)| state.clone()),
            refreshing: inner.refreshing,
            cloud_age_secs: inner.cloud.as_ref().map(|(at, _)| at.elapsed().as_secs()),
        }
    }

    fn push(&self, kind: LineKind, text: impl Into<String>) {
        let mut inner = self.lock();
        inner.log.push_back(LogLine {
            kind,
            text: text.into(),
        });
        while inner.log.len() > LOG_CAPACITY {
            inner.log.pop_front();
        }
    }

    pub fn gh_snapshot(&self) -> GhSnapshot {
        let inner = self.lock();
        let (runs, error) = match &inner.gh_runs {
            Some((_, Ok(runs))) => (runs.clone(), None),
            Some((_, Err(message))) => (Vec::new(), Some(message.clone())),
            None => (Vec::new(), None),
        };
        GhSnapshot {
            repo: inner.gh_repo.clone(),
            runs,
            error,
            fetching: inner.gh_fetching,
        }
    }

    /// 저장소를 연결한다(형식이 맞을 때만). 이전 빌드 목록은 버린다.
    pub fn set_gh_repo(&self, repo: &str) -> bool {
        let Some(repo) = github::valid_repo(repo) else {
            return false;
        };
        if matches!(self.executor, Executor::Ssh) {
            let _ = std::fs::write(GH_REPO_FILE, &repo);
        }
        let mut inner = self.lock();
        inner.gh_repo = Some(repo);
        inner.gh_runs = None;
        true
    }

    pub fn dk_draft(&self) -> Option<super::dockerfile::Draft> {
        self.lock().dk_draft.clone()
    }

    pub fn set_dk_draft(&self, draft: Option<super::dockerfile::Draft>) {
        self.lock().dk_draft = draft;
    }

    /// 화면에 로그를 남기지 않고 이 PC 에서 명령을 실행해 출력만 받는다(상태 조회·토큰 확인용).
    pub async fn local_quiet(&self, script: &str) -> super::exec::ExecOutput {
        self.executor.run(LOCAL_TARGET, script, false, |_| {}).await
    }

    /// 빌드 목록이 없거나 오래됐으면 백그라운드에서 다시 읽는다. 페이지 열기를 막지 않는다.
    pub fn gh_refresh_if_stale(self: &Arc<Self>) {
        let stale = {
            let inner = self.lock();
            inner.gh_repo.is_some()
                && !inner.gh_fetching
                && inner
                    .gh_runs
                    .as_ref()
                    .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(8))
        };
        if stale {
            self.gh_refresh_now();
        }
    }

    pub fn gh_refresh_now(self: &Arc<Self>) {
        let repo = {
            let mut inner = self.lock();
            if inner.gh_fetching {
                return;
            }
            let Some(repo) = inner.gh_repo.clone() else {
                return;
            };
            inner.gh_fetching = true;
            repo
        };
        let console = Arc::clone(self);
        tokio::spawn(async move {
            let result = match github::runs_script(&repo) {
                Some(script) => {
                    let output = console.local_quiet(&script).await;
                    github::parse_runs(&output.text)
                }
                None => Err("저장소 이름 형식이 올바르지 않습니다.".to_string()),
            };
            let mut inner = console.lock();
            inner.gh_runs = Some((Instant::now(), result));
            inner.gh_fetching = false;
        });
    }

    pub fn clear_log(&self) {
        self.lock().log.clear();
    }

    /// 상태가 없거나 오래됐으면 백그라운드에서 다시 읽는다. 페이지 열기를 막지 않는다.
    ///
    /// 작업이 없을 때 화면을 열거나 새로고침하면 몇 초만 지나도 다시 읽는다(밖에서 VM 을 늘린 것도 바로 보이게).
    /// 작업 중에는 화면이 2초마다 스스로 갱신되므로 15초 간격을 지킨다.
    pub fn refresh_if_stale(self: &Arc<Self>) {
        let stale = {
            let inner = self.lock();
            let working = inner.job.as_ref().is_some_and(|job| job.running);
            let limit = if working { STATE_MAX_AGE } else { PAGE_MAX_AGE };
            !inner.refreshing
                && inner
                    .cloud
                    .as_ref()
                    .map_or(true, |(at, _)| at.elapsed() > limit)
        };
        if stale {
            self.refresh_now();
        }
    }

    pub fn refresh_now(self: &Arc<Self>) {
        {
            let mut inner = self.lock();
            if inner.refreshing {
                return;
            }
            inner.refreshing = true;
        }
        let console = Arc::clone(self);
        tokio::spawn(async move {
            let script = openstack::state_script(&console.config.project);
            let output = console
                .executor
                .run(&console.config.controller, &script, false, |_| {})
                .await;
            let parsed = openstack::parse_state(&output.text);
            let result = match parsed {
                Ok(mut state) => {
                    state.workloads = console.probe_workloads(&state.servers).await;
                    Ok(state)
                }
                Err(message) => Err(message),
            };
            let mut inner = console.lock();
            inner.refreshing = false;
            match result {
                Ok(state) => inner.cloud = Some((Instant::now(), state)),
                Err(message) => {
                    // 이전 상태가 있으면 유지하고 오류만 덧붙인다.
                    let mut state = inner
                        .cloud
                        .as_ref()
                        .map(|(_, s)| s.clone())
                        .unwrap_or_default();
                    state.error = Some(message);
                    inner.cloud = Some((Instant::now(), state));
                }
            }
        });
    }

    /// 조사 대상 VM마다 동시에 접속해서 안에서 도는 것(Docker, K8s)을 읽는다.
    async fn probe_workloads(
        self: &Arc<Self>,
        servers: &[ServerInfo],
    ) -> HashMap<String, Workload> {
        let probes = servers
            .iter()
            .filter(|s| s.is_workload_target())
            .map(|server| {
                let console = Arc::clone(self);
                let name = server.name.clone();
                let target = format!(
                    "{}@{}",
                    console.config.vm_user,
                    server.floating_ip.clone().unwrap_or_default()
                );
                async move {
                    let output = console
                        .executor
                        .run(&target, &probe_script(), true, |_| {})
                        .await;
                    (name, workload::parse_probe(&output.text))
                }
            });
        futures_util::future::join_all(probes)
            .await
            .into_iter()
            .collect()
    }

    /// 작업을 시작한다. 이미 진행 중이면 `Busy`.
    /// 단계(`JobStep`)를 순서대로 실행하고, 하나라도 실패하면 거기서 멈춘다.
    /// 끝나면 클라우드 상태를 다시 읽는다.
    pub fn start_job(self: &Arc<Self>, title: &str, steps: Vec<JobStep>) -> Result<(), Busy> {
        {
            let mut inner = self.lock();
            if inner.job.as_ref().is_some_and(|job| job.running) {
                return Err(Busy);
            }
            inner.job = Some(JobStatus {
                title: title.to_string(),
                running: true,
                succeeded: None,
                pending: Vec::new(),
            });
        }
        self.push(LineKind::Info, format!("▶ {title}"));
        let console = Arc::clone(self);
        let title = title.to_string();
        let handle = tokio::spawn(async move {
            let total = steps.len();
            let mut previous_output = String::new();
            let mut ok = true;
            for (index, step) in steps.into_iter().enumerate() {
                if total > 1 {
                    console.push(
                        LineKind::Info,
                        format!("── 단계 {}/{} · {}", index + 1, total, step.target),
                    );
                }
                let Some(script) = (step.script)(&previous_output) else {
                    console.push(
                        LineKind::Error,
                        "이전 단계의 결과에서 필요한 값을 찾지 못해 중단합니다.",
                    );
                    ok = false;
                    break;
                };
                let sink = Arc::clone(&console);
                let output = console
                    .executor
                    .run(&step.target, &script, step.lab_vm, move |line: String| {
                        if is_noise(&line) {
                            return;
                        }
                        let kind = if line.starts_with("$ ") {
                            LineKind::Command
                        } else {
                            LineKind::Output
                        };
                        sink.push(kind, line);
                    })
                    .await;
                if !output.success() {
                    console.push(
                        LineKind::Error,
                        format!("✖ 실패: 종료 코드 {:?}", output.exit_code),
                    );
                    ok = false;
                    break;
                }
                previous_output = output.text;
            }
            if ok {
                console.push(LineKind::Info, format!("✔ 완료: {title}"));
            } else {
                console.push(LineKind::Error, format!("✖ 중단: {title}"));
            }
            if let Some(job) = console.lock().job.as_mut() {
                job.running = false;
                job.succeeded = Some(ok);
                job.pending.clear();
            }
            console.lock().abort = None;
            console.refresh_now();
        });
        self.lock().abort = Some(handle.abort_handle());
        Ok(())
    }

    /// 방금 시작한 작업이 건드리는 대상을 알린다(구성도 표시용).
    pub fn set_pending(&self, pending: Vec<Pending>) {
        if let Some(job) = self.lock().job.as_mut().filter(|job| job.running) {
            job.pending = pending;
        }
    }

    /// 진행 중인 작업을 취소한다. 로컬 ssh 프로세스는 함께 종료된다(kill_on_drop).
    /// 이미 원격에서 실행 중이던 명령은 ssh 연결이 끊기면서 중단된다.
    pub fn cancel_job(self: &Arc<Self>) -> bool {
        let title = {
            let mut inner = self.lock();
            let Some(job) = inner.job.as_mut().filter(|job| job.running) else {
                return false;
            };
            job.running = false;
            job.succeeded = Some(false);
            job.pending.clear();
            let title = job.title.clone();
            if let Some(handle) = inner.abort.take() {
                handle.abort();
            }
            title
        };
        self.push(LineKind::Error, format!("■ 취소됨: {title}"));
        self.refresh_now();
        true
    }
}

/// VM 안에서 실행하는 조사 스크립트 전체.
fn probe_script() -> String {
    format!("{}{}", workload::PROBE_SCRIPT, haproxy::PROBE_PART)
}

/// apt 진행률(`(Reading database ... 45%`)과 debconf 경고는 터미널에서 뺀다.
fn is_noise(line: &str) -> bool {
    line.contains("(Reading database")
        || line.starts_with("debconf:")
        || line.starts_with("dpkg-preconfigure:")
}
