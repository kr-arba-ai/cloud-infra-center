//! 구성도(draw.io 스타일) 계산. 실제 클라우드 상태 → 노드·연결선(SVG 좌표).
//!
//! 배치: 왼쪽에 "이 PC → 외부망 → 가상 라우터 → controller → 컴퓨트 노드들" 을 세로로 쌓고,
//! 그 오른쪽에 세로로 선 내부망(arba-net) 막대, 다시 그 오른쪽에 VM 을 역할별 묶음으로 놓는다.
//!   쿠버네티스 묶음: API VIP → 컨트롤 플레인 → 워커 (왼쪽에서 오른쪽으로 흐른다)
//!   Docker 묶음, 일반 VM 묶음: 한 줄로 쌓는다
//! VM 이 실제로 도는 컴퓨트 노드는 VM 카드 오른쪽 위에 적는다(노드가 늘어도 그림이 엉키지 않게).
//! 컨테이너·Pod 는 자신이 설치된 VM 카드 안에 들어가고, VM 을 끌면 함께 움직인다.
//!
//! 연결선은 고정 그림이 아니라 상태에서 추론한다.
//!   이 PC ─ 외부망 ─ 가상 라우터(Floating IP NAT) ─ arba-net ─ 묶음 ─ VM ⊃ 컨테이너/Pod
//!   controller ─ 컴퓨트 노드(RPC), API VIP ─ 컨트롤 플레인 ─ 워커
//! 처음 위치는 여기서 정하고, 브라우저에서는 diagram.js 가 끌어 옮긴 위치를 기억한다.

use std::collections::{HashMap, HashSet};

use crate::infra::{
    console::{CloudState, Pending, ServerInfo, Subject},
    workload::{ContainerInfo, K8sRole, PodInfo, Workload},
};

const MIN_WIDTH: f64 = 900.0;
/// 노드가 아직 없어도, 많아도 구성도 화면의 높이가 같도록 하는 기준 높이(넘치면 비율대로 줄여 맞춘다).

// 왼쪽 세로 줄
const LEFT_X: f64 = 30.0;
const LEFT_W: f64 = 176.0;
const TOP: f64 = 24.0;
/// 멀리 있는 묶음으로 가는 내부망 선이 곧게 지나갈 묶음 위 여백
const OVER_LANE: f64 = 40.0;
const NODE_H: f64 = 72.0;
/// controller·컴퓨트 노드 카드(IP 줄이 하나 더 있다)
const HOST_H: f64 = 92.0;
const STACK_GAP: f64 = 44.0;
// 세로로 선 내부망 막대
const NET_X: f64 = 272.0;
const NET_W: f64 = 34.0;
// 컴퓨트 노드 상자
const AREA_X: f64 = 344.0;
/// 상자 맨 위에서 첫 VM 이 시작하는 곳까지(제목·요약 글줄 + 줄기가 보일 간격)
const BOX_HEADER: f64 = 76.0;
/// 상자 안 왼쪽 줄기가 시작하는 높이(제목·요약 글줄 바로 아래)
const TRUNK_START: f64 = 46.0;
/// 상자 안 왼쪽 위의 "허브" 점(상자 왼쪽 끝에서의 거리). 모든 VM 으로 가는 선이 여기서 갈라진다.
/// 상자에 붙은 고정 점이라 VM 을 좌우로 옮겨도 선은 항상 이 한 점으로 모인다.
const HUB_X: f64 = 16.0;
/// VM 카드 위에서 선이 들어오는 높이(이름 글줄 부근)
const NAME_Y: f64 = 18.0;
const BOX_PAD_L: f64 = 34.0;
/// 상자 오른쪽 여백
const BOX_PAD_R: f64 = 48.0;
const BOX_GAP: f64 = 24.0;
/// 쿠버네티스 묶음 안에서 열(VIP · 컨트롤 플레인 · 워커) 사이 간격: 곡선이 지나갈 자리
const COL_GAP: f64 = 80.0;
/// 쿠버네티스 묶음 안에서 위아래 카드 사이 간격(컨트롤 플레인끼리 잇는 선이 보이도록 조금 넓게)
const K8S_GAP: f64 = 30.0;
/// 묶음 상자 아래 여백
const BOX_PAD_B: f64 = 20.0;
/// 흐름선이 VM 카드로 들어가는 높이(주소 줄 아래)
const FLOW_IN: f64 = 40.0;
const VM_W: f64 = 250.0;
const VM_BASE_H: f64 = 108.0;
const VM_GAP: f64 = 14.0;
/// 구성도를 화면에 그리는 배율(1 단위 = 0.8 px)과 그렸을 때 최대 높이(px)
const DRAW_SCALE: f64 = 0.8;
/// 구성도 틀의 높이(px). 고정이라 노드가 늘어도 아래 화면이 밀리지 않는다.
const FRAME_H: f64 = 720.0;
const CHIP_H: f64 = 26.0;
const CHIP_GAP: f64 = 5.0;

const RED: &str = "#e8484f";
const GREEN: &str = "#16a34a";
const BLUE: &str = "#2563eb";
const PURPLE: &str = "#7c3aed";
const CYAN: &str = "#0891b2";
const PINK: &str = "#db2777";
const GRAY: &str = "#94a3b8";

#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn cx(&self) -> f64 {
        self.x + self.w / 2.0
    }
    fn cy(&self) -> f64 {
        self.y + self.h / 2.0
    }
    fn right(&self) -> f64 {
        self.x + self.w
    }
    fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

pub struct LineView {
    pub text: String,
    pub x: String,
    pub y: String,
    pub css: &'static str,
}

pub struct NodeView {
    /// 화면 요소 id(`n-<id>`)와 위치 기억에 쓰는 안정적인 이름
    pub id: String,
    pub kind: &'static str,
    pub x: String,
    pub y: String,
    pub w: String,
    pub h: String,
    pub lines: Vec<LineView>,
    pub href: Option<String>,
    /// 이 노드를 끌면 같이 움직이는 상위 노드(상자 → VM → 컨테이너·Pod)
    pub parent: String,
    /// 주소의 select 값, 선택할 수 없으면 빈 문자열
    pub select_id: String,
    /// up(동작 중) | down(꺼짐·정지)
    pub state: &'static str,
    pub selected: bool,
    /// 이 PC → 선택한 노드까지의 신호 경로에 있는 노드
    pub onpath: bool,
    pub dim: bool,
    /// VM 의 역할: cp(컨트롤 플레인) | worker | docker | 빈 문자열(일반 VM)
    pub role: &'static str,
    /// 지금 진행 중인 작업의 대상(구성도에서 맥동하며 "작업 중"으로 보인다)
    pub working: bool,
    pub tip: String,
}

pub struct EdgeView {
    pub id: String,
    pub from: String,
    pub to: String,
    /// curve(두 노드 사이) | trunk(상자 왼쪽 줄기에서 VM 으로) | side(오른쪽 여백으로 돌아가는 선)
    pub kind: &'static str,
    /// side 선이 여러 개일 때 서로 겹치지 않게 하는 번호
    pub lane: usize,
    pub path: String,
    pub color: &'static str,
    pub label: String,
    pub label_x: String,
    pub label_y: String,
    /// 양 끝이 모두 살아 있을 때만 신호가 흐른다
    pub anim: bool,
    pub dur: String,
    pub half_dur: String,
    /// 신호 방향: both(양방향) | fwd(from → to) | rev(to → from)
    pub flow: &'static str,
    pub tip: String,
    pub dim: bool,
    /// 선택한 노드까지의 신호 경로 위의 선(더 굵고 빠르게 흐른다)
    pub hot: bool,
}

pub struct Diagram {
    pub width: String,
    pub height: String,
    /// 화면에 그릴 크기(px). 해상도와 상관없이 같은 배율로 그려서 위치가 틀어지지 않게 한다.
    pub px_width: String,
    pub px_height: String,
    /// 컴퓨트 노드 상자(맨 아래 깔리는 컨테이너)
    pub boxes: Vec<NodeView>,
    pub nodes: Vec<NodeView>,
    pub edges: Vec<EdgeView>,
    /// 선택한 노드까지 이 PC에서 거쳐 가는 길(사람이 읽는 이름). 선택이 없으면 비어 있다.
    pub path: Vec<String>,
}

/// 선택된 노드 id: `controller`, `node:<이름>`, `vm:<이름>`
pub fn select_id_for_vm(name: &str) -> String {
    format!("vm:{name}")
}

fn f(value: f64) -> String {
    format!("{value:.1}")
}

/// 글자 수 기준으로 줄이고 말줄임표를 붙인다(한글·영문 모두 글자 단위).
fn shorten(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let kept: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{kept}…")
}

fn percent(used: u64, total: u64) -> String {
    if total == 0 {
        "-".to_string()
    } else {
        format!("{}%", used * 100 / total)
    }
}

