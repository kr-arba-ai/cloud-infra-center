# cloud-infra-center — source-map.md

> 최종 확인: 2026-12-11 / 측정 기준: `src/` 36개 파일 9,449줄 337,923바이트, `templates/` 14개 파일 918줄 76,365바이트
> 용도: 이 프로젝트를 처음 보는 AI(또는 사람)가 전체 소스를 다 읽지 않고, 작업 도메인에 맞는 파일만 골라 읽도록 하는 지도.
> 이 파일 자체는 요약·포인터만 담는다. 상세 구현은 원본 파일을 읽을 것. 이 파일에 코드 전문을 복사하지 말 것.
> 파일 탐색 및 읽기 규칙은 `CLAUDE.md`를 따른다. 이 파일에는 규칙을 두지 않는다.

## 1. 프로젝트 개요

- 이름: `cloud-infra-center` (Cargo package `cloud-infra-center`, version `0.1.0`, edition `2024`)
- 정체: 클라우드 인프라 구축 센터. OpenStack / Docker / Kubernetes를 배우고 구축하는 교육용 웹앱 + 실제 인프라를 조작하는 통합 콘솔이 한 바이너리에 들어 있다.
- 언어/스택: Rust, Axum 0.8.9, Askama 0.16.1 (+ `askama_web` axum-0.8), Tokio 1.54.1(full), Serde/Serde JSON, tower-http(fs/trace/compression-gzip/normalize-path), tracing.
- 진입점: `src/main.rs` → `Config::from_env()` → `app::build_router(&config)` → `axum::serve` (기본 바인드 `127.0.0.1:8090`, `CIC_ADDR`로 변경).
- 핵심 개념: 화면은 학습용 정적 페이지(`/`, `/openstack`, `/docker`, `/k8s` 계열)와, 실제 작업을 수행하는 통합 콘솔(`/integrated`)로 나뉜다. 콘솔은 SSH로 컨트롤러에 접속해 `infra/*`가 생성한 셸 스크립트를 실행한다.
- 주석·UI 언어: 한국어. 템플릿은 `lang="ko"`.

## 2. 실행·설정

```sh
cargo run            # 기본 http://127.0.0.1:8090
cargo test           # tests/routes.rs + 각 모듈 내 단위 테스트
```

| 환경 변수 | 기본값 | 의미 / 사용처 |
|---|---|---|
| `CIC_ADDR` | `127.0.0.1:8090` | 서버 바인드 주소 (`config.rs`) |
| `CIC_STATIC_DIR` | `static` | 정적 파일 디렉터리 (`app.rs`의 `/static` ServeDir) |
| `CIC_CONTROLLER_SSH` | `arba@192.168.1.101` | OpenStack 명령을 실행할 컨트롤러 SSH 대상 |
| `CIC_OS_PROJECT` | `arba` | 콘솔이 다루는 OpenStack 프로젝트. 이 밖의 자원은 건드리지 않음 |
| `CIC_VM_USER` | `ubuntu` | 콘솔이 만든 VM에 접속할 계정 |
| `CIC_STATE_FILE` | `data/console-state.json` | 콘솔 상태(VM 목록 등) 캐시 파일 |
| `RUST_LOG` | `info,tower_http=info` | 없으면 이 기본 필터 사용 (`main.rs`) |

기타: `.cic-gh-repo` 파일에 GitHub 기본 저장소 `kr-arba-ai/cic-k8s-test`가 들어 있다. `.gitignore`는 `target/`, `.cic-gh-repo`, `NUL`, `*.log`를 제외한다.

## 3. 아키텍처·데이터 흐름

