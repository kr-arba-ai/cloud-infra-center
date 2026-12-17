# 클라우드 인프라 구축 센터

OpenStack 위에 VM을 만들고, 그 위에 **Kubernetes · Docker · GitHub CI/CD · HAProxy 부하분산**까지 한 화면에서 구축하는 웹 콘솔입니다.
집에 직접 꾸린 OpenStack 랩을 매번 명령어로 만지다가, 그 과정을 **배우면서 따라 할 수 있는 도구**로 만들어 보자는 데서 시작했습니다.

- 언어와 화면은 전부 한국어
- Rust 실행 파일 하나로 동작 (웹 서버 + 서버 렌더링 화면 + 구성도)
- 인프라를 실제로 바꾸는 기능은 SSH로 컨트롤러에 접속해 수행

## 스크린샷

컨트롤러 없이 Rust 실행 파일만 띄워서 볼 수 있는 학습 화면입니다. 통합 구축 콘솔은 실제 OpenStack 컨트롤러가 있어야 열립니다.

**개요**

<img src="docs/screenshots/overview.png" alt="물리 서버, OpenStack, Kubernetes, Docker로 쌓이는 인프라 계층 구조를 보여 주는 개요 화면" width="900">

**OpenStack 안내**

<img src="docs/screenshots/openstack.png" alt="OpenStack 핵심 서비스 6가지와 API 요청 흐름을 보여 주는 안내 화면" width="900">


## 무엇을 할 수 있나

| 탭 | 내용 |
|---|---|
| **OpenStack** | VM 생성·삭제(공인 IP 연결 포함), 사양(flavor) 관리, 컴퓨트 노드별 CPU·메모리 사용량 |
| **Kubernetes** | VM 위에 kubeadm 클러스터 구축, kube-vip 컨트롤 플레인 VIP, 노드 추가·제거 |
| **Docker** | VM에 Docker 설치, Dockerfile 초안 생성과 이미지 빌드, 컨테이너 실행·관리 |
| **GitHub CI/CD** | 저장소를 읽어 워크플로 초안 생성, 이미지 빌드 목록과 배포 |
| **HAProxy** | HAProxy 2대 + keepalived VIP 이중화, 하위 서버 등록·제외, 상태 확인 |

이 모든 자원을 **구성도 한 장**으로 보여 줍니다. VM, 네트워크, 쿠버네티스·도커·HAProxy 그룹과 그 사이의 연결선이 서버에서 SVG로 그려집니다.

## 기술적으로 신경 쓴 부분

- **구성도 선 경로 계산** — 네트워크 막대에서 그룹 상자로 가는 선이 중간의 다른 상자를 가리지 않도록, 서버(Rust)와 화면(JS)이 같은 규칙으로 경로를 계산합니다. 규칙이 어긋나지 않게 단위 테스트로 고정했습니다.
- **HAProxy 장애 조치 검증** — keepalived(VRRP) VIP로 2대를 묶고, 담당 VM을 실제로 끈 채 1초 간격으로 접속해 끊김이 없는지 확인했습니다(114회 접속, 실패 0). 그 과정에서 VIP가 담당 서버를 못 찾던 문제(헬스체크가 의존하던 `pidof`가 다른 프로그램의 링크라서 항상 실패)를 찾아 고쳤습니다.
- **스크립트 생성과 입력 검증** — 화면 입력은 셸 스크립트에 들어가기 전에 허용 문자만 통과시키고, 이 검증을 통합 테스트로 확인합니다(명령어 삽입 시도 포함).
- **상태 수집** — 컨트롤러와 각 VM에서 한 번에 상태를 읽어 와 VM 역할(k8s, HAProxy, 하위 서버)과 연결 관계를 자동으로 구성합니다.
- **Windows·Linux 모두 실행** — 로컬 스크립트는 Git for Windows의 `bash`를 찾아 실행합니다.
- **테스트** — 단위 테스트 58개와 라우트 통합 테스트 13개.

## 사용 기술

Rust (edition 2024) · axum 0.8 · Askama 0.16(템플릿) · Tokio · tower-http · 서버 렌더링 SVG · 바닐라 JavaScript
인프라: OpenStack(kolla-ansible), Kubernetes(kubeadm, kube-vip), Docker, HAProxy, keepalived, GitHub Actions

## 랩 구성

컨트롤러 1대와 컴퓨트 3대로 이루어진 OpenStack입니다. 컴퓨트 2대는 휴대용 게임기(Steam Deck)에 Ubuntu를 올려 Wi-Fi로 연결했습니다. 한정된 장비에서 실제로 돌려 보는 것이 목표라 Wi-Fi 절전이나 부팅 순서 같은 현실적인 문제를 함께 다뤘습니다.

## 실행

```sh
cargo run --release     # http://127.0.0.1:8090
cargo test
```

Rust만 있으면 학습 페이지(`/`, `/openstack`, `/docker`, `/k8s`)를 볼 수 있습니다.
통합 구축 콘솔(`/integrated`)은 SSH 키로 접속되는 OpenStack 컨트롤러가 필요합니다.

> 통합 구축 콘솔은 **로그인 없이 실제 인프라를 변경**합니다. 그래서 기본 주소는 이 PC에서만 접속되는 `127.0.0.1`이며, 외부에 열려면 인증을 먼저 붙여야 합니다.

### 환경 변수

| 변수 | 기본값 | 의미 |
|---|---|---|
| `CIC_ADDR` | `127.0.0.1:8090` | 서버가 열 주소 |
| `CIC_CONTROLLER_SSH` | `arba@192.168.1.101` | OpenStack 명령을 실행할 컨트롤러 |
| `CIC_OS_PROJECT` | `arba` | 콘솔이 다루는 OpenStack 프로젝트 (이 밖의 자원은 건드리지 않음) |
| `CIC_VM_USER` | `ubuntu` | VM에 접속할 계정 |
| `CIC_STATE_FILE` | `data/console-state.json` | 콘솔 상태 저장 파일 |
| `CIC_STATIC_DIR` | `static` | 정적 파일 위치 |

## 폴더 구조

```
src/
  main.rs, app.rs, config.rs   진입점, 라우터, 설정
  routes/                      HTTP 핸들러 (통합 콘솔, OpenStack, Docker, k8s, HAProxy)
  views/                       화면용 데이터와 구성도 생성
  infra/                       SSH로 실행할 스크립트 생성, 상태 수집
  content/                     학습 페이지의 글, 단계, 용어집
templates/                     Askama 템플릿
static/                        css, js, 글꼴
tests/                         라우트 통합 테스트
source-map.md                  파일별 용도 지도
```

## 보안

토큰, 키, 비밀번호는 화면·로그·저장소에 두지 않습니다. 공개 전에는 저장소에 비밀 값이 없는지 한 번 더 확인하세요.