/// 두 노드를 잇는 선의 경로와 라벨 위치. diagram.js 의 route() 와 같은 규칙이다.
fn route(
    a: &Rect,
    b: &Rect,
    kind: &str,
    lane: usize,
    others: &[Rect],
) -> (String, f64, f64) {
    // trunk: 상자(a) 왼쪽 위 허브 점에서 시작해, 아래로 내려가다 VM(b)의 왼쪽 위 모서리로 꺾여 들어간다
    if kind == "trunk" {
        let (sx, sy) = (a.x + HUB_X, a.y + TRUNK_START);
        let (ex, ey) = (b.x, b.y + NAME_Y); // VM 카드 왼쪽 위, 이름 글줄 부근
        return (
            format!("M{} {} V{} H{}", f(sx), f(sy), f(ey), f(ex)),
            sx,
            ey,
        );
    }
    // head: 내부망 막대(a)에서 가로로 뻗어 상자(b)의 이름 줄 왼쪽으로 들어간다.
    // 사이에 다른 상자(others)가 있으면 처음부터 그 상자보다 한 칸 위(또는 아래) 높이로 뻗고, 지난 뒤 꺾어 들어간다.
    if kind == "head" {
        let ey = b.y + 21.0 + lane as f64 * 16.0;
        let (low, high) = (a.y + 10.0, a.bottom() - 10.0);
        let turn = b.x - 12.0;
        let blocker = |y: f64| {
            others.iter().find(|o| {
                o.x < turn && o.right() > a.right() && y > o.y - 8.0 && y < o.bottom() + 8.0
            })
        };
        let Some(first) = blocker(ey) else {
            let sy = ey.clamp(low, high);
            if (sy - ey).abs() < 0.5 {
                return (
                    format!("M{} {} H{}", f(a.right()), f(ey), f(b.x)),
                    (a.right() + b.x) / 2.0,
                    ey,
                );
            }
            let turn = a.right() + 40.0;
            return (
                format!(
                    "M{} {} H{} V{} H{}",
                    f(a.right()),
                    f(sy),
                    f(turn),
                    f(ey),
                    f(b.x)
                ),
                turn,
                (sy + ey) / 2.0,
            );
        };
        // 가려진 상자의 가운데보다 위로 들어갈 선은 위로, 아니면 아래로 지나간다
        let clear = |above: bool| {
            let mut found = Some(first);
            let mut level = ey;
            while let Some(o) = found {
                level = if above {
                    o.y - 20.0
                } else {
                    o.bottom() + 20.0
                };
                found = blocker(level);
            }
            level
        };
        let above = ey <= first.y + first.h / 2.0;
        let mut level = clear(above);
        if level < low || level > high {
            level = clear(!above);
        }
        let sy = level.clamp(low, high);
        let lead = if (sy - level).abs() < 0.5 {
            String::new()
        } else {
            format!(" H{} V{}", f(a.right() + 14.0), f(level))
        };
        return (
            format!(
                "M{} {}{lead} H{} V{} H{}",
                f(a.right()),
                f(sy),
                f(turn),
                f(ey),
                f(b.x)
            ),
            (a.right() + turn) / 2.0,
            level,
        );
    }
    // flow(API VIP → 컨트롤 플레인 → 워커): 왼쪽 카드의 오른쪽 가운데에서 나가 부드러운 곡선으로 오른쪽 카드의 왼쪽(주소 줄 아래)에 들어간다.
    if kind == "flow" {
        let (sx, sy) = (a.right(), a.cy());
        let (ex, ey) = (b.x, b.y + FLOW_IN.min(b.h / 2.0));
        let mx = (sx + ex) / 2.0;
        return (
            format!(
                "M{} {} C{} {} {} {} {} {}",
                f(sx),
                f(sy),
                f(mx),
                f(sy),
                f(mx),
                f(ey),
                f(ex),
                f(ey)
            ),
            mx,
            (sy + ey) / 2.0,
        );
    }
    // rpc(controller → 컴퓨트 노드): 세로 줄 왼쪽 여백으로 둥글게 돌아 내려간다(사이의 카드를 가로지르지 않는다). 먼 노드일수록 조금 더 바깥.
    if kind == "rpc" {
        let cx = a.x - 24.0 - lane as f64 * 12.0;
        let (sy, ey) = (a.cy(), b.cy());
        return (
            format!(
                "M{} {} C{} {} {} {} {} {}",
                f(a.x),
                f(sy),
                f(cx),
                f(sy),
                f(cx),
                f(ey),
                f(b.x),
                f(ey)
            ),
            cx,
            (sy + ey) / 2.0,
        );
    }
    let vertical = b.y >= a.bottom() || a.y >= b.bottom();
    if vertical {
        let sx = b.cx().clamp(a.x + 10.0, a.right() - 10.0);
        let ex = a.cx().clamp(b.x + 10.0, b.right() - 10.0);
        let (sy, ey) = if b.y >= a.bottom() {
            (a.bottom(), b.y)
        } else {
            (a.y, b.bottom())
        };
        let my = (sy + ey) / 2.0;
        (
            format!(
                "M{} {} C{} {} {} {} {} {}",
                f(sx),
                f(sy),
                f(sx),
                f(my),
                f(ex),
                f(my),
                f(ex),
                f(ey)
            ),
            (sx + ex) / 2.0,
            my,
        )
    } else {
        let (sx, ex) = if b.x >= a.right() {
            (a.right(), b.x)
        } else if a.x >= b.right() {
            (a.x, b.right())
        } else {
            (a.cx(), b.cx())
        };
        // 세로로 겹치는 구간의 가운데로 맞추면 곧은 가로선이 된다(없으면 각자의 가운데).
        let (low, high) = (a.y.max(b.y) + 10.0, a.bottom().min(b.bottom()) - 10.0);
        let (sy, ey) = if low <= high {
            ((low + high) / 2.0, (low + high) / 2.0)
        } else {
            (a.cy(), b.cy())
        };
        let mx = (sx + ex) / 2.0;
        (
            format!(
                "M{} {} C{} {} {} {} {} {}",
                f(sx),
                f(sy),
                f(mx),
                f(sy),
                f(mx),
                f(ey),
                f(ex),
                f(ey)
            ),
            mx,
            (sy + ey) / 2.0,
        )
    }
}

struct EdgeSpec {
    from: String,
    to: String,
    kind: &'static str,
    lane: usize,
    color: &'static str,
    label: String,
    tip: String,
}

struct Builder {
    /// 자식 노드 → 신호가 들어오는 부모 노드 (이 PC까지 거슬러 올라가 경로를 만든다)
    uplink: HashMap<String, String>,
    names: HashMap<String, String>,
    nodes: Vec<NodeView>,
    boxes: Vec<NodeView>,
    rects: HashMap<String, Rect>,
    specs: Vec<EdgeSpec>,
}

struct NodeSpec<'a> {
    id: &'a str,
    kind: &'static str,
    rect: Rect,
    lines: &'a [(&'static str, String)],
    state: &'static str,
    select_id: String,
    parent: &'a str,
    tip: String,
}

impl Builder {
    fn node(&mut self, spec: NodeSpec) {
        let NodeSpec {
            id,
            kind,
            rect,
            lines,
            state,
            select_id,
            parent,
            tip,
        } = spec;
        self.rects.insert(id.to_string(), rect);
        if let Some((_, text)) = lines.first() {
            self.names.insert(id.to_string(), text.clone());
        }
        let lines = lines
            .iter()
            .enumerate()
            .map(|(index, (css, text))| {
                let (x, y) = match kind {
                    // 세로 막대: 글자를 눕혀서(-90°) 막대 가운데에 놓는다. x 는 눕힌 뒤의 좌표.
                    "net" => (-rect.h / 2.0, 22.0),
                    "box" => (16.0, 21.0 + index as f64 * 14.0),
                    "container" | "pod" => (10.0, 17.0),
                    "vm" => (12.0, 22.0 + index as f64 * 20.0),
                    _ => (12.0, 24.0 + index as f64 * 20.0),
                };
                LineView {
                    text: text.clone(),
                    x: f(x),
                    y: f(y),
                    css,
                }
            })
            .collect();
        let view = NodeView {
            role: "",
            id: id.to_string(),
            kind,
            x: f(rect.x),
            y: f(rect.y),
            w: f(rect.w),
            h: f(rect.h),
            lines,
            href: None,
            parent: parent.to_string(),
            select_id,
            state,
            selected: false,
            onpath: false,
            dim: false,
            working: false,
            tip,
        };
        if kind == "box" {
            self.boxes.push(view);
        } else {
            self.nodes.push(view);
        }
    }

    /// 신호가 `from` 에서 `to` 로 들어가는 연결(경로 추적 대상)
    fn link(
        &mut self,
        from: &str,
        to: &str,
        kind: &'static str,
        color: &'static str,
        label: &str,
        tip: String,
    ) {
        self.uplink.insert(to.to_string(), from.to_string());
        self.edge(from, to, kind, 0, color, label, tip);
    }

    /// 선은 긋지 않고 "안에 들어 있다"는 관계만 신호 경로에 넣는다(컨테이너·Pod ⊂ VM).
    fn contain(&mut self, outer: &str, inner: &str) {
        self.uplink.insert(inner.to_string(), outer.to_string());
    }

    #[allow(clippy::too_many_arguments)]
    fn edge(
        &mut self,
        from: &str,
        to: &str,
        kind: &'static str,
        lane: usize,
        color: &'static str,
        label: &str,
        tip: String,
    ) {
        self.specs.push(EdgeSpec {
            from: from.to_string(),
            to: to.to_string(),
            kind,
            lane,
            color,
            label: label.to_string(),
            tip,
        });
    }

    fn alive(&self, id: &str) -> bool {
        self.nodes
            .iter()
            .chain(self.boxes.iter())
            .find(|n| n.id == id)
            .is_some_and(|n| n.state == "up")
    }
}

/// VM 카드 상태 줄 뒤에 붙는 표시: 쿠버네티스 역할과 Docker 설치 여부.
fn k8s_tag(work: Option<&Workload>) -> String {
    if work.is_some_and(|w| w.lb.is_some()) {
        return " · ⚖ HAProxy".to_string();
    }
    let docker = work.is_some_and(|w| w.docker);
    match work.and_then(|w| w.k8s) {
        Some(K8sRole::Master) => format!(" · ☸ control-plane{}", if docker { " · 🐳" } else { "" }),
        Some(K8sRole::Worker) => format!(" · ☸ worker{}", if docker { " · 🐳" } else { "" }),
        None if docker => " · 🐳 docker".to_string(),
        None => String::new(),
    }
}