```
main.rs (Tokio, tracing 초기화)
  └─ config.rs Config::from_env()
  └─ app.rs build_router() / build_router_with(config, Executor::Ssh)
       ├─ routes::router()                      # routes/mod.rs가 6개 라우터 merge
       ├─ nest_service("/static", ServeDir)     # static/css, static/js
       ├─ middleware: reject_cross_origin_writes (CSRF: Origin != Host인 쓰기 요청 403)
       │              revalidate_static (/static/* 에 Cache-Control: no-cache)
       │              CompressionLayer, TraceLayer
       └─ fallback: 끝 슬래시 정규화(Redirect) / 그 외 404 → AppError::NotFound → NotFoundView
state.rs AppState { console: Arc<Console> }     # 모든 핸들러가 공유
  └─ infra/console.rs Console
       ├─ 상태: CloudState(ServerInfo/FlavorInfo/ImageInfo/ComputeNode),
       │         JobStep/JobStatus/Pending, Snapshot/GhSnapshot, 로그(LogLine)
       ├─ 주기 갱신: refresh_if_stale / refresh_now, gh_refresh_if_stale / gh_refresh_now,
       │         probe_workloads (infra/workload.rs PROBE_SCRIPT)
       └─ 작업 실행: start_job(title, Vec<JobStep>) / cancel_job
            └─ infra/exec.rs Executor::run(target, script)
                 ├─ target "local" → 로컬 bash, 그 외 → SSH로 컨트롤러/VM에 실행
                 └─ 스크립트 본문은 infra/{openstack,docker,kubernetes,haproxy,kubevip,github,dockerfile}.rs가 문자열로 생성
views/* (Askama Template) → templates/*.html → HTML 응답
content/* (데이터만, 코드와 분리) → views가 읽어 템플릿에 주입
```

- 라우트 → 뷰 → 템플릿은 1:1에 가깝다. 예: `routes/docker.rs` → `views/docker.rs`의 `DockerInfoView` → `templates/pages/docker_info.html`.
- `views/diagram.rs`는 예외적으로 크다(2,151줄). 통합 콘솔의 토폴로지 다이어그램 좌표·연결을 계산한다. `static/js/diagram.js`가 브라우저에서 드래그·줌·간선 재배치를 맡는다.
- 테스트용 실행기는 `app::build_router_with`에 다른 `Executor`를 주입하는 방식으로 교체한다(`tests/routes.rs`의 `console_app` 참고).

## 4. 디렉터리 구조 (크기 포함)

```
C:\claude\cloud-infra-center\
├── Cargo.toml                  # 651B, 의존성 (아래 §2·§5 참고)
├── Cargo.lock                  # 23,860B — 읽지 말 것
├── .cic-gh-repo                # 23B, kr-arba-ai/cic-k8s-test
├── .gitignore                  # target/, .cic-gh-repo, NUL, *.log
├── README.md                   # 프로젝트 소개, 실행, 환경 변수
├── source-map.md               # 이 파일
├── src/                        # 36개 파일, 9,449줄, 337,923B
│   ├── lib.rs                  # 20줄, 모듈 선언 + 모듈 책임 주석
│   ├── main.rs                 # 26줄, 진입점
│   ├── app.rs                  # 92줄, 라우터 조립·미들웨어·fallback
│   ├── config.rs               # 38줄, Config + from_env()
│   ├── state.rs                # 10줄, AppState { console: Arc<Console> }
│   ├── error.rs                # 22줄, AppError::NotFound → 404
│   ├── content/                # 4개 파일, 553줄 — 데이터(교육 콘텐츠)
│   ├── infra/                  # 10개 파일, 3,487줄 — 실제 인프라 조작(스크립트 생성·실행)
│   ├── routes/                 # 7개 파일, 1,819줄 — URL 핸들러
│   └── views/                  # 7개 파일, 3,381줄 — Askama 뷰 모델
├── templates/                  # 14개 파일, 918줄, 76,365B
│   ├── base.html, components.html, not_found.html
│   └── pages/                  # 도메인별 11개 페이지 (integrated.html 43,333B로 최대)
├── static/                     # 6개 파일
│   ├── css/app.css             # 49,555B
│   ├── js/diagram.js           # 42,053B, 다이어그램 상호작용
│   └── fonts/                  # PretendardVariable.woff2 2,057,688B 등 — 읽지 말 것
├── tests/
│   └── routes.rs               # 12,024B, 통합 테스트
└── target/                     # 4,931개 파일, 빌드 결과물 — 읽지 말 것, 검색에서도 제외
```

## 5. 파일 지도 — 도메인별

### 5.1 코어: 진입·설정·공유 상태

| 파일 | 줄/크기 | 용도 | 핵심 심볼 | 관련 파일 |
|---|---|---|---|---|
| `src/lib.rs` | 20줄 / 809B | 모듈 선언. 각 모듈 책임이 주석으로 적혀 있음. 아키텍처 파악의 첫 파일 | `pub mod app, config, content, error, infra, routes, state, views` | 전부 |
| `src/main.rs` | 26줄 / 917B | 진입점. tracing 초기화, `Config::from_env()`, `app::build_router`, `axum::serve` | `main()` | `app.rs`, `config.rs` |
| `src/app.rs` | 92줄 / 3,441B | 라우터 조립 + `/static` + 404 + 압축·요청 로그 + 미들웨어 | `build_router()`, `build_router_with(config, Executor)`, `revalidate_static()`, `fallback()`, `reject_cross_origin_writes()` | `routes/mod.rs`, `state.rs`, `infra/console.rs`, `infra/exec.rs` |
| `src/config.rs` | 38줄 / 1,833B | 실행 설정. 환경 변수 → 기본값 | `Config { bind_address, static_dir, controller_ssh, openstack_project, vm_user, state_file }`, `Config::from_env()` | `main.rs`, `app.rs`, `infra/console.rs` |
| `src/state.rs` | 10줄 / 195B | 모든 핸들러가 공유하는 상태 | `AppState { console: Arc<Console> }` | `infra/console.rs` |
| `src/error.rs` | 22줄 / 494B | 공통 에러 응답. 현재는 404만 있음 | `AppError::NotFound { path }`, `IntoResponse` | `views/mod.rs` (`NotFoundView`) |

### 5.2 콘텐츠 (`src/content/`) — 코드가 아닌 “데이터”. 교육 내용 고칠 때는 이 디렉터리만 보면 된다

| 파일 | 줄/크기 | 용도 | 핵심 심볼 |
|---|---|---|---|
| `src/content/mod.rs` | 7줄 / 237B | 모듈 선언 | `glossary, nav, pages, steps` |
| `src/content/nav.rs` | 91줄 / 2,257B | 좌측 메뉴 구조 | `NavItem { path, label }`, `NavGroup { title, items }`, `NAV` — 그룹: 개요 / OPENSTACK / DOCKER / KUBERNETES / 통합 |
| `src/content/pages.rs` | 58줄 / 1,374B | 페이지 목록(경로→제목). `views::Shell`이 제목 조회에 사용 | `PageSpec { path, title }`, `PAGES` (11개), `find(path)` |
| `src/content/steps.rs` | 274줄 / 14,046B | 구축 가이드 단계 데이터 | `Step { title, ... }`, `OPENSTACK_STEPS` (호스트 준비 → Kolla-Ansible 설치 → inventory/globals.yml → 비밀번호 → bootstrap-servers → prechecks → deploy → post-deploy → 이미지/네트워크/Flavor 준비), `DOCKER_STEPS` (apt → Docker Engine 설치 → 일반 사용자 → hello-world …), `KUBERNETES_STEPS` (containerd → kubeadm/kubelet/kubectl → 마스터 초기화 → CNI → 워커 합류 → 첫 앱) |
| `src/content/glossary.rs` | 201줄 / 5,640B | 용어·명령어 표 데이터 | `Term`, `OPENSTACK_TERMS`, `DOCKER_TERMS`, `KUBERNETES_OBJECTS`, `CommandRow`, `OPENSTACK_VM_COMMANDS`, `OPENSTACK_NODE_COMMANDS`, `DOCKER_CONTAINER_COMMANDS`, `KUBECTL_COMMANDS` |

페이지 목록(`PAGES`, `content/pages.rs`): `/` 개요, `/openstack` 안내, `/openstack/build` 구축 가이드, `/openstack/manage` 구축 후 VM 관리, `/docker` 안내, `/docker/build` 구축 가이드, `/docker/manage` 이미지·컨테이너 운영, `/k8s` 안내, `/k8s/build` 구축 가이드, `/k8s/manage` 운영, `/integrated` 통합 구축 콘솔.

### 5.3 인프라 (`src/infra/`) — 실제 인프라를 바꾸는 계층. 스크립트 문자열을 생성하고, `exec`로 실행한다