/// 한 VM 안에 들어갈 칩(컨테이너·Pod) 목록.
struct Chip {
    id: String,
    kind: &'static str,
    text: String,
    up: bool,
    select_id: String,
    tip: String,
}

fn chips_for(server: &ServerInfo, work: Option<&Workload>, master: Option<&Workload>) -> Vec<Chip> {
    let mut chips = Vec::new();
    if let Some(w) = work {
        for c in &w.containers {
            let port = c.host_port.map(|p| format!(" :{p}")).unwrap_or_default();
            chips.push(Chip {
                id: format!("ct-{}-{}", server.name, c.name),
                kind: "container",
                // 칩은 좁다: 올라간 이미지(경로 뒤쪽)와 포트만 보이고, 컨테이너 이름은 마우스를 올리면 나온다
                text: format!(
                    "🐳 {}{}",
                    c.image.rsplit('/').next().unwrap_or(&c.image),
                    port
                ),
                up: c.running,
                select_id: format!("ct:{}/{}", server.name, c.name),
                tip: format!("컨테이너 {} ({}) — {}", c.name, c.image, c.status),
            });
        }
    }
    if let Some(m) = master {
        for pod in m
            .pods
            .iter()
            .filter(|p| p.namespace == "default" && p.node == server.name)
        {
            // 카드 안에는 "어떤 이미지가 떠 있는지"가 먼저 보이게 한다(레지스트리·소유자 경로는 뺀다). 전체 이름은 마우스를 올리면 보인다.
            let what = if pod.image.is_empty() {
                pod.phase.clone()
            } else {
                pod.image
                    .rsplit('/')
                    .next()
                    .unwrap_or(&pod.image)
                    .to_string()
            };
            let suffix = pod.name.rsplit('-').next().unwrap_or(&pod.name);
            chips.push(Chip {
                id: format!("pod-{}", pod.name),
                kind: "pod",
                text: format!("☸ {what} · {suffix}"),
                up: pod.phase == "Running",
                select_id: format!("pod:{}", pod.name),
                tip: format!(
                    "Pod {} — {} · 이미지 {} ({} 노드)",
                    pod.name, pod.phase, pod.image, pod.node
                ),
            });
        }
    }
    chips
}

/// 진행 중인 작업의 대상을 반영한다: 아직 없는 VM·컨테이너·Pod 는 "흐린 자리표시"로 미리 넣고,
/// 이미 있는 것은 그대로 둔 채 표시(id → 카드에 보일 말)만 돌려준다.
pub fn with_pending(
    cloud: &CloudState,
    pending: &[Pending],
) -> (CloudState, Vec<(String, String)>) {
    let mut state = cloud.clone();
    let mut marks = Vec::new();
    for p in pending {
        let label = p.label.clone();
        match &p.subject {
            Subject::NewVm(name) => {
                if !state.servers.iter().any(|s| &s.name == name) {
                    let host = state
                        .servers
                        .first()
                        .map(|s| s.host.clone())
                        .or_else(|| state.computes.first().map(|c| c.name.clone()))
                        .unwrap_or_default();
                    state.servers.push(ServerInfo {
                        name: name.clone(),
                        status: label.clone(),
                        host,
                        ..Default::default()
                    });
                }
                marks.push((format!("vm-{name}"), label));
            }
            Subject::Vm(name) => marks.push((format!("vm-{name}"), label)),
            Subject::NewContainer { vm, name, image } => {
                let work = state.workloads.entry(vm.clone()).or_default();
                if !work.containers.iter().any(|c| &c.name == name) {
                    work.containers.push(ContainerInfo {
                        name: name.clone(),
                        image: image.clone(),
                        status: label.clone(),
                        host_port: None,
                        running: false,
                    });
                }
                marks.push((format!("ct-{vm}-{name}"), label));
            }
            Subject::Container { vm, name } => marks.push((format!("ct-{vm}-{name}"), label)),
            Subject::NewPod { node, name, image } => {
                let master = state
                    .workloads
                    .values_mut()
                    .find(|w| w.k8s == Some(K8sRole::Master));
                if let Some(master) = master {
                    if !master.pods.iter().any(|p| &p.name == name) {
                        master.pods.push(PodInfo {
                            namespace: "default".into(),
                            name: name.clone(),
                            phase: label.clone(),
                            node: node.clone(),
                            image: image.clone(),
                        });
                    }
                    marks.push((format!("pod-{name}"), label));
                }
            }
            Subject::Pod(name) => marks.push((format!("pod-{name}"), label)),
        }
    }
    (state, marks)
}

impl Diagram {
    /// controller 카드의 이름 아래에 접속 주소를 적는다. `ssh` 는 "계정@주소" 꼴이어도 된다.
    pub fn set_controller_address(&mut self, ssh: &str) {
        let host = ssh.rsplit('@').next().unwrap_or(ssh);
        if host.is_empty() {
            return;
        }
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == "controller") {
            for line in node.lines.iter_mut().skip(1) {
                let y: f64 = line.y.parse().unwrap_or_default();
                line.y = f(y + 20.0);
            }
            node.lines.insert(
                1,
                LineView {
                    text: host.to_string(),
                    x: f(12.0),
                    y: f(44.0),
                    css: "ip",
                },
            );
        }
    }

    /// `with_pending` 이 돌려준 표시를 노드에 붙인다: 흐리게 물결치고, 상태 글줄이 "생성 중…" 같은 말로 바뀐다.
    pub fn mark_pending(&mut self, marks: &[(String, String)]) {
        for (id, label) in marks {
            for node in self.nodes.iter_mut().filter(|n| &n.id == id) {
                node.working = true;
                let line = match node.kind {
                    "vm" => node.lines.iter_mut().find(|l| l.css == "st"),
                    _ => node.lines.first_mut(),
                };
                if let Some(line) = line {
                    line.text = if node.kind == "vm" {
                        format!("● {label}")
                    } else if node.kind == "pod" {
                        // 칩은 좁다: 이름 대신 상태만 짧게 보인다
                        format!("☸ {label}")
                    } else {
                        format!("{} · {label}", line.text)
                    };
                }
            }
        }
    }
}