| 파일 | 줄/크기 | 용도 | 핵심 심볼 |
|---|---|---|---|
| `src/infra/mod.rs` | 19줄 / 860B | 모듈 선언 + 각 모듈 한 줄 설명 | `console, docker, dockerfile, exec, github, haproxy, kubernetes, kubevip, openstack, workload` |
| `src/infra/exec.rs` | 197줄 / 6,259B | 명령 실행기. 로컬 bash 또는 SSH 실행, 출력 스트리밍 | `LOCAL_TARGET = "local"`, `ExecOutput { success() }`, `MockFn`, `Executor { run(target, script), run_ssh(), local_bash() }`, 노이즈 라인 필터 `is_noise()` |
| `src/infra/console.rs` | 651줄 / 21,453B | 콘솔의 공유 객체. 작업(Job) 로그 + 클라우드 상태 캐시. 이 프로젝트에서 가장 중요한 상태 파일 | `Console`, `ConsoleConfig (From<&Config>)`, `CloudState { floating_of(), effective_vcpus() }`, `ServerInfo { is_workload_target() }`, `FlavorInfo`, `ImageInfo`, `ComputeNode`, `JobStep { on_controller(), on_local(), on_vm(), on_vm_from_previous() }`, `JobStatus`, `Pending { new() }`, `Subject`, `Snapshot`, `GhSnapshot`, `LogLine`, `LineKind`, `Busy`; 메서드 `new()`, `snapshot()`, `gh_snapshot()`, `set_gh_repo()`, `dk_draft()/set_dk_draft()`, `local_quiet()`, `gh_refresh_if_stale()/gh_refresh_now()`, `refresh_if_stale()/refresh_now()`, `start_job()/cancel_job()`, `set_pending()`, `clear_log()`, `probe_workloads()` |
| `src/infra/openstack.rs` | 535줄 / 21,093B | OpenStack 상태 조회·VM·Flavor·VIP 스크립트 생성 | `state_script()`, `parse_state() -> CloudState`, `project_prelude()`, `create_vm_script()`, `server_action_script()`, `open_ports_script()`, `create_flavor_script()`, `delete_flavor_script()`, `custom_flavor()`, `reserve_vip_script()`, `reserve_port_script()`, `vip_floating_script()`, `resize_vm_script()`, `cpu_limit_of()`, `vm_name()` (arba- 접두사 + 입력 검증), `shell_word_checked()` |
| `src/infra/docker.rs` | 167줄 / 7,248B | Docker 설치·컨테이너 실행 스크립트 | `HEADER` (bash prelude), `install_script()`, `uninstall_script(remove_data)`, `run_script(name, image, host_port, container_port)`, `action_script(action, name)`, `container_name()`, `image_ref()`, `host_port()` (입력 검증) |
| `src/infra/dockerfile.rs` | 328줄 / 12,055B | GitHub 저장소를 스캔해 Dockerfile 초안 생성·커밋 | `WORKFLOW_PATH = ".github/workflows/build.yml"`, `Kind { label(), default_port() }`, `Draft`, `detect(files)`, `scan_script(repo)`, `parse_scan(output)`, `suggest(kind, files, pkg, cargo)`, `commit_script(repo, dockerfile, overwrite)` |
| `src/infra/github.rs` | 335줄 / 12,381B | GitHub Actions 연동 (빌드·배포). 토큰을 로그에 남기지 않음 | `WORKFLOW_FILE = "build.yml"`, `valid_repo()`, `owner_of()`, `name_of()`, `image_of()`, `default_app_name()`, `GhRun`, `runs_script()`, `parse_runs()`, `trigger_script()`, `deploy_script()`, `docker_run_script()`, `has_read_packages()`, `clean_token()` |
| `src/infra/kubernetes.rs` | 275줄 / 12,003B | kubeadm 클러스터 구축·앱 배포 스크립트 | `HEADER`, `KUBECTL = "sudo kubectl --kubeconfig /etc/kubernetes/admin.conf"`, `prepare_node_script()`, `init_master_script(advertise_ip)`, `set_control_plane_endpoint_script()`, `print_join_command_script()`, `print_control_plane_join_script()`, `extract_join_command()`, `extract_control_plane_join_command()`, `join_script()`, `deploy_script(name, image, replicas, container_port)`, `scale_script()`, `delete_pod_script()`, `delete_app_script()`, `resource_name()`, `replicas()` |
| `src/infra/kubevip.rs` | 247줄 / 10,856B | K8s 컨트롤 플레인 VIP(kube-vip) 스크립트 | `VIP_PORT = "cic-k8s-vip"`, `valid_vip()`, `suggest_vip()`, `cert_script()`, `install_script(vip, load_balance)`, `switch_script()`, `finish_script()`, `extract_floating()` |
| `src/infra/haproxy.rs` | 331줄 / 10,998B | HAProxy 부하분산 + keepalived VIP 스크립트 | `VIP_PORT = "cic-lb-vip"`, `Server`, `LbInfo`, `Backend`, `parse_line()`, `setup_script(listen, port, servers)`, `keepalived_script(vip, own, peer, master)`, `test_web_script()`, `uninstall_script()`, `floating_script()`, `release_script()` |
| `src/infra/workload.rs` | 223줄 / 7,448B | VM 안의 워크로드(Docker 컨테이너, K8s 노드·Pod) 조사용 probe | `ContainerInfo`, `K8sNode`, `PodInfo`, `K8sRole`, `Workload`, `PROBE_SCRIPT`, `parse_probe(text) -> Workload` |

주의: `infra/*`의 대부분 함수는 “실행”이 아니라 “실행할 셸 스크립트 문자열을 만드는” 함수다. 동작을 바꾸려면 스크립트 생성 함수를, 실행 방식을 바꾸려면 `exec.rs`/`console.rs`를 본다.

### 5.4 라우트 (`src/routes/`) — URL = 파일. 라우터 파일 하나가 자기 URL만 가진다

| 파일 | 줄/크기 | GET 라우트 | POST 라우트 / 핸들러 |
|---|---|---|---|
| `src/routes/mod.rs` | 22줄 / 531B | — (merge 전용) | `router()` — overview, openstack, docker, kubernetes, integrated, haproxy 순으로 merge |
| `src/routes/overview.rs` | 15줄 / 282B | `GET /` → `OverviewView` | 없음 |
| `src/routes/openstack.rs` | 25줄 / 645B | `GET /openstack`, `/openstack/build`, `/openstack/manage` | 없음 (정적 안내 페이지) |
| `src/routes/docker.rs` | 26줄 / 593B | `GET /docker`, `/docker/build`, `/docker/manage` | 없음 |
| `src/routes/kubernetes.rs` | 26줄 / 628B | `GET /k8s`, `/k8s/build`, `/k8s/manage` | 없음 |
| `src/routes/haproxy.rs` | 302줄 / 10,207B | 없음 | `POST /integrated/lb/setup` (`setup`), `/integrated/lb/backends` (`backends`), `/integrated/lb/remove` (`remove`). 폼 파싱 헬퍼 `field()`, `port_of()`, `chosen()`, `web_steps()`, `pending()`, `balancers()` |
| `src/routes/integrated.rs` | 1,401줄 / 49,320B | `GET /integrated` (`page`, `ConsoleQuery`) | OpenStack: `POST /integrated/os/create` (`create_vm`), `/integrated/os/vm/{name}/{action}` (`vm_action`), `/integrated/os/create-custom`, `/integrated/os/flavor`, `/integrated/os/resize`, `/integrated/os/flavor/{name}/delete`. Docker: `/integrated/docker/install`, `/run`, `/uninstall`, `/gen/scan` (`dk_scan`), `/gen/commit` (`dk_commit`), `/gh-run` (`dk_gh_run`), `/integrated/docker/container/{vm}/{name}/{action}`. K8s: `/integrated/k8s/build`, `/add-cp`, `/vip`, `/deploy`, `/scale`, `/delete-pod/{pod}`, `/delete-app/{name}`. GitHub: `/integrated/gh/repo`, `/refresh`, `/build`, `/deploy`. 콘솔 공통: `/integrated/refresh`, `/integrated/log/clear`, `/integrated/job/cancel`. 폼 구조체 `CreateVmForm`, `CustomVmForm`, `FlavorForm`, `ResizeForm`, `DockerInstallForm`, `DockerRunForm`, `DockerUninstallForm`, `DkScanForm`, `DkCommitForm`, `DkGhRunForm`, `GhRepoForm`, `GhDeployForm`, `TabForm` |

### 5.5 뷰 (`src/views/`) — Askama 템플릿에 넣을 모델. 계산은 여기에, 출력은 템플릿에