/// `link(id)` 는 노드를 선택하는 주소를 만들어 준다(이미 선택돼 있으면 선택 해제 주소).
pub fn build(
    state: &CloudState,
    selected: Option<&str>,
    link: &dyn Fn(Option<&str>) -> String,
) -> Diagram {
    let mut b = Builder {
        uplink: HashMap::new(),
        names: HashMap::new(),
        nodes: Vec::new(),
        boxes: Vec::new(),
        rects: HashMap::new(),
        specs: Vec::new(),
    };
    let r = |x: f64, y: f64, w: f64, h: f64| Rect { x, y, w, h };
    let stack_y = |index: usize| TOP + index as f64 * (NODE_H + STACK_GAP);

    // ── 왼쪽 세로 줄: 이 PC · 외부망 · 가상 라우터 · controller
    let fixed = |id: &'static str,
                 kind: &'static str,
                 index: usize,
                 lines: [(&'static str, &str); 3],
                 tip: &str,
                 select: &str| NodeSpecOwned {
        id,
        kind,
        rect: r(LEFT_X, stack_y(index), LEFT_W, NODE_H),
        lines: lines
            .iter()
            .map(|(css, text)| (*css, text.to_string()))
            .collect(),
        select: select.to_string(),
        tip: tip.to_string(),
    };
    for spec in [
        fixed(
            "pc",
            "pc",
            0,
            [
                ("t", "💻 이 PC"),
                ("s", "통합 구축 콘솔"),
                ("s", "SSH · 웹 접속"),
            ],
            "이 콘솔이 실행되는 PC. SSH로 컨트롤러와 VM에 접속한다.",
            "",
        ),
        fixed(
            "ext",
            "ext",
            1,
            [
                ("t", "🌐 외부망 arba-ext"),
                ("s", "192.168.1.0/24"),
                ("s", "Floating IP 대역"),
            ],
            "공유기와 같은 대역. Floating IP가 여기서 VM으로 연결된다.",
            "",
        ),
        fixed(
            "router",
            "router",
            2,
            [
                ("t", "🔀 가상 라우터"),
                ("s", "Floating IP NAT"),
                ("s", "arba-net ↔ 외부망"),
            ],
            "Neutron 가상 라우터. 외부 주소(Floating IP)를 VM 내부 주소로 바꿔 준다.",
            "",
        ),
        fixed(
            "controller",
            "controller",
            3,
            [
                ("t", "🧠 controller"),
                ("s", "Keystone · Nova · Neutron"),
                ("s", "Glance · Horizon"),
            ],
            "OpenStack 컨트롤러. 클릭하면 상세",
            "controller",
        ),
    ] {
        b.node(NodeSpec {
            id: spec.id,
            kind: spec.kind,
            rect: if spec.id == "controller" {
                Rect {
                    h: HOST_H,
                    ..spec.rect
                }
            } else {
                spec.rect
            },
            lines: &spec.lines,
            state: "up",
            select_id: spec.select,
            parent: "",
            tip: spec.tip,
        });
    }
    // ── 컴퓨트 노드: controller 아래에 카드로 쌓는다. VM 이 어느 노드에서 도는지는 VM 카드에 적는다.
    let mut vm_count: HashMap<&str, usize> = HashMap::new();
    for s in &state.servers {
        *vm_count.entry(s.host.as_str()).or_default() += 1;
    }
    for (index, c) in state.computes.iter().enumerate() {
        let id = format!("cn-{}", c.name);
        let mut lines = vec![
            (
                "t",
                format!("🖥 {}{}", c.name, if c.up { "" } else { " (down)" }),
            ),
            (
                "s",
                format!(
                    "VM {} · vCPU {}/{}",
                    vm_count.get(c.name.as_str()).copied().unwrap_or(0),
                    c.vcpus_used,
                    c.vcpus
                ),
            ),
            (
                "s",
                format!(
                    "RAM {}{}",
                    percent(c.memory_mb_used, c.memory_mb),
                    state
                        .effective_vcpus(&c.name)
                        .map(|v| format!(" · 상한 환산 {v:.1}"))
                        .unwrap_or_default()
                ),
            ),
        ];
        if !c.ip.is_empty() {
            lines.insert(1, ("ip", c.ip.clone()));
        }
        b.node(NodeSpec {
            id: &id,
            kind: "compute",
            rect: r(LEFT_X, stack_y(4 + index), LEFT_W, HOST_H),
            lines: &lines,
            state: if c.up { "up" } else { "down" },
            select_id: format!("node:{}", c.name),
            parent: "",
            tip: "컴퓨트 노드(KVM) — VM 이 실제로 도는 서버. 클릭하면 이 노드의 VM 이 강조됩니다"
                .into(),
        });
        b.edge(
            "controller",
            &id,
            "rpc",
            index,
            RED,
            "",
            format!("controller → {} 관리 통신(Nova · Neutron)", c.name),
        );
    }
    let left_bottom = stack_y(3 + state.computes.len()) + HOST_H;

    // ── VM 을 역할별 묶음에 놓는다: 쿠버네티스(VIP → CP → 워커), Docker, 일반 VM
    let vip = state.workloads.values().find_map(|w| w.vip.clone());
    let vip_holder = state
        .workloads
        .iter()
        .filter(|(_, w)| w.vip_held)
        .map(|(n, _)| n.clone())
        .min();
    let vip_balanced = state.workloads.values().any(|w| w.vip_balanced);
    let master_work = state
        .workloads
        .values()
        .find(|w| w.k8s == Some(K8sRole::Master));
    let role = |s: &ServerInfo| state.workloads.get(&s.name).and_then(|w| w.k8s);
    let is_docker = |s: &ServerInfo| state.workloads.get(&s.name).is_some_and(|w| w.docker);
    let mut servers: Vec<&ServerInfo> = state.servers.iter().collect();
    servers.sort_by(|a, b| a.name.cmp(&b.name));
    let planes: Vec<&ServerInfo> = servers
        .iter()
        .copied()
        .filter(|s| role(s) == Some(K8sRole::Master))
        .collect();
    let workers: Vec<&ServerInfo> = servers
        .iter()
        .copied()
        .filter(|s| role(s) == Some(K8sRole::Worker))
        .collect();
    // HAProxy 와 그 하위 서버는 부하분산 묶음에 따로 놓는다(쿠버네티스 노드는 제자리에 둔다)
    let lb_of = |name: &str| state.workloads.get(name).and_then(|w| w.lb.as_ref());
    let balancers: Vec<&ServerInfo> = servers
        .iter()
        .copied()
        .filter(|s| role(s).is_none() && lb_of(&s.name).is_some())
        .collect();
    let lb_vip = balancers
        .iter()
        .find_map(|s| lb_of(&s.name).and_then(|l| l.vip.clone()));
    // 요청을 나눠 주는 쪽: VIP 를 가진 HAProxy(없으면 이름순 첫 번째)
    let active_lb: Option<&ServerInfo> = balancers
        .iter()
        .copied()
        .find(|s| lb_of(&s.name).is_some_and(|l| l.held))
        .or_else(|| balancers.first().copied());
    let registered = |s: &ServerInfo| {
        balancers
            .iter()
            .filter_map(|l| lb_of(&l.name))
            .flat_map(|l| l.backends.iter())
            .any(|b| b.address == s.private_ip)
    };
    let members: Vec<&ServerInfo> = servers
        .iter()
        .copied()
        .filter(|s| role(s).is_none() && lb_of(&s.name).is_none() && registered(s))
        .collect();
    let grouped = |s: &ServerInfo| {
        lb_of(&s.name).is_some() || members.iter().any(|m| m.name == s.name)
    };
    let dockers: Vec<&ServerInfo> = servers
        .iter()
        .copied()
        .filter(|s| role(s).is_none() && !grouped(s) && is_docker(s))
        .collect();
    let plains: Vec<&ServerInfo> = servers
        .iter()
        .copied()
        .filter(|s| role(s).is_none() && !grouped(s) && !is_docker(s))
        .collect();
    let chips: HashMap<String, Vec<Chip>> = servers
        .iter()
        .map(|s| {
            (
                s.name.clone(),
                chips_for(s, state.workloads.get(&s.name), master_work),
            )
        })
        .collect();
    let height_of = |s: &ServerInfo| {
        let n = chips.get(&s.name).map_or(0, |c| c.len());
        if n == 0 {
            VM_BASE_H
        } else {
            VM_BASE_H + 6.0 + n as f64 * (CHIP_H + CHIP_GAP)
        }
    };
    // 한 열로 쌓고 맨 아래 끝을 돌려준다
    let mut spots: HashMap<String, (Rect, &'static str)> = HashMap::new();
    let mut stack = |list: &[&ServerInfo], x: f64, top: f64, gap: f64, group: &'static str| {
        let mut y = top;
        for s in list {
            let h = height_of(s);
            spots.insert(s.name.clone(), (r(x, y, VM_W, h), group));
            y += h + gap;
        }
        (y - gap).max(top)
    };

    struct Group {
        id: &'static str,
        rect: Rect,
        title: String,
        sub: String,
    }
    let mut groups: Vec<Group> = Vec::new();
    // 멀리 놓이는 Docker 묶음이 있으면 묶음 전체를 내려, 그 위로 선이 곧게 지나가게 한다
    let area_top = if dockers.is_empty() {
        TOP
    } else {
        TOP + OVER_LANE
    };
    let inner = area_top + BOX_HEADER;
    let single_w = BOX_PAD_L + VM_W + BOX_PAD_R;
    let mut column_y = area_top; // 왼쪽 묶음 열(쿠버네티스 아래에 일반 VM)
    let mut column_right = AREA_X + single_w;
    let show_vip = vip.is_some() && !planes.is_empty();
    let mut vip_rect: Option<Rect> = None;
    if !planes.is_empty() || !workers.is_empty() {
        let mut x = AREA_X + BOX_PAD_L;
        let vip_x = x;
        if show_vip {
            x += VM_W + COL_GAP;
        }
        let cp_bottom = stack(&planes, x, inner, K8S_GAP, "grp-k8s");
        if !planes.is_empty() {
            x += VM_W + COL_GAP;
        }
        let worker_bottom = stack(&workers, x, inner, K8S_GAP, "grp-k8s");
        if !workers.is_empty() {
            x += VM_W + COL_GAP;
        }
        let right = x - COL_GAP + BOX_PAD_R;
        let mut bottom = cp_bottom.max(worker_bottom).max(inner + VM_BASE_H);
        if show_vip {
            let height = NODE_H
                + if vip.as_deref().and_then(|v| state.floating_of(v)).is_some() {
                    20.0
                } else {
                    0.0
                };
            // 컨트롤 플레인 묶음의 세로 가운데
            let y = ((inner + cp_bottom - height) / 2.0).max(inner);
            bottom = bottom.max(y + height);
            vip_rect = Some(r(vip_x, y, VM_W, height));
        }
        let mut sub = format!("컨트롤 플레인 {} · 워커 {}", planes.len(), workers.len());
        if let Some(address) = &vip {
            sub.push_str(&format!(" · API VIP {address}"));
        }
        groups.push(Group {
            id: "grp-k8s",
            rect: r(AREA_X, area_top, right - AREA_X, bottom + BOX_PAD_B - area_top),
            title: "☸ Kubernetes 클러스터".into(),
            sub,
        });
        column_y = bottom + BOX_PAD_B + BOX_GAP;
        column_right = right;
    }
    let mut lb_vip_rect: Option<Rect> = None;
    if !balancers.is_empty() {
        let top = column_y;
        let inner = top + BOX_HEADER;
        let mut x = AREA_X + BOX_PAD_L;
        let vip_x = x;
        if lb_vip.is_some() {
            x += VM_W + COL_GAP;
        }
        let lb_bottom = stack(&balancers, x, inner, K8S_GAP, "grp-lb");
        x += VM_W + COL_GAP;
        let member_bottom = stack(&members, x, inner, VM_GAP, "grp-lb");
        if !members.is_empty() {
            x += VM_W + COL_GAP;
        }
        let right = x - COL_GAP + BOX_PAD_R;
        let mut bottom = lb_bottom.max(member_bottom).max(inner + VM_BASE_H);
        if let Some(address) = &lb_vip {
            let height = NODE_H
                + if state.floating_of(address).is_some() {
                    20.0
                } else {
                    0.0
                };
            let y = ((inner + lb_bottom - height) / 2.0).max(inner);
            bottom = bottom.max(y + height);
            lb_vip_rect = Some(r(vip_x, y, VM_W, height));
        }
        let mut sub = format!("HAProxy {} · 하위 서버 {}", balancers.len(), members.len());
        if let Some(address) = &lb_vip {
            sub.push_str(&format!(" · VIP {address}"));
        }
        groups.push(Group {
            id: "grp-lb",
            rect: r(AREA_X, top, right - AREA_X, bottom + BOX_PAD_B - top),
            title: "⚖ HAProxy 부하분산".into(),
            sub,
        });
        column_y = bottom + BOX_PAD_B + BOX_GAP;
        column_right = column_right.max(right);
    }
    if !plains.is_empty() || servers.is_empty() {
        let top = column_y;
        let bottom = stack(
            &plains,
            AREA_X + BOX_PAD_L,
            top + BOX_HEADER,
            VM_GAP,
            "grp-vm",
        )
        .max(top + BOX_HEADER + VM_BASE_H);
        groups.push(Group {
            id: "grp-vm",
            rect: r(AREA_X, top, single_w, bottom + BOX_PAD_B - top),
            title: "🖥 일반 VM".into(),
            sub: if state.computes.is_empty() {
                "상태를 읽는 중".into()
            } else if plains.is_empty() {
                "VM 없음".into()
            } else {
                format!("VM {}", plains.len())
            },
        });
        column_right = column_right.max(AREA_X + single_w);
    }
    if !dockers.is_empty() {
        let x = column_right + BOX_GAP;
        let bottom = stack(&dockers, x + BOX_PAD_L, inner, VM_GAP, "grp-docker");
        let containers: usize = dockers
            .iter()
            .filter_map(|s| state.workloads.get(&s.name))
            .map(|w| w.containers.len())
            .sum();
        groups.push(Group {
            id: "grp-docker",
            rect: r(x, area_top, single_w, bottom + BOX_PAD_B - area_top),
            title: "🐳 Docker".into(),
            sub: format!("VM {} · 컨테이너 {containers}", dockers.len()),
        });
    }
    drop(stack);
    let bottom = groups
        .iter()
        .map(|g| g.rect.bottom())
        .fold(left_bottom, f64::max);
    let needed_width = groups.iter().map(|g| g.rect.right()).fold(0.0, f64::max) + 40.0;

    // 세로로 선 내부망 막대
    b.node(NodeSpec {
        id: "net",
        kind: "net",
        rect: r(NET_X, TOP, NET_W, bottom - TOP),
        lines: &[(
            "t",
            "arba-net · 10.10.0.0/24 — VM 내부 네트워크".to_string(),
        )],
        state: "up",
        select_id: String::new(),
        parent: "",
        tip: "VM이 붙는 프로젝트 내부망".into(),
    });

    b.link(
        "pc",
        "ext",
        "curve",
        BLUE,
        "SSH · HTTP",
        "이 PC에서 외부망으로 나가는 접속".into(),
    );
    b.link(
        "ext",
        "router",
        "curve",
        BLUE,
        "Floating IP",
        "외부 주소가 가상 라우터에서 NAT된다".into(),
    );
    b.link(
        "router",
        "net",
        "curve",
        GREEN,
        "",
        "라우터가 arba-net의 게이트웨이 역할을 한다".into(),
    );
    b.edge(
        "controller",
        "router",
        "curve",
        0,
        RED,
        "",
        "컨트롤러의 Neutron이 라우터를 관리한다".into(),
    );

    for g in &groups {
        b.node(NodeSpec {
            id: g.id,
            kind: "box",
            rect: g.rect,
            lines: &[("t", g.title.clone()), ("s", g.sub.clone())],
            state: "up",
            select_id: String::new(),
            parent: "",
            tip: "역할별 묶음 — 끌면 안의 VM·컨테이너가 함께 움직입니다".into(),
        });
        b.link(
            "net",
            g.id,
            "head",
            GREEN,
            "",
            "arba-net 에 붙은 VM 묶음".into(),
        );
    }

    // API VIP 카드: 워커와 kubectl 이 접속하는 주소. 지금 담당하는 CP 가 없으면 멈춘 것으로 그린다.
    if let (Some(address), Some(rect)) = (&vip, vip_rect) {
        let holder_up = vip_holder
            .as_ref()
            .is_some_and(|h| planes.iter().any(|p| &p.name == h && p.status == "ACTIVE"));
        let who = match &vip_holder {
            Some(h) => format!(
                "담당 {h} · {}",
                if vip_balanced {
                    "분산"
                } else {
                    "대기 방식"
                }
            ),
            None => "담당하는 CP 없음".to_string(),
        };
        let mut lines = vec![
            ("t", "⚖ API VIP (kube-vip)".to_string()),
            ("ip", format!("{address}:6443")),
            ("s", who),
        ];
        let external = state.floating_of(address);
        if let Some(external) = &external {
            lines.push(("fip", format!("🌐 {external}")));
        }
        b.node(NodeSpec {
            id: "vip",
            kind: "vip",
            rect,
            lines: &lines,
            state: if holder_up { "up" } else { "down" },
            select_id: String::new(),
            parent: "grp-k8s",
            tip: "워커와 kubectl 이 접속하는 가상 IP. 담당 CP 가 죽으면 다른 CP 로 옮겨간다".into(),
        });
        b.link(
            "grp-k8s",
            "vip",
            "trunk",
            if external.is_some() { BLUE } else { GREEN },
            "",
            format!("API VIP {address} — 쿠버네티스 클러스터의 접속 주소"),
        );
    }
    // 부하분산 VIP 카드(2대 구성): 담당 HAProxy 가 없으면 멈춘 것으로 그린다
    if let (Some(address), Some(rect)) = (&lb_vip, lb_vip_rect) {
        let holder = balancers
            .iter()
            .find(|s| lb_of(&s.name).is_some_and(|l| l.held));
        let up = holder.is_some_and(|s| {
            s.status == "ACTIVE" && lb_of(&s.name).is_some_and(|l| l.active)
        });
        let port = active_lb
            .and_then(|s| lb_of(&s.name))
            .map_or(80, |l| l.port);
        let mut lines = vec![
            ("t", "⚖ VIP (keepalived)".to_string()),
            ("ip", format!("{address}:{port}")),
            (
                "s",
                match holder {
                    Some(h) => format!("담당 {}", h.name),
                    None => "담당하는 HAProxy 없음".to_string(),
                },
            ),
        ];
        let external = state.floating_of(address);
        if let Some(external) = &external {
            lines.push(("fip", format!("🌐 {external}")));
        }
        b.node(NodeSpec {
            id: "lbvip",
            kind: "vip",
            rect,
            lines: &lines,
            state: if up { "up" } else { "down" },
            select_id: String::new(),
            parent: "grp-lb",
            tip: "접속이 들어오는 가상 IP. 담당 HAProxy 가 죽으면 다른 서버로 옮겨간다".into(),
        });
        b.link(
            "grp-lb",
            "lbvip",
            "trunk",
            if external.is_some() { BLUE } else { GREEN },
            "",
            format!("부하분산 VIP {address}"),
        );
    }
    // 워커가 이어지는 컨트롤 플레인: VIP 를 맡은 CP(없으면 이름순 첫 번째)
    let active_plane = vip_holder
        .clone()
        .filter(|h| planes.iter().any(|p| &p.name == h))
        .or_else(|| planes.first().map(|p| p.name.clone()));

    // VM 이 도는 컴퓨트 노드(카드 id): 컴퓨트 노드를 고르면 그 위의 VM 을 강조한다
    let mut hosted: HashMap<String, String> = HashMap::new();
    for s in &servers {
        let Some((rect, group)) = spots.get(&s.name).copied() else {
            continue;
        };
        let vm_id = format!("vm-{}", s.name);
        let work = state.workloads.get(&s.name);
        let capacity = ((VM_W - 24.0) / 6.4) as usize;
        let up = s.status == "ACTIVE";
        let mut lines: Vec<(&'static str, String)> = vec![
            ("t", shorten(&s.name, capacity.saturating_sub(2))),
            (
                "ip",
                if s.private_ip.is_empty() {
                    "IP 할당 중".into()
                } else {
                    s.private_ip.clone()
                },
            ),
            (
                "d",
                shorten(&format!("{} · {}", s.flavor, s.image), capacity),
            ),
            ("st", format!("● {}{}", s.status, k8s_tag(work))),
        ];
        if let Some(fip) = &s.floating_ip {
            lines.push(("fip", format!("🌐 {fip}")));
        }
        b.node(NodeSpec {
            id: &vm_id,
            kind: "vm",
            rect,
            lines: &lines,
            state: if up { "up" } else { "down" },
            select_id: select_id_for_vm(&s.name),
            parent: group,
            tip: if s.host.is_empty() {
                s.name.clone()
            } else {
                format!("{} — 컴퓨트 노드 {}", s.name, s.host)
            },
        });
        if !s.host.is_empty() {
            // 카드 오른쪽 위(주소 줄)에 소속 컴퓨트 노드
            if let Some(node) = b.nodes.last_mut() {
                node.lines.push(LineView {
                    text: format!("🖥 {}", shorten(&s.host, 18)),
                    x: f(VM_W - 12.0),
                    y: f(42.0),
                    css: "host",
                });
            }
            hosted.insert(vm_id.clone(), format!("cn-{}", s.host));
        }
        let color = if s.floating_ip.is_some() { BLUE } else { GREEN };
        let tip = match &s.floating_ip {
            Some(fip) => format!(
                "{} · 내부 {} · 외부 {fip} (Floating IP)",
                s.name, s.private_ip
            ),
            None => format!("{} · 내부 {}", s.name, s.private_ip),
        };
        let is_balancer = balancers.iter().any(|l| l.name == s.name);
        let is_member = members.iter().any(|m| m.name == s.name);
        match role(s) {
            None if is_balancer && b.rects.contains_key("lbvip") => b.link(
                "lbvip",
                &vm_id,
                "flow",
                PINK,
                "",
                format!("VIP → {}", s.name),
            ),
            // 하위 서버로 가는 선은 담당 HAProxy 가 먼저 놓인 뒤에 긋는다
            None if is_member => {}
            Some(K8sRole::Master) if b.rects.contains_key("vip") => b.link(
                "vip",
                &vm_id,
                "flow",
                CYAN,
                "",
                format!("API VIP → {} API 서버(6443)", s.name),
            ),
            Some(K8sRole::Worker) if active_plane.is_some() => {
                let cp = active_plane.as_deref().unwrap_or_default();
                b.link(
                    &format!("vm-{cp}"),
                    &vm_id,
                    "flow",
                    PURPLE,
                    "",
                    format!("{cp} (control-plane) → {} (worker)", s.name),
                );
            }
            _ => b.link(group, &vm_id, "trunk", color, "", tip),
        }

        // VM 카드 안쪽 아래에 컨테이너·Pod 칩을 쌓는다. 부모가 VM 이라 VM 을 끌면 함께 움직인다.
        let mut y = rect.y + VM_BASE_H + 6.0;
        for chip in chips.get(&s.name).into_iter().flatten() {
            let text = shorten(&chip.text, ((VM_W - 36.0) / 6.2) as usize);
            b.node(NodeSpec {
                id: &chip.id,
                kind: chip.kind,
                rect: r(rect.x + 10.0, y, VM_W - 20.0, CHIP_H),
                lines: &[("c", text)],
                state: if chip.up { "up" } else { "down" },
                select_id: chip.select_id.clone(),
                parent: &vm_id,
                tip: chip.tip.clone(),
            });
            b.contain(&vm_id, &chip.id);
            y += CHIP_H + CHIP_GAP;
        }
    }
    // 담당 HAProxy → 하위 서버. haproxy 가 DOWN 으로 본 서버로 가는 선은 멈춘 것으로 그린다
    let mut down_links: HashSet<String> = HashSet::new();
    if let Some(active) = active_lb {
        let info = lb_of(&active.name);
        for member in &members {
            let found = info.and_then(|l| {
                l.backends
                    .iter()
                    .find(|b| b.address == member.private_ip)
            });
            let vm_id = format!("vm-{}", member.name);
            if !found.is_some_and(|f| f.up) || !info.is_some_and(|l| l.active) {
                down_links.insert(vm_id.clone());
            }
            let port = found.map_or(80, |f| f.port);
            b.link(
                &format!("vm-{}", active.name),
                &vm_id,
                "flow",
                PINK,
                "",
                format!("{} → {}:{port}", active.name, member.name),
            );
        }
    }
    // HAProxy 두 대끼리: keepalived 가 서로 살아 있는지 확인한다
    for pair in balancers.windows(2) {
        b.edge(
            &format!("vm-{}", pair[0].name),
            &format!("vm-{}", pair[1].name),
            "curve",
            0,
            PINK,
            "",
            format!("{} ↔ {} (keepalived 상태 확인)", pair[0].name, pair[1].name),
        );
    }
    // 컨트롤 플레인끼리(etcd·API 서버 피어): 위아래로 쌓인 카드를 짧은 세로선으로 잇는다
    for pair in planes.windows(2) {
        b.edge(
            &format!("vm-{}", pair[0].name),
            &format!("vm-{}", pair[1].name),
            "curve",
            0,
            CYAN,
            "",
            format!(
                "{} ↔ {} (컨트롤 플레인끼리: etcd·API 서버)",
                pair[0].name, pair[1].name
            ),
        );
    }

    // ── 연결선 계산, 선택 강조
    let mut edges: Vec<EdgeView> = Vec::new();
    for (index, spec) in b.specs.iter().enumerate() {
        let (Some(a), Some(c)) = (b.rects.get(&spec.from), b.rects.get(&spec.to)) else {
            continue;
        };
        // 내부망 선이 피해 가야 하는 다른 묶음 상자들
        let others: Vec<Rect> = b
            .boxes
            .iter()
            .filter(|n| n.id != spec.to)
            .filter_map(|n| b.rects.get(&n.id).copied())
            .collect();
        let (path, mx, my) = route(a, c, spec.kind, spec.lane, &others);
        // 분산을 켜지 않았으면 VIP 의 요청은 담당 CP 로만 간다(나머지 CP 는 대기).
        let standby = spec.from == "vip"
            && !vip_balanced
            && spec.color == CYAN
            && vip_holder
                .as_ref()
                .is_some_and(|h| spec.to != format!("vm-{h}"));
        // 대기 중인 HAProxy 로는 VIP 의 요청이 가지 않는다
        let standby = standby
            || (spec.from == "lbvip"
                && active_lb.is_some_and(|a| spec.to != format!("vm-{}", a.name)));
        let broken = spec.color == PINK && down_links.contains(&spec.to) && spec.kind == "flow";
        let alive = b.alive(&spec.from) && b.alive(&spec.to) && !standby && !broken;
        let length = ((c.cx() - a.cx()).powi(2) + (c.cy() - a.cy()).powi(2)).sqrt();
        let dur = (length / 110.0).clamp(1.4, 4.5);
        edges.push(EdgeView {
            id: format!("{index}-{}-{}", spec.from, spec.to),
            from: spec.from.clone(),
            to: spec.to.clone(),
            kind: spec.kind,
            lane: spec.lane,
            path,
            color: if alive || standby { spec.color } else { GRAY },
            label: spec.label.clone(),
            label_x: f(mx),
            label_y: f(my - 5.0),
            anim: alive,
            dur: f(dur),
            half_dur: f(dur / 2.0),
            tip: spec.tip.clone(),
            dim: false,
            hot: false,
            // API 는 워커가 VIP 로 접속하고, VIP 가 CP 로 넘긴다: worker → VIP → CP
            // VIP → 컨트롤 플레인 → 워커 순서로 흐른다
            flow: if spec.kind == "flow" { "fwd" } else { "both" },
        });
    }

    let selected_dom_id = selected.and_then(|sel| {
        b.nodes
            .iter()
            .chain(b.boxes.iter())
            .find(|n| n.select_id == sel)
            .map(|n| n.id.clone())
    });
    let mut path_labels: Vec<String> = Vec::new();
    if let Some(sel) = &selected_dom_id {
        // 이 PC에서 선택한 노드까지 거슬러 올라간 신호 경로
        let mut chain: Vec<String> = vec![sel.clone()];
        while let Some(parent) = b.uplink.get(chain.last().unwrap()) {
            if chain.contains(parent) {
                break;
            }
            chain.push(parent.clone());
        }
        chain.reverse();
        let on_chain: HashSet<&String> = chain.iter().collect();
        let traced = chain.first().is_some_and(|first| first == "pc");
        if traced {
            path_labels = chain
                .iter()
                .map(|id| b.names.get(id).cloned().unwrap_or_default())
                .collect();
        }

        let mut focus: HashSet<String> = chain.iter().cloned().collect();
        for e in &edges {
            if &e.from == sel {
                focus.insert(e.to.clone());
            }
            if &e.to == sel {
                focus.insert(e.from.clone());
            }
        }
        for n in b.nodes.iter().chain(b.boxes.iter()) {
            if n.parent == *sel {
                focus.insert(n.id.clone());
            }
        }
        // 컴퓨트 노드를 고르면 그 위에서 도는 VM 을 함께 보여 준다
        for (vm, host) in &hosted {
            if host == sel {
                focus.insert(vm.clone());
            }
        }
        for n in b.nodes.iter_mut().chain(b.boxes.iter_mut()) {
            n.selected = &n.id == sel;
            n.onpath = traced && on_chain.contains(&n.id);
            n.dim = !focus.contains(&n.id) && !focus.contains(&n.parent);
        }
        for e in edges.iter_mut() {
            let hot = traced
                && on_chain.contains(&e.from)
                && on_chain.contains(&e.to)
                && b.uplink.get(&e.to) == Some(&e.from);
            e.hot = hot && e.anim;
            e.dim = !hot && &e.from != sel && &e.to != sel;
            if e.hot {
                let dur: f64 = e.dur.parse().unwrap_or(2.0) * 0.55;
                e.dur = f(dur);
                e.half_dur = f(dur / 2.0);
            }
        }
    }
    for n in b.nodes.iter_mut().chain(b.boxes.iter_mut()) {
        if !n.select_id.is_empty() {
            n.href = Some(link(Some(&n.select_id)));
        }
    }

    // VM 카드의 역할(구분 색·이름표): 쿠버네티스 컨트롤 플레인 / 워커 / Docker 노드
    for n in b.nodes.iter_mut().filter(|n| n.kind == "vm") {
        let work =
            n.id.strip_prefix("vm-")
                .and_then(|name| state.workloads.get(name));
        let member = n.parent == "grp-lb";
        n.role = match work.and_then(|w| w.k8s) {
            _ if work.is_some_and(|w| w.lb.is_some()) => "lb",
            None if member => "web",
            Some(K8sRole::Master) => "cp",
            Some(K8sRole::Worker) => "worker",
            None if work.is_some_and(|w| w.docker) => "docker",
            None => "",
        };
    }

    // 화면 해상도와 상관없이 늘 같은 배율로 그린다(노드가 아주 많아 너무 길어질 때만 줄인다).
    // 틀도 배율도 고정. 틀 밖으로 나간 노드는 확대·축소와 이동으로 보면 된다.
    let content_h = FRAME_H / DRAW_SCALE;
    let scale = DRAW_SCALE;
    Diagram {
        px_width: f((needed_width.max(MIN_WIDTH) * scale).round()),
        px_height: f(FRAME_H),
        width: f(needed_width.max(MIN_WIDTH)),
        height: f(content_h),
        boxes: b.boxes,
        nodes: b.nodes,
        edges,
        path: path_labels,
    }
}

/// 왼쪽 세로 줄 노드를 간단히 적기 위한 값 묶음.
struct NodeSpecOwned {
    id: &'static str,
    kind: &'static str,
    rect: Rect,
    lines: Vec<(&'static str, String)>,
    select: String,
    tip: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::console::{ComputeNode, ServerInfo};
    use crate::infra::haproxy::{Backend, LbInfo};

    fn link(id: Option<&str>) -> String {
        format!("/x?select={}", id.unwrap_or(""))
    }

    fn cloud() -> CloudState {
        CloudState {
            computes: vec![
                ComputeNode {
                    name: "node-a".into(),
                    up: true,
                    vcpus: 12,
                    ..Default::default()
                },
                ComputeNode {
                    name: "node-b".into(),
                    up: true,
                    vcpus: 12,
                    ..Default::default()
                },
            ],
            servers: vec![
                ServerInfo {
                    name: "vm-1".into(),
                    status: "ACTIVE".into(),
                    host: "node-b".into(),
                    private_ip: "10.10.0.5".into(),
                    floating_ip: Some("192.168.1.200".into()),
                    ..Default::default()
                },
                ServerInfo {
                    name: "vm-2".into(),
                    status: "SHUTOFF".into(),
                    host: "node-a".into(),
                    private_ip: "10.10.0.6".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    fn num(text: &str) -> f64 {
        text.parse().unwrap()
    }

    #[test]
    fn connections_are_derived_from_the_cloud_state() {
        let d = build(&cloud(), None, &link);
        let has = |from: &str, to: &str| d.edges.iter().any(|e| e.from == from && e.to == to);
        assert!(has("pc", "ext") && has("ext", "router") && has("router", "net"));
        assert!(has("net", "grp-vm"));
        assert!(has("controller", "cn-node-a") && has("controller", "cn-node-b"));
        assert!(has("grp-vm", "vm-vm-2") && has("grp-vm", "vm-vm-1"));
    }

    #[test]
    fn left_column_stacks_vertically_with_the_network_bar_beside_it() {
        let d = build(&cloud(), None, &link);
        let node = |id: &str| d.nodes.iter().find(|n| n.id == id).unwrap();
        let ys: Vec<f64> = ["pc", "ext", "router", "controller"]
            .iter()
            .map(|id| num(&node(id).y))
            .collect();
        assert!(ys.windows(2).all(|w| w[0] < w[1]), "위에서 아래로 쌓인다");
        assert_eq!(node("pc").x, node("controller").x, "같은 세로 줄");
        let net = node("net");
        assert!(
            num(&net.x) > num(&node("pc").x) + num(&node("pc").w),
            "막대는 그 오른쪽"
        );
        assert!(num(&net.h) > num(&net.w) * 5.0, "가로가 아니라 세로로 길다");
    }

    #[test]
    fn pending_vm_shows_as_a_faded_placeholder_inside_the_compute_box() {
        let pending = [Pending::new(Subject::NewVm("vm-new".into()), "생성 중…")];
        let (state, marks) = with_pending(&cloud(), &pending);
        let mut d = build(&state, None, &link);
        d.mark_pending(&marks);
        let ghost = d
            .nodes
            .iter()
            .find(|n| n.id == "vm-vm-new")
            .expect("자리표시 VM");
        assert!(ghost.working);
        assert!(ghost.lines.iter().any(|l| l.text.contains("생성 중")));
        assert!(
            !d.edges.iter().any(|e| e.id.contains("vm-new") && e.anim),
            "만드는 중에는 신호가 흐르지 않는다"
        );
        assert!(d.nodes.iter().filter(|n| n.working).count() == 1);
    }

    #[test]
    fn deploying_pods_occupy_their_vm_card_with_a_short_status() {
        use crate::infra::workload::Workload;
        let mut state = cloud();
        state.workloads.insert(
            "vm-1".into(),
            Workload {
                k8s: Some(K8sRole::Master),
                ..Default::default()
            },
        );
        let pending = [Pending::new(
            Subject::NewPod {
                node: "vm-1".into(),
                name: "web-새 Pod 1".into(),
                image: "ghcr.io/o/web:latest".into(),
            },
            "생성 중…",
        )];
        let (state, marks) = with_pending(&state, &pending);
        let mut d = build(&state, None, &link);
        d.mark_pending(&marks);
        let pod = d
            .nodes
            .iter()
            .find(|n| n.id == "pod-web-새 Pod 1")
            .expect("자리표시 Pod");
        assert!(pod.working, "배포 중인 Pod 자리는 진행 중 표시여야 한다");
        assert_eq!(pod.parent, "vm-vm-1", "VM 카드 안에 있어야 한다");
        let text = pod
            .lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<String>();
        assert!(text.contains("생성 중"), "상태만 짧게 보여야 한다: {text}");
    }

    #[test]
    fn vm_cards_carry_their_role() {
        use crate::infra::workload::Workload;
        let mut state = cloud();
        state.workloads.insert(
            "vm-1".into(),
            Workload {
                k8s: Some(K8sRole::Master),
                ..Default::default()
            },
        );
        state.workloads.insert(
            "vm-2".into(),
            Workload {
                docker: true,
                ..Default::default()
            },
        );
        let d = build(&state, None, &link);
        let role = |id: &str| d.nodes.iter().find(|n| n.id == id).unwrap().role;
        assert_eq!(role("vm-vm-1"), "cp");
        assert_eq!(role("vm-vm-2"), "docker");
        state.workloads.get_mut("vm-1").unwrap().k8s = Some(K8sRole::Worker);
        let d = build(&state, None, &link);
        assert_eq!(
            d.nodes.iter().find(|n| n.id == "vm-vm-1").unwrap().role,
            "worker"
        );
    }

    fn cluster() -> CloudState {
        let mut state = cloud();
        for (name, host) in [("cp-2", "node-a"), ("w-1", "node-b"), ("dk", "node-a")] {
            state.servers.push(ServerInfo {
                name: name.into(),
                status: "ACTIVE".into(),
                host: host.into(),
                ..Default::default()
            });
        }
        let set = |state: &mut CloudState, name: &str, w: Workload| {
            state.workloads.insert(name.into(), w);
        };
        set(
            &mut state,
            "vm-1",
            Workload {
                k8s: Some(K8sRole::Master),
                vip: Some("10.10.0.10".into()),
                vip_held: true,
                ..Default::default()
            },
        );
        set(
            &mut state,
            "cp-2",
            Workload {
                k8s: Some(K8sRole::Master),
                ..Default::default()
            },
        );
        set(
            &mut state,
            "w-1",
            Workload {
                k8s: Some(K8sRole::Worker),
                ..Default::default()
            },
        );
        set(
            &mut state,
            "dk",
            Workload {
                docker: true,
                ..Default::default()
            },
        );
        state
    }

    #[test]
    fn vms_are_grouped_by_role_and_flow_vip_to_planes_to_workers() {
        let d = build(&cluster(), None, &link);
        let node = |id: &str| d.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(node("vm-vm-1").parent, "grp-k8s");
        assert_eq!(
            node("vm-cp-2").parent,
            "grp-k8s",
            "다른 컴퓨트 노드여도 같은 묶음"
        );
        assert_eq!(node("vm-w-1").parent, "grp-k8s");
        assert_eq!(node("vm-dk").parent, "grp-docker");
        assert_eq!(node("vm-vm-2").parent, "grp-vm");
        let x = |id: &str| num(&node(id).x);
        assert!(
            x("vip") < x("vm-vm-1") && x("vm-vm-1") < x("vm-w-1"),
            "VIP → CP → 워커"
        );
        assert_eq!(x("vm-vm-1"), x("vm-cp-2"), "CP 는 한 열");
        let edge = |from: &str, to: &str| d.edges.iter().find(|e| e.from == from && e.to == to);
        assert_eq!(edge("vip", "vm-vm-1").unwrap().flow, "fwd");
        assert!(
            edge("vip", "vm-cp-2").is_some_and(|e| !e.anim),
            "대기 CP 는 신호가 멈춘다"
        );
        assert!(
            edge("vm-vm-1", "vm-w-1").is_some(),
            "워커는 VIP 를 맡은 CP 에서 이어진다"
        );
        assert!(edge("vm-cp-2", "vm-vm-1").is_some(), "CP 끼리");
        assert!(edge("grp-k8s", "vip").is_some());
        assert!(
            edge("grp-k8s", "vm-w-1").is_none(),
            "워커로 가는 직각 줄기는 없다"
        );
        let host = |id: &str| {
            node(id)
                .lines
                .iter()
                .find(|l| l.css == "host")
                .map(|l| l.text.clone())
                .unwrap_or_default()
        };
        assert!(host("vm-cp-2").contains("node-a") && host("vm-vm-1").contains("node-b"));
    }

    #[test]
    fn selecting_a_compute_node_highlights_the_vms_on_it() {
        let d = build(&cluster(), Some("node:node-a"), &link);
        let dim = |id: &str| d.nodes.iter().find(|n| n.id == id).unwrap().dim;
        assert!(!dim("vm-cp-2") && !dim("vm-dk") && !dim("vm-vm-2"));
        assert!(dim("vm-vm-1") && dim("vm-w-1"), "다른 노드의 VM 은 흐리게");
    }

    #[test]
    fn worker_path_runs_through_vip_and_the_active_plane() {
        let d = build(&cluster(), Some("vm:w-1"), &link);
        let hot: Vec<&str> = d
            .edges
            .iter()
            .filter(|e| e.hot)
            .map(|e| e.to.as_str())
            .collect();
        assert_eq!(
            hot,
            [
                "ext", "router", "net", "grp-k8s", "vip", "vm-vm-1", "vm-w-1"
            ]
        );
    }

    #[test]
    fn docker_install_shows_on_the_vm_card() {
        use crate::infra::workload::Workload;
        let mut state = cloud();
        state.workloads.insert(
            "vm-1".into(),
            Workload {
                reachable: true,
                docker: true,
                ..Default::default()
            },
        );
        let d = build(&state, None, &link);
        let status = |d: &Diagram| {
            d.nodes
                .iter()
                .find(|n| n.id == "vm-vm-1")
                .and_then(|n| n.lines.iter().find(|l| l.css == "st"))
                .map(|l| l.text.clone())
                .unwrap()
        };
        assert!(status(&d).contains("🐳 docker"), "{}", status(&d));
        let pending = [Pending::new(Subject::Vm("vm-1".into()), "Docker 설치 중…")];
        let (state, marks) = with_pending(&state, &pending);
        let mut d = build(&state, None, &link);
        d.mark_pending(&marks);
        assert!(status(&d).contains("Docker 설치 중"));
        assert!(d.nodes.iter().any(|n| n.id == "vm-vm-1" && n.working));
    }

    #[test]
    fn pending_on_existing_vm_only_marks_it() {
        let pending = [Pending::new(Subject::Vm("vm-1".into()), "삭제 중…")];
        let (state, marks) = with_pending(&cloud(), &pending);
        assert_eq!(state.servers.len(), cloud().servers.len());
        let mut d = build(&state, None, &link);
        d.mark_pending(&marks);
        assert!(d.nodes.iter().any(|n| n.id == "vm-vm-1" && n.working));
    }

    #[test]
    fn all_vm_lines_start_from_one_hub_point_on_the_box() {
        let mut state = cloud();
        state.servers.push(ServerInfo {
            name: "vm-3".into(),
            status: "ACTIVE".into(),
            host: "node-a".into(),
            ..Default::default()
        });
        let d = build(&state, None, &link);
        let start = |path: &str| path.split(' ').take(2).collect::<Vec<_>>().join(" ");
        let starts: Vec<String> = d
            .edges
            .iter()
            .filter(|e| e.from == "grp-vm" && e.kind == "trunk")
            .map(|e| start(&e.path))
            .collect();
        assert_eq!(starts.len(), 3, "일반 VM 묶음에 VM 이 세 대");
        assert!(
            starts.windows(2).all(|w| w[0] == w[1]),
            "시작점(허브)이 같아야 한다"
        );
    }

    #[test]
    fn signals_only_flow_between_running_nodes() {
        let d = build(&cloud(), None, &link);
        let edge = |to: &str| d.edges.iter().find(|e| e.to == to).unwrap();
        assert!(edge("vm-vm-1").anim, "ACTIVE VM 은 신호가 흐른다");
        assert!(!edge("vm-vm-2").anim, "SHUTOFF VM 은 신호가 멈춘다");
    }

    #[test]
    fn floating_ip_vm_is_drawn_with_the_external_color() {
        let d = build(&cloud(), None, &link);
        assert_eq!(
            d.edges.iter().find(|e| e.to == "vm-vm-1").unwrap().color,
            BLUE
        );
    }

    #[test]
    fn each_vm_sits_inside_its_group_box() {
        let d = build(&cloud(), None, &link);
        let vm1 = d.nodes.iter().find(|n| n.id == "vm-vm-1").unwrap();
        assert_eq!(vm1.parent, "grp-vm");
        let b = d.boxes.iter().find(|n| n.id == "grp-vm").unwrap();
        assert!(num(&vm1.x) > num(&b.x) && num(&vm1.x) + num(&vm1.w) < num(&b.x) + num(&b.w));
        assert!(
            num(&vm1.y) + num(&vm1.h) <= num(&b.y) + num(&b.h),
            "VM 은 상자 안에 들어간다"
        );
    }

    #[test]
    fn containers_live_inside_their_vm_and_follow_it() {
        let mut state = cloud();
        state.workloads.insert(
            "vm-1".into(),
            Workload {
                reachable: true,
                docker: true,
                containers: vec![crate::infra::workload::ContainerInfo {
                    name: "web".into(),
                    image: "nginx".into(),
                    status: "Up".into(),
                    host_port: Some(8080),
                    running: true,
                }],
                ..Default::default()
            },
        );
        let d = build(&state, None, &link);
        let vm = d.nodes.iter().find(|n| n.id == "vm-vm-1").unwrap();
        let chip = d.nodes.iter().find(|n| n.id == "ct-vm-1-web").unwrap();
        assert_eq!(chip.parent, "vm-vm-1", "VM 을 끌면 함께 움직인다");
        assert!(
            num(&chip.y) >= num(&vm.y) && num(&chip.y) + num(&chip.h) <= num(&vm.y) + num(&vm.h)
        );
        assert!(
            !d.edges.iter().any(|e| e.to == "ct-vm-1-web"),
            "안에 들어 있으므로 따로 선을 긋지 않는다"
        );
    }

    #[test]
    fn selecting_a_vm_traces_the_signal_path_from_this_pc() {
        let d = build(&cloud(), Some("vm:vm-1"), &link);
        assert_eq!(d.path.len(), 6, "PC → 외부망 → 라우터 → 내부망 → 묶음 → VM");
        assert!(d.path[0].contains("이 PC") && d.path[5].contains("vm-1"));
        let hot: Vec<&str> = d
            .edges
            .iter()
            .filter(|e| e.hot)
            .map(|e| e.to.as_str())
            .collect();
        assert_eq!(hot, ["ext", "router", "net", "grp-vm", "vm-vm-1"]);
        let node = |id: &str| d.nodes.iter().find(|n| n.id == id).unwrap();
        assert!(node("router").onpath && !node("controller").onpath);
    }

    #[test]
    fn diagram_height_does_not_jump_when_nodes_come_up() {
        let empty = build(&CloudState::default(), None, &link);
        let few = build(&cloud(), None, &link);
        assert_eq!(
            empty.height, few.height,
            "노드가 뜨기 전후로 세로 크기가 같아야 한다"
        );
        assert!(num(&empty.height) >= FRAME_H / DRAW_SCALE);
    }

    #[test]
    fn controller_and_compute_cards_show_their_address() {
        let mut state = cloud();
        state.computes[0].ip = "192.168.1.102".into();
        let mut d = build(&state, None, &link);
        d.set_controller_address("arba@192.168.1.101");
        let ip = |id: &str| {
            let n = d.nodes.iter().find(|n| n.id == id).unwrap();
            n.lines
                .iter()
                .find(|l| l.css == "ip")
                .map(|l| l.text.clone())
        };
        assert_eq!(ip("controller").as_deref(), Some("192.168.1.101"));
        assert_eq!(ip("cn-node-a").as_deref(), Some("192.168.1.102"));
    }

    #[test]
    fn empty_cloud_still_draws_the_fixed_topology() {
        let d = build(&CloudState::default(), None, &link);
        assert!(d.nodes.iter().any(|n| n.id == "router"));
        assert!(!d.boxes.is_empty());
    }

    #[test]
    fn shorten_counts_characters_not_bytes() {
        assert_eq!(shorten("한글이름입니다", 4), "한글이…");
        assert_eq!(shorten("abc", 4), "abc");
    }

    #[test]
    fn load_balancers_and_their_servers_form_one_group() {
        let mut state = cloud();
        state.servers[1].status = "ACTIVE".into();
        for (name, ip) in [("lb-a", "10.10.0.7"), ("lb-b", "10.10.0.8")] {
            state.servers.push(ServerInfo {
                name: name.into(),
                status: "ACTIVE".into(),
                private_ip: ip.into(),
                ..Default::default()
            });
        }
        let info = |held| LbInfo {
            active: true,
            port: 80,
            vip: Some("10.10.0.20".into()),
            held,
            backends: ["10.10.0.5", "10.10.0.6"]
                .iter()
                .map(|ip| Backend {
                    name: ip.to_string(),
                    address: ip.to_string(),
                    port: 80,
                    up: *ip == "10.10.0.5",
                })
                .collect(),
        };
        for (name, held) in [("lb-a", false), ("lb-b", true)] {
            state.workloads.insert(
                name.into(),
                Workload {
                    lb: Some(info(held)),
                    ..Default::default()
                },
            );
        }
        let d = build(&state, None, &link);
        let edge = |from: &str, to: &str| d.edges.iter().find(|e| e.from == from && e.to == to);
        let node = |id: &str| d.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(node("vm-vm-1").parent, "grp-lb");
        assert_eq!(node("vm-vm-1").role, "web");
        assert_eq!(node("vm-lb-a").role, "lb");
        // 담당(lb-b)으로만 흐르고, 담당이 하위 서버로 나눠 준다
        assert!(edge("lbvip", "vm-lb-b").unwrap().anim);
        assert!(!edge("lbvip", "vm-lb-a").unwrap().anim);
        assert!(edge("vm-lb-b", "vm-vm-1").unwrap().anim);
        assert!(!edge("vm-lb-b", "vm-vm-2").unwrap().anim, "DOWN 서버");
        assert!(edge("vm-lb-a", "vm-vm-1").is_none());
    }

    #[test]
    fn lines_to_a_far_box_pass_above_or_below_the_box_between() {
        let rect = |x: f64, y: f64, w: f64, h: f64| Rect { x, y, w, h };
        let net = rect(272.0, 24.0, 34.0, 600.0);
        let between = rect(344.0, 64.0, 600.0, 500.0);
        let far = rect(968.0, 64.0, 332.0, 200.0);
        // 사이에 아무것도 없으면 곧은 가로선
        assert_eq!(route(&net, &far, "head", 0, &[]).0, "M306.0 85.0 H968.0");
        // 있으면 처음부터 그 상자 한 칸 위 높이로 뻗고, 지난 뒤 꺾어 왼쪽으로 들어간다
        assert_eq!(
            route(&net, &far, "head", 0, &[between]).0,
            "M306.0 44.0 H956.0 V85.0 H968.0"
        );
        // 가운데보다 아래로 들어갈 선은 아래로 지나간다
        let low = rect(968.0, 400.0, 332.0, 100.0);
        assert_eq!(
            route(&net, &low, "head", 0, &[between]).0,
            "M306.0 584.0 H956.0 V421.0 H968.0"
        );
    }
}