| 파일 | 줄/크기 | 용도 | 핵심 심볼 | 템플릿 |
|---|---|---|---|---|
| `src/views/mod.rs` | 84줄 / 2,051B | 모든 페이지 공통 껍데기(제목·현재 경로·메뉴) + 404 뷰 | `NavLink`, `NavSection`, `build_nav(current_path)`, `Shell { for_path(path) }`, `NotFoundView::new(path)` | `not_found.html` |
| `src/views/overview.rs` | 20줄 / 344B | 개요 페이지 모델 | `OverviewView::new()` | `pages/overview.html` |
| `src/views/openstack.rs` | 110줄 / 3,096B | OpenStack 안내·구축·관리 페이지 모델 | `ServiceNode`, `MAP_CENTER_X = 300.0`, `MAP_CENTER_Y = 190.0`, `service_nodes()`, `OpenstackInfoView`, `OpenstackBuildView`, `OpenstackManageView` (각 `new()`) | `pages/openstack_info.html`, `pages/openstack_build.html`, `pages/openstack_manage.html` |
| `src/views/docker.rs` | 88줄 / 2,145B | Docker 안내·구축·관리 페이지 모델 | `DockerfileLine`, `dockerfile_lines()`, `DockerInfoView`, `DockerBuildView`, `DockerManageView` (각 `new()`) | `pages/docker_info.html`, `pages/docker_build.html`, `pages/docker_manage.html` |
| `src/views/kubernetes.rs` | 57줄 / 1,271B | K8s 안내·구축·관리 페이지 모델 | `KubernetesInfoView`, `KubernetesBuildView`, `KubernetesManageView` (각 `new()`) | `pages/k8s_info.html`, `pages/k8s_build.html`, `pages/k8s_manage.html` |
| `src/views/integrated.rs` | 975줄 / 35,807B | 통합 콘솔 페이지 모델. 탭·서버 행·Flavor 행·게이지·상세·LB 뷰를 한 파일에서 조립 | `Tab` (5개 탭, `ALL`, `key()`, `label()`, `css()`, `from_key()`), `TabLink`, `TermLine`, `FlavorRow`, `ServerRow`, `GaugeRow`, `Detail`, `DockerDraftView`, `DockerVm`, `DockerContainerRow`, `K8sCandidate`, `K8sNodeRow`, `K8sPodRow`, `GhRunRow`, `K8sApp`, `LbRow`, `LbChoice`, `LbServerOption`, `LbView`, `lb_view()`, `IntegratedView::new(console, query)`, `detail_for()`, `notice_text()` | `pages/integrated.html` (43,333B로 템플릿 중 최대) |
| `src/views/diagram.rs` | 2,151줄 / 77,106B | 통합 콘솔 토폴로지 다이어그램. 좌표·연결·그룹 배치를 계산. 소스 중 최대 파일 | `Diagram`, `NodeView`, `EdgeView`, `LineView`, `Rect { cx(), cy(), right(), bottom() }`, `Builder { node(), link(), contain(), edge() }`, `Diagram::build()`, `set_controller_address()`, `mark_pending()`, `with_pending()`, `select_id_for_vm()`, `f()`, `shorten()`, `percent()`; 파일 하단에 레이아웃 단위 테스트 다수 (연결이 클라우드 상태에서 유도되는지, VM 카드 그룹화, VIP→컨트롤 플레인→워커 경로 등) | `pages/integrated.html` 안에서 사용, `static/js/diagram.js`와 연동 |

### 5.6 템플릿 (`templates/`, Askama)

| 파일 | 크기 | 용도 |
|---|---|---|
| `templates/base.html` | 488B | 모든 페이지의 기본 골격 (`<!DOCTYPE html>`, `lang="ko"`) |
| `templates/components.html` | 3,184B | 공유 조각(매크로). `sidebar(nav)` 등. 다른 페이지는 `{% import "components.html" as c %}`로 사용 |
| `templates/not_found.html` | 540B | 404 페이지 (`views/mod.rs`의 `NotFoundView`) |
| `templates/pages/overview.html` | 4,221B | `/` 개요. 히어로 + 전체 그림 설명 |
| `templates/pages/openstack_info.html` | 4,247B | `/openstack` 안내 |
| `templates/pages/openstack_build.html` | 2,581B | `/openstack/build` 구축 가이드 |
| `templates/pages/openstack_manage.html` | 5,661B | `/openstack/manage` 구축 후 VM 관리 |
| `templates/pages/docker_info.html` | 2,585B | `/docker` 안내 |
| `templates/pages/docker_build.html` | 659B | `/docker/build` 구축 가이드 |
| `templates/pages/docker_manage.html` | 3,209B | `/docker/manage` 이미지·컨테이너 운영 |
| `templates/pages/k8s_info.html` | 2,741B | `/k8s` 안내 |
| `templates/pages/k8s_build.html` | 689B | `/k8s/build` 구축 가이드 |
| `templates/pages/k8s_manage.html` | 2,227B | `/k8s/manage` 운영 |
| `templates/pages/integrated.html` | 43,333B | `/integrated` 통합 콘솔. `<script src="/static/js/diagram.js" defer>` 포함, 작업 중일 때 2초 새로고침(`refresh_url`, noscript meta refresh) |

대부분의 `pages/*.html`은 `{% extends "base.html" %}` + `{% import "components.html" as c %}` + `{% block content %}` 구조다. `integrated.html`만 예외적으로 크고, `diagram.js`를 직접 로드한다.

### 5.7 정적 파일 (`static/`) · 테스트 (`tests/`)

| 파일 | 크기 | 용도 / 주의 |
|---|---|---|
| `static/css/app.css` | 49,555B | 전역 스타일. UI·레이아웃 수정 시 이 파일. 다이어그램 색·배치는 `views/diagram.rs`와 함께 봐야 할 수 있음 |
| `static/js/diagram.js` | 42,053B | 다이어그램 상호작용만 담당. 노드 드래그·줌·간선 재배치·스크롤 복원·뷰 저장. 함수: `route()`, `updateEdges()`, `place()`, `childrenOf()`, `resize()`, `fitContainers()`, `pinChips()`, `bind()`, `snapAll()`, `zoomAt()`, `applyView()`, `saveView()`, `restoreScroll()/rememberScroll()`, `clamp()`, `r1()` |
| `static/fonts/` | PretendardVariable.woff2 2,057,688B 외 | **읽지 말 것.** 폰트 바이너리다. 라이선스 텍스트(`LICENSE-*.txt`)도 코드 작업과 무관 |
| `tests/routes.rs` | 12,024B | 통합 테스트. `cargo test`로 실행. `console_app()`이 Mock 실행기를 주입한 라우터를 만든다. 테스트: `every_page_returns_200_with_its_own_path`, `current_page_is_highlighted_in_the_menu`, `unknown_path_returns_404_page`, `trailing_slash_redirects_to_canonical_path`, `static_files_are_served`, `pages_contain_no_script_and_no_external_resources`, `build_guides_render_their_steps_on_the_server`, `console_draws_servers_from_cloud_state`, `console_rejects_bad_input_without_running_anything`, `console_refuses_to_create_a_duplicate_name`, `console_runs_a_valid_create_request`, `creating_a_vm_shows_a_pulsing_placeholder_card_in_the_diagram`, `cross_origin_writes_are_rejected` |

## 6. 작업별 시작 파일 (태스크 인덱스)

| 하려는 작업 | 먼저 읽을 파일 | 그다음 (필요할 때만) |
|---|---|---|
| 서버가 안 뜬다 / 포트·주소 변경 | `src/main.rs`, `src/config.rs` | `src/app.rs` |
| 새 페이지 추가 | `src/content/pages.rs`, `src/content/nav.rs`, `src/routes/mod.rs` | 해당 도메인 `routes/*.rs` + `views/*.rs` + `templates/pages/*.html` |
| 메뉴·제목이 이상하다 | `src/content/nav.rs`, `src/content/pages.rs` | `src/views/mod.rs` (`build_nav`, `Shell`) |
| 구축 가이드 문구·순서 수정 | `src/content/steps.rs` | `src/views/{openstack,docker,kubernetes}.rs`, 해당 `templates/pages/*_build.html` |
| 용어·명령어 표 수정 | `src/content/glossary.rs` | 해당 `*_info.html` / `*_manage.html` |
| OpenStack VM 생성·삭제·리사이즈가 안 된다 | `src/routes/integrated.rs` (해당 핸들러), `src/infra/openstack.rs` | `src/infra/console.rs`, `src/infra/exec.rs` |
| Docker 설치·컨테이너 실행이 안 된다 | `src/infra/docker.rs`, `src/routes/integrated.rs` (`docker_install`/`docker_run`) | `src/infra/console.rs`, `src/views/integrated.rs` |
| K8s 클러스터 구축·join이 안 된다 | `src/infra/kubernetes.rs`, `src/infra/kubevip.rs` | `src/routes/integrated.rs` (`k8s_*`), `src/infra/console.rs` |
| HAProxy/VIP가 안 된다 | `src/infra/haproxy.rs`, `src/routes/haproxy.rs` | `src/infra/openstack.rs` (`reserve_vip_script` 등), `src/views/integrated.rs` (`LbView`) |
| GitHub Actions 빌드·배포가 안 된다 | `src/infra/github.rs`, `src/infra/dockerfile.rs` | `src/routes/integrated.rs` (`gh_*`, `dk_*`), `src/infra/console.rs` (`gh_snapshot`) |
| 통합 콘솔 화면·탭이 이상하다 | `src/views/integrated.rs`, `templates/pages/integrated.html` | `src/routes/integrated.rs`, `src/infra/console.rs` |
| 다이어그램 레이아웃·선이 이상하다 | `src/views/diagram.rs` | `static/js/diagram.js`, `templates/pages/integrated.html` |
| 다이어그램 드래그·줌이 안 된다 | `static/js/diagram.js` | `src/views/diagram.rs` (서버가 계산한 좌표·간선) |
| CSS·레이아웃이 이상하다 | `static/css/app.css` | 해당 `templates/pages/*.html`, `templates/base.html`, `templates/components.html` |
| 404·슬래시·CSRF·정적 캐시 문제 | `src/app.rs` | `src/error.rs`, `tests/routes.rs` |
| 상태가 갱신이 안 된다 / 로그가 안 보인다 | `src/infra/console.rs` (`refresh_*`, `snapshot`, `start_job`) | `src/infra/workload.rs`, `src/infra/openstack.rs` (`state_script`, `parse_state`) |

## 7. 주의사항·함정

- **가장 큰 파일 3개가 전체의 절반에 가깝다.** `views/diagram.rs` 77KB, `routes/integrated.rs` 49KB, `views/integrated.rs` 36KB. 이 3개는 필요할 때만, 그것도 해당 함수·구조체부터 `Grep`으로 찾아 읽을 것. 통째로 읽지 말 것.
- **`infra/*`는 스크립트 “생성기”다.** `openstack.rs` 등을 고치면 실제 컨트롤러/VM에서 실행되는 셸이 바뀐다. 테스트는 `cargo test`의 단위 테스트(스크립트가 유효한 bash인지 검증하는 테스트가 각 파일 하단에 있음)로 먼저 확인할 것.
- **입력 검증이 여러 곳에 흩어져 있다.** VM 이름·이미지·포트 검증은 `infra/docker.rs`·`infra/kubernetes.rs`·`infra/openstack.rs`·`infra/github.rs` 각 파일 안에 있다. 검증 로직을 바꿀 때는 해당 도메인 파일만 볼 것.
- **정적 파일은 `no-cache`다.** `app.rs`의 `revalidate_static`이 `/static/*`에 `Cache-Control: no-cache`를 붙인다. CSS/JS를 고쳤는데 반영이 안 되면 서버 재시작보다 이 미들웨어와 브라우저 캐시를 먼저 의심하지 말 것 — 서버는 이미 매번 재검증하게 되어 있다.
- **`tests/routes.rs`는 “페이지에 script·외부 리소스가 없다”는 제약을 검사한다** (`pages_contain_no_script_and_no_external_resources`). `integrated.html`만 `diagram.js`를 예외로 로드한다. 다른 페이지에 스크립트를 추가하면 테스트가 깨진다.
- **한국어 주석이 많다.** 터미널 인코딩에 따라 깨져 보일 수 있으나 파일 자체는 UTF-8이다. 내용을 확인할 때는 UTF-8로 읽을 것.
- **이 지도는 2026-12-11 기준이다.** 파일을 추가·이동·이름 변경하면 이 파일의 §4·§5도 함께 고칠 것. 지도가 오래되면 없는 파일을 찾다가 헤매는 것보다 지도가 없는 게 낫다.

## 8. 읽지 말 것 (재확인)

- `target/` (4,931개 파일, 빌드 결과물)
- `Cargo.lock`
- `*.woff2`, `static/fonts/` 전체
- 그 외 바이너리·생성물도 코드 작업과 무관하면 읽지 않는다.
