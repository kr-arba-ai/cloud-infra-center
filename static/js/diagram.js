// 통합 콘솔 보조 스크립트
//  1) 구성도에서 노드를 끌어 옮기고(draw.io처럼) 위치를 이 브라우저에 기억한다.
//  2) 작업이 도는 동안 페이지 전체를 다시 불러오지 않고, 바뀐 부분(구성도·터미널)만 갈아 끼운다(깜빡임 없음).
//
// 이 파일이 없어도 페이지는 동작한다: 구성도는 서버가 SVG로 그려 보내고,
// 자동 새로 고침은 <noscript> 안의 <meta refresh> 가 맡는다.
// 연결선 경로는 서버(views/diagram.rs 의 route)와 같은 규칙으로 다시 계산한다.
(function () {
  'use strict';

  var svg = document.getElementById('dgm-svg');
  if (!svg) return;

  var STORAGE_KEY = 'cic-diagram-positions-v3';
  var SCROLL_KEY = 'cic-scroll';
  var SCROLL_FRESH_MS = 8000;
  var POLL_MS = 2000;
  // 서버 views/diagram.rs 와 같은 값들
  var BOX_HEADER = 80;        // 상자 맨 위 → 첫 VM
  var TRUNK_START = 46;       // 상자 안 왼쪽 줄기가 시작하는 높이(제목·요약 글줄 바로 아래)
  var NAME_Y = 18;            // VM 카드 위에서 선이 들어오는 높이(이름 부근)

  var FLOW_IN = 40;           // 흐름선이 VM 카드로 들어가는 높이(주소 줄 아래)
  var HUB_X = 16;             // 상자 왼쪽 끝 → 모든 VM 선이 모이는 허브 점
  // 안에 노드를 담는 노드(컴퓨트 노드 상자, VM 카드)의 여백
  var BOX_PAD = { left: 40, right: 48, bottom: 20 };
  var VM_MIN_H = 108, VM_PAD = { side: 10, bottom: 6 };
  var GRID = 20;               // 노드는 이 간격의 격자에 맞춰 움직인다(서버가 그린 배경 격자와 같은 값)
  var ZOOM_MIN = 0.2, ZOOM_MAX = 5; // 처음 보기 대비 확대·축소 한계
  var IS_POPUP = /[?&]popup=1(&|$)/.test(location.search);   // 구성도만 띄운 새 창
  var VIEW_KEY = IS_POPUP ? 'cic-diagram-view-popup-v1' : 'cic-diagram-view-v1';   // 창마다 확대·이동 상태를 따로 둔다
  var DEFAULT_KEY = 'cic-diagram-default-v3';   // "배치 저장" 으로 정한 기본 배치
  var KICK_KEY = 'cic-dgm-kick';   // 새 창에서 작업을 시작했다고 본 화면에 알리는 표시
  var DRAG_THRESHOLD = 4;    // 이만큼 움직여야 "끌기"로 본다(그 밑은 클릭)
  var nodes = {};             // id → { el, x, y, w, h, parent }
  var edges = [];             // [{ el, from, to, kind }]
  var drag = null;
  var pan = null;
  var justDragged = false;

  // ── 페이지를 다시 열었을 때 보던 자리 유지 ─────────────────────
  // 브라우저의 기본 스크롤 복원과 이 스크립트의 복원이 번갈아 일하면 화면이 움찔거리므로 복원은 여기서만 한다.
  // 글꼴·구성도가 자리를 잡은 뒤(load, fonts.ready)에 한 번 더 맞추되, 그 사이 사용자가 스크롤했으면 건드리지 않는다.
  try { if ('scrollRestoration' in history) history.scrollRestoration = 'manual'; } catch (e) { /* 무시 */ }
  (function restoreScroll() {
    var kept = null, nav = null;
    try {
      kept = JSON.parse(sessionStorage.getItem(SCROLL_KEY) || 'null');
      nav = (performance.getEntriesByType('navigation')[0] || {}).type;
    } catch (e) { return; }
    if (!kept || kept.path !== location.pathname || location.hash) return;
    var wanted = nav === 'reload' || nav === 'back_forward' || Date.now() - kept.at < SCROLL_FRESH_MS;
    if (!wanted) return;
    var touched = false;
    function mark() { touched = true; }
    window.addEventListener('wheel', mark, { once: true, passive: true });
    window.addEventListener('touchstart', mark, { once: true, passive: true });
    window.addEventListener('keydown', mark, { once: true });
    function apply() {
      if (touched) return;
      if (Math.abs(window.scrollY - kept.y) > 1) window.scrollTo({ top: kept.y, left: 0, behavior: 'instant' }); // CSS의 smooth 스크롤을 건너뛴다
    }
    apply();
    window.addEventListener('load', apply, { once: true });
    if (document.fonts && document.fonts.ready) document.fonts.ready.then(apply);
  })();
  function rememberScroll() {
    try { sessionStorage.setItem(SCROLL_KEY, JSON.stringify({ path: location.pathname, y: window.scrollY, at: Date.now() })); } catch (e) { /* 무시 */ }
  }
  window.addEventListener('pagehide', rememberScroll);
  window.addEventListener('beforeunload', rememberScroll);

  // ── 연결선 경로 (서버의 route() 와 같은 규칙) ───────────────
  function clamp(v, lo, hi) { return Math.max(lo, Math.min(hi, v)); }
  function r1(v) { return Math.round(v * 10) / 10; }

  function route(a, b, kind, lane, others) {
    var sx, sy, ex, ey, mx, my;
    // trunk: 컴퓨트 노드 상자(a) 머리 아래 왼쪽 줄기를 타고 내려와 VM(b) 옆구리로 들어간다
    if (kind === 'trunk') {
      // 상자(a) 왼쪽 위 허브 점 → VM(b)의 왼쪽 위 모서리. 허브는 상자에 붙은 고정 점이라 VM 을 좌우로 옮겨도 한 점으로 모인다.
      sx = a.x + HUB_X; sy = a.y + TRUNK_START; ex = b.x; ey = b.y + NAME_Y;   // VM 카드 왼쪽 위, 이름 글줄 부근
      return { d: 'M' + r1(sx) + ' ' + r1(sy) + ' V' + r1(ey) + ' H' + r1(ex), mx: sx, my: ey };
    }
    // head: 내부망 막대에서 가로로 뻗어 상자(b) 왼쪽으로. 사이에 상자가 있으면 그 한 칸 위·아래로 지나간다(서버의 route 와 같은 모양)
    if (kind === 'head') {
      ey = b.y + 21 + lane * 16;
      var right = a.x + a.w, top = a.y + 10, bottom = a.y + a.h - 10, turn = b.x - 12;
      var blocker = function (y) {
        return (others || []).filter(function (o) { return o.x < turn && o.x + o.w > right && y > o.y - 8 && y < o.y + o.h + 8; })[0];
      };
      var first = blocker(ey);
      if (!first) {
        sy = clamp(ey, top, bottom);
        if (Math.abs(sy - ey) < 0.5) return { d: 'M' + r1(right) + ' ' + r1(ey) + ' H' + r1(b.x), mx: (right + b.x) / 2, my: ey };
        mx = right + 40;
        return { d: 'M' + r1(right) + ' ' + r1(sy) + ' H' + r1(mx) + ' V' + r1(ey) + ' H' + r1(b.x), mx: mx, my: (sy + ey) / 2 };
      }
      var clear = function (above) {
        var found = first, level = ey;
        while (found) { level = above ? found.y - 20 : found.y + found.h + 20; found = blocker(level); }
        return level;
      };
      var above = ey <= first.y + first.h / 2, level = clear(above);
      if (level < top || level > bottom) level = clear(!above);
      sy = clamp(level, top, bottom);
      var lead = Math.abs(sy - level) < 0.5 ? '' : ' H' + r1(right + 14) + ' V' + r1(level);
      return { d: 'M' + r1(right) + ' ' + r1(sy) + lead + ' H' + r1(turn) + ' V' + r1(ey) + ' H' + r1(b.x), mx: (right + turn) / 2, my: level };
    }
    // flow(API VIP → 컨트롤 플레인 → 워커): 오른쪽 가운데에서 나가 곡선으로 다음 카드 왼쪽(주소 줄 아래)에 들어간다(서버의 route 와 같은 모양)
    if (kind === 'flow') {
      sx = a.x + a.w; sy = a.y + a.h / 2; ex = b.x; ey = b.y + Math.min(FLOW_IN, b.h / 2); mx = (sx + ex) / 2;
      return { d: 'M' + r1(sx) + ' ' + r1(sy) + ' C' + r1(mx) + ' ' + r1(sy) + ' ' + r1(mx) + ' ' + r1(ey) + ' ' + r1(ex) + ' ' + r1(ey), mx: mx, my: (sy + ey) / 2 };
    }
    // rpc(controller → 컴퓨트 노드): 왼쪽 여백으로 둥글게 돌아 내려간다
    if (kind === 'rpc') {
      var cx = a.x - 24 - lane * 12;
      sy = a.y + a.h / 2; ey = b.y + b.h / 2;
      return { d: 'M' + r1(a.x) + ' ' + r1(sy) + ' C' + r1(cx) + ' ' + r1(sy) + ' ' + r1(cx) + ' ' + r1(ey) + ' ' + r1(b.x) + ' ' + r1(ey), mx: cx, my: (sy + ey) / 2 };
    }
    var acx = a.x + a.w / 2, bcx = b.x + b.w / 2;
    if (b.y >= a.y + a.h || a.y >= b.y + b.h) {               // 위아래로 떨어져 있으면 세로 연결
      sx = clamp(bcx, a.x + 10, a.x + a.w - 10);
      ex = clamp(acx, b.x + 10, b.x + b.w - 10);
      if (b.y >= a.y + a.h) { sy = a.y + a.h; ey = b.y; } else { sy = a.y; ey = b.y + b.h; }
      my = (sy + ey) / 2;
      return { d: 'M' + r1(sx) + ' ' + r1(sy) + ' C' + r1(sx) + ' ' + r1(my) + ' ' + r1(ex) + ' ' + r1(my) + ' ' + r1(ex) + ' ' + r1(ey), mx: (sx + ex) / 2, my: my };
    }
    if (b.x >= a.x + a.w) { sx = a.x + a.w; ex = b.x; }        // 나란히 있으면 가로 연결
    else if (a.x >= b.x + b.w) { sx = a.x; ex = b.x + b.w; }
    else { sx = acx; ex = bcx; }
    // 세로로 겹치는 구간의 가운데로 맞추면 곧은 가로선이 된다(없으면 각자의 가운데)
    var low = Math.max(a.y, b.y) + 10, high = Math.min(a.y + a.h, b.y + b.h) - 10;
    if (low <= high) { sy = ey = (low + high) / 2; } else { sy = a.y + a.h / 2; ey = b.y + b.h / 2; }
    mx = (sx + ex) / 2;
    return { d: 'M' + r1(sx) + ' ' + r1(sy) + ' C' + r1(mx) + ' ' + r1(sy) + ' ' + r1(mx) + ' ' + r1(ey) + ' ' + r1(ex) + ' ' + r1(ey), mx: mx, my: (sy + ey) / 2 };
  }

  function updateEdges() {
    setTimeout(syncSpeed, 0);
    edges.forEach(function (edge) {
      var a = nodes[edge.from], b = nodes[edge.to];
      if (!a || !b) return;
      var others = Object.keys(nodes).filter(function (k) { return k !== edge.to && nodes[k].kind === 'box'; }).map(function (k) { return nodes[k]; });
      var p = route(a, b, edge.kind, edge.lane, others);
      Array.prototype.forEach.call(edge.el.querySelectorAll('path'), function (path) { path.setAttribute('d', p.d); });
      var label = edge.el.querySelector('.e2-label');
      if (label) { label.setAttribute('x', r1(p.mx)); label.setAttribute('y', r1(p.my - 5)); }
    });
  }

  function place(node) {
    node.el.setAttribute('transform', 'translate(' + r1(node.x) + ' ' + r1(node.y) + ')');
  }

  // ── 안에 든 노드만큼 상자를 늘이고 줄인다 ─────────────────
  // 컴퓨트 노드 상자는 VM 전체를, VM 카드는 그 안의 컨테이너·Pod 를 감싼다.
  // 안쪽부터(VM → 상자) 계산하고, 노드를 옮길 때마다 다시 호출한다.
  function childrenOf(id) {
    return Object.keys(nodes).filter(function (k) { return nodes[k].parent === id; }).map(function (k) { return nodes[k]; });
  }
  function resize(node, x, y, w, h) {
    node.x = x; node.y = y; node.w = w; node.h = h;
    place(node);
    var card = node.el.querySelector('.card');
    if (card) { card.setAttribute('width', r1(w)); card.setAttribute('height', r1(h)); }
    Array.prototype.forEach.call(node.el.querySelectorAll('.gear, .rolebadge'), function (g) { g.setAttribute('transform', 'translate(' + r1(w) + ' 0)'); });
  }
  function fitContainers() {
    Object.keys(nodes).forEach(function (id) {           // 1) VM: 시작점은 그대로, 오른쪽·아래로만 자란다
      var node = nodes[id], kids = childrenOf(id);
      if (node.kind !== 'vm') return;
      var right = node.x + node.baseW, bottom = node.y + VM_MIN_H;
      kids.forEach(function (k) { right = Math.max(right, k.x + k.w + VM_PAD.side); bottom = Math.max(bottom, k.y + k.h + VM_PAD.bottom); });
      resize(node, node.x, node.y, right - node.x, bottom - node.y);
    });
    Object.keys(nodes).forEach(function (id) {           // 2) 상자: VM 들을 모두 감싸도록 사방으로
      var node = nodes[id], kids = childrenOf(id);
      if (node.kind !== 'box' || !kids.length) return;
      var left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
      kids.forEach(function (k) {
        left = Math.min(left, k.x); top = Math.min(top, k.y);
        right = Math.max(right, k.x + k.w); bottom = Math.max(bottom, k.y + k.h);
      });
      resize(node, left - BOX_PAD.left, top - BOX_HEADER, right + BOX_PAD.right - (left - BOX_PAD.left), bottom + BOX_PAD.bottom - (top - BOX_HEADER));
    });
    // 3) 내부망 막대: 다른 노드들(이 PC·외부망·라우터·controller·상자)이 차지한 세로 범위에 맞춘다
    var bar = null, top2 = Infinity, bottom2 = -Infinity;
    Object.keys(nodes).forEach(function (id) {
      var n = nodes[id];
      if (n.kind === 'net') { bar = n; return; }
      if (n.parent) return;
      top2 = Math.min(top2, n.y); bottom2 = Math.max(bottom2, n.y + n.h);
    });
    if (bar && isFinite(top2) && bottom2 > top2 && (Math.abs(bar.y - top2) > 0.5 || Math.abs(bar.h - (bottom2 - top2)) > 0.5)) {
      resize(bar, bar.x, top2, bar.w, bottom2 - top2);
      var label = bar.el.querySelector('text');
      if (label) label.setAttribute('x', r1(-(bottom2 - top2) / 2));   // 세워 쓴 글씨는 막대 가운데에 온다
    }
  }

  // ── 위치 저장/복원 ─────────────────────────────────────────
  function load() {
    try { return JSON.parse(localStorage.getItem(STORAGE_KEY) || '{}'); } catch (e) { return {}; }
  }
  function save() {
    var data = {};
    Object.keys(nodes).forEach(function (id) { if (!isChip(nodes[id])) data[id] = [r1(nodes[id].x), r1(nodes[id].y)]; });   // 컨테이너·Pod 는 VM 안에 고정이라 따로 저장하지 않는다
    try { localStorage.setItem(STORAGE_KEY, JSON.stringify(data)); } catch (e) { /* 저장 불가여도 동작에는 영향 없음 */ }
  }

  // 컨테이너·Pod 칩은 VM 카드 안의 고정 항목이다: 따로 움직이거나 저장하지 않고, 늘 부모 VM 을 기준으로 놓는다.
  function isChip(node) { return node.kind === 'container' || node.kind === 'pod'; }
  function pinChips() {
    Object.keys(nodes).forEach(function (id) {
      var chip = nodes[id], parent = nodes[chip.parent];
      if (!isChip(chip) || !parent) return;
      chip.x = parent.x + chip.relX; chip.y = parent.y + chip.relY; place(chip);
    });
  }

  // 서버가 그린 노드·연결선을 읽고, 기억해 둔 위치가 있으면 적용한다.
  // 구성도를 갈아 끼운 뒤에도 다시 부른다.
  function bind() {
    nodes = {}; edges = [];
    Array.prototype.forEach.call(svg.querySelectorAll('.dn'), function (el) {
      nodes[el.dataset.id] = {
        el: el,
        x: parseFloat(el.dataset.x), y: parseFloat(el.dataset.y),
        w: parseFloat(el.dataset.w), h: parseFloat(el.dataset.h),
        parent: el.dataset.parent || '', kind: el.dataset.kind || '',
        baseW: parseFloat(el.dataset.w)
      };
    });
    Object.keys(nodes).forEach(function (id) {            // 칩의 부모 기준 위치(서버가 정한 자리)를 기억한다
      var chip = nodes[id], parent = nodes[chip.parent];
      if (isChip(chip) && parent) { chip.relX = chip.x - parent.x; chip.relY = chip.y - parent.y; }
    });
    Array.prototype.forEach.call(svg.querySelectorAll('.e2'), function (el) {
      edges.push({ el: el, from: el.dataset.from, to: el.dataset.to, kind: el.dataset.kind, lane: parseInt(el.dataset.lane || '0', 10) });
    });
    var saved = load(), base = readDefault();
    if (!Object.keys(saved).length && base && base.nodes) saved = base.nodes;   // 직접 옮긴 적이 없으면 기본 배치
    var moved = false;
    Object.keys(saved).forEach(function (id) {
      var node = nodes[id], pos = saved[id];
      if (node && !isChip(node) && pos && isFinite(pos[0]) && isFinite(pos[1])) { node.x = pos[0]; node.y = pos[1]; place(node); moved = true; }
    });
    snapAll();
    pinChips();
    fitContainers();
    updateEdges();
  }
  // 서버가 처음 놓은 위치나 예전에 어긋난 위치도 모두 격자에 맞춘다(상자·칩은 안의 노드를 따라가므로 제외).
  function snapAll() {
    Object.keys(nodes).forEach(function (id) {
      var n = nodes[id];
      if (isChip(n) || n.el.classList.contains('k-box')) return;
      var x = Math.round(n.x / GRID) * GRID, y = Math.round(n.y / GRID) * GRID;
      if (x !== n.x || y !== n.y) { n.x = x; n.y = y; place(n); }
    });
  }
  // 신호(점)는 연결선의 실제 길이와 상관없이 같은 속도(px/초)로 달린다. 길이는 그려진 경로에서 잰다.
  var SIGNAL_SPEED = 90, SIGNAL_SPEED_HOT = 170;
  function syncSpeed() {
    Array.prototype.forEach.call(svg.querySelectorAll('.e2'), function (g) {
      var path = g.querySelector('.e2-base');
      if (!path || !path.getTotalLength) return;
      var len = path.getTotalLength(), dur = Math.max(0.3, len / (g.classList.contains('hot') ? SIGNAL_SPEED_HOT : SIGNAL_SPEED));
      Array.prototype.forEach.call(g.querySelectorAll('animateMotion'), function (m) {
        var old = parseFloat(m.getAttribute('dur')) || 0;
        if (Math.abs(old - dur) / dur < 0.03) return;
        m.setAttribute('dur', dur.toFixed(2) + 's');
        if (m.hasAttribute('begin')) m.setAttribute('begin', '-' + (dur / 2).toFixed(2) + 's');
      });
    });
  }
  bind();
  syncSpeed();

  // ── 끌기 ──────────────────────────────────────────────────
  function toSvg(event) {
    var p = svg.createSVGPoint();
    p.x = event.clientX; p.y = event.clientY;
    return p.matrixTransform(svg.getScreenCTM().inverse());
  }

  svg.addEventListener('pointerdown', function (event) {
    if (event.button !== 0) return;
    if (event.target.closest && event.target.closest('.gear')) return;       // 톱니 아이콘은 끌기·이동이 아니다
    var target = event.target.closest ? event.target.closest('.dn') : null;
    if (!target) { startPan(event); return; }                 // 빈 곳을 끌면 화면 이동
    if (!nodes[target.dataset.id]) return;
    var node = nodes[target.dataset.id];
    if (isChip(node) && nodes[node.parent]) { target = nodes[node.parent].el; node = nodes[node.parent]; }   // 칩을 끌면 VM 카드째로 움직인다
    var start = toSvg(event);
    // 상자를 끌면 안의 VM, 그 안의 컨테이너·Pod 까지 (자손 전부) 함께 움직인다.
    var members = [node], queue = [target.dataset.id];
    while (queue.length) {
      var parentId = queue.shift();
      Object.keys(nodes).forEach(function (id) {
        if (nodes[id].parent === parentId) { members.push(nodes[id]); queue.push(id); }
      });
    }
    drag = {
      pointer: event.pointerId, startX: start.x, startY: start.y, moved: false,
      members: members.map(function (m) { return { node: m, x: m.x, y: m.y }; })
    };
  });

  svg.addEventListener('pointermove', function (event) {
    if (pan) { movePan(event); return; }
    if (!drag || event.pointerId !== drag.pointer) return;
    var now = toSvg(event);
    var dx = now.x - drag.startX, dy = now.y - drag.startY;
    if (!drag.moved) {
      if (Math.abs(dx) + Math.abs(dy) < DRAG_THRESHOLD) return;
      drag.moved = true;
      svg.setPointerCapture(event.pointerId);
      drag.members[0].node.el.classList.add('drag');
    }
    // 대표 노드를 격자에 맞추고, 나머지(안에 든 노드)는 같은 만큼 움직인다. 범위 제한은 없다(무한 캔버스).
    // 상자(VM 그룹)를 끌 때는 상자 테두리가 아니라 그 안의 VM 이 격자에 맞아야 하므로, 첫 VM 을 기준으로 삼고
    // 안의 VM 도 하나씩 격자에 다시 맞춘다(예전에 어긋난 노드도 이때 바로잡힌다). 상자 자체는 안의 VM 에 맞춰 다시 그려진다.
    var lead = drag.members[0];
    var ref = lead;
    if (lead.node.el.classList.contains('k-box')) {
      ref = drag.members.filter(function (m) { return m !== lead && !isChip(m.node) && !m.node.el.classList.contains('k-box'); })[0] || lead;
    }
    dx = Math.round((ref.x + dx) / GRID) * GRID - ref.x;
    dy = Math.round((ref.y + dy) / GRID) * GRID - ref.y;
    drag.members.forEach(function (m) {
      var box = m.node.el.classList.contains('k-box');
      m.node.x = (box || isChip(m.node)) ? m.x + dx : Math.round((m.x + dx) / GRID) * GRID;
      m.node.y = (box || isChip(m.node)) ? m.y + dy : Math.round((m.y + dy) / GRID) * GRID;
      place(m.node);
    });
    fitContainers();
    updateEdges();
  });

  function endDrag(event) {
    if (pan && event.pointerId === pan.pointer) { endPan(); return; }
    if (!drag || event.pointerId !== drag.pointer) return;
    if (drag.moved) {
      drag.members[0].node.el.classList.remove('drag');
      justDragged = true;                                    // 곧 따라오는 click 을 막는다
      setTimeout(function () { justDragged = false; }, 0);
      save();
    }
    drag = null;
  }
  svg.addEventListener('pointerup', endDrag);
  svg.addEventListener('pointercancel', endDrag);

  // ── 확대·축소·이동 (viewBox 를 바꾼다) ────────────────────
  var view = svg.viewBox.baseVal;
  var home = { x: view.x, y: view.y, w: view.width, h: view.height };   // "보기 맞춤" 기준
  var current = { x: home.x, y: home.y, w: home.w, h: home.h };

  function applyView() {
    svg.setAttribute('viewBox', r1(current.x) + ' ' + r1(current.y) + ' ' + r1(current.w) + ' ' + r1(current.h));
  }
  // 틀의 높이(px)는 서버가 구성도 크기에 맞춰 정한다. 보기(확대·이동)를 저장할 때 함께 적어 두고, 틀 높이가 달라졌을 땐 같은 배율이 되도록 맞춘다.
  function frameHeight() { return parseFloat(svg.style.height) || 0; }
  function viewWithFrame() { return { x: current.x, y: current.y, w: current.w, h: current.h, fh: frameHeight() }; }
  function saveView() {
    try { localStorage.setItem(VIEW_KEY, JSON.stringify(viewWithFrame())); } catch (e) { /* 무시 */ }
  }
  function zoomAt(point, factor) {
    var scale = (current.w * factor) / home.w;                 // 처음 보기 대비 배율의 역수
    if (scale < 1 / ZOOM_MAX || scale > 1 / ZOOM_MIN) return;
    current.x = point.x - (point.x - current.x) * factor;
    current.y = point.y - (point.y - current.y) * factor;
    current.w *= factor; current.h *= factor;
    applyView(); saveView();
  }
  // 새 창에서는 보기 맞춤 기준을 "모든 노드가 한눈에 들어오는 보기"로 둔다(틀 크기에 맞춰서).
  function popupHome() {
    var minX = 1e9, minY = 1e9, maxX = -1e9, maxY = -1e9, pad = 24;
    Object.keys(nodes).forEach(function (id) {
      var n = nodes[id];
      minX = Math.min(minX, n.x); minY = Math.min(minY, n.y); maxX = Math.max(maxX, n.x + n.w); maxY = Math.max(maxY, n.y + n.h);
    });
    var r = svg.getBoundingClientRect();
    if (!(maxX > minX) || !(r.width > 0 && r.height > 0)) return home;
    var bw = maxX - minX + pad * 2, bh = maxY - minY + pad * 2, s = Math.min(r.width / bw, r.height / bh);
    var w = r.width / s, h = r.height / s;
    return { x: minX - pad - (w - bw) / 2, y: minY - pad - (h - bh) / 2, w: w, h: h };
  }
  function popupRefit() {
    if (!IS_POPUP) return;
    var untouched = current.x === home.x && current.y === home.y && current.w === home.w && current.h === home.h;
    home = popupHome();
    if (untouched) { current = { x: home.x, y: home.y, w: home.w, h: home.h }; applyView(); }
  }
  window.addEventListener('resize', function () { popupRefit(); });
  function center() { return { x: current.x + current.w / 2, y: current.y + current.h / 2 }; }

  // 구성도 화면의 높이는 CSS 가 고정한다(#dgm-svg). 확대·축소해도 페이지 레이아웃은 흔들리지 않는다.

  try {
    var savedView = JSON.parse(localStorage.getItem(VIEW_KEY) || 'null');
    if (!savedView) { var baseLayout = readDefault(); savedView = baseLayout && baseLayout.view; }
    if (savedView && isFinite(savedView.x + savedView.y + savedView.w + savedView.h) && savedView.w > 0 && savedView.h > 0) {
      if (savedView.fh > 0 && frameHeight() > 0 && savedView.fh !== frameHeight()) savedView.h *= frameHeight() / savedView.fh;   // 저장했을 때와 틀 높이가 다르면 같은 배율로
      current = savedView; applyView();
    }
  } catch (e) { /* 저장된 보기가 없거나 깨졌으면 기본 보기 */ }
  popupRefit();

  // ── 확대 잠금: 켜면 휠·+/- 로 확대·축소가 되지 않는다(페이지 스크롤은 그대로) ──
  var LOCK_KEY = 'cic-diagram-zoomlock-v1';
  var lockBox = document.getElementById('dgm-lock');
  var zoomLocked = false;
  try { zoomLocked = localStorage.getItem(LOCK_KEY) === '1'; } catch (e) { /* 무시 */ }
  function applyLock() {
    svg.classList.toggle('zoomlocked', zoomLocked);
    ['dgm-zoom-in', 'dgm-zoom-out'].forEach(function (id) {
      var b = document.getElementById(id);
      if (b) b.disabled = zoomLocked;
    });
  }
  if (lockBox) {
    lockBox.checked = zoomLocked;
    lockBox.parentNode.hidden = false;
    lockBox.addEventListener('change', function () {
      zoomLocked = lockBox.checked;
      try { localStorage.setItem(LOCK_KEY, zoomLocked ? '1' : '0'); } catch (e) { /* 무시 */ }
      applyLock();
    });
  }

  svg.addEventListener('wheel', function (event) {
    if (zoomLocked) return;                                    // 잠겨 있으면 휠은 페이지 스크롤로
    event.preventDefault();                                    // 구성도 위에서는 휠이 확대·축소
    zoomAt(toSvg(event), event.deltaY > 0 ? 1.12 : 1 / 1.12);
  }, { passive: false });

  function startPan(event) {
    var inv = svg.getScreenCTM().inverse();
    var p = svg.createSVGPoint(); p.x = event.clientX; p.y = event.clientY;
    var p0 = p.matrixTransform(inv);
    pan = { pointer: event.pointerId, inv: inv, p0: p0, x: current.x, y: current.y, moved: false };
    svg.classList.add('panning');
    svg.setPointerCapture(event.pointerId);
  }
  function movePan(event) {
    if (event.pointerId !== pan.pointer) return;
    var p = svg.createSVGPoint(); p.x = event.clientX; p.y = event.clientY;
    var now = p.matrixTransform(pan.inv);                      // 시작 시점의 좌표계로 계산해야 흔들리지 않는다
    current.x = pan.x - (now.x - pan.p0.x);
    current.y = pan.y - (now.y - pan.p0.y);
    pan.moved = true;
    applyView();
  }
  function endPan() {
    svg.classList.remove('panning');
    if (pan.moved) saveView();
    pan = null;
  }

  function bindButton(id, handler) {
    var el = document.getElementById(id);
    if (el) { el.hidden = false; el.addEventListener('click', handler); }
  }
  bindButton('dgm-zoom-in', function () { if (!zoomLocked) zoomAt(center(), 1 / 1.25); });
  bindButton('dgm-zoom-out', function () { if (!zoomLocked) zoomAt(center(), 1.25); });
  applyLock();
  bindButton('dgm-fit', function () {
    current = { x: home.x, y: home.y, w: home.w, h: home.h };
    applyView(); saveView();
  });

  // 끌고 나서 놓았을 때 링크(노드 선택)가 열리지 않게 한다.
  svg.addEventListener('click', function (event) {
    if (justDragged) { event.preventDefault(); event.stopPropagation(); }
  }, true);

  // ── 배치 저장 / 초기화 ─────────────────────────────────────
  // "배치 저장" 으로 지금 모습(노드 위치 + 확대·이동 상태)을 기본 배치로 기억한다.
  // "배치 초기화" 는 그 기본 배치로 되돌리고(저장한 적이 없으면 서버가 처음 그린 모습으로),
    function readDefault() {
    try { return JSON.parse(localStorage.getItem(DEFAULT_KEY) || 'null'); } catch (e) { return null; }
  }
  function writeKey(key, value) {
    try {
      if (value === null) localStorage.removeItem(key); else localStorage.setItem(key, JSON.stringify(value));
    } catch (e) { /* 저장 불가여도 화면 동작에는 영향 없음 */ }
  }

  var saveButton = document.getElementById('dgm-save');
  var resetButton = document.getElementById('dgm-reset');
  if (saveButton) {
    saveButton.hidden = false;
    saveButton.addEventListener('click', function () {
      var positions = {};
      Object.keys(nodes).forEach(function (id) { positions[id] = [r1(nodes[id].x), r1(nodes[id].y)]; });
      writeKey(DEFAULT_KEY, { nodes: positions, view: viewWithFrame() });
      save();
      saveButton.textContent = '저장됨 ✓';
      setTimeout(function () { saveButton.textContent = '배치 저장'; }, 1500);
    });
  }
  if (resetButton) {
    resetButton.hidden = false;
    resetButton.addEventListener('click', function () {
      var base = readDefault();
      writeKey(STORAGE_KEY, base ? base.nodes : null);
      writeKey(VIEW_KEY, base ? base.view : null);
      location.reload();
    });
  }

  // ── 작업 중 부분 갱신 ─────────────────────────────────────
  // 서버는 "곧 바뀔 화면"이면 구성도 svg 에 data-refresh(다시 읽을 주소)를 붙여 보낸다.
  // 바뀐 부분만 교체하므로 깜빡임도, 스크롤 튐도, 끌던 노드가 끊기는 일도 없다.
  var lastSvg = svg.innerHTML;

  function swapText(doc, selector) {
    var now = document.querySelector(selector), next = doc.querySelector(selector);
    if (now && next && now.innerHTML !== next.innerHTML) now.innerHTML = next.innerHTML;
  }

  // 있다가 없어지는 안내문: 새 화면에 있으면 만들거나 고치고, 없으면 지운다.
  function syncNote(doc, selector) {
    var now = document.querySelector(selector), next = doc.querySelector(selector), frame = document.querySelector('.dgm-card > .dgm');
    if (now && !next) now.remove();
    else if (!now && next && frame) frame.parentNode.insertBefore(next.cloneNode(true), frame);
    else if (now && next && now.innerHTML !== next.innerHTML) now.innerHTML = next.innerHTML;
  }

  function formHasFocus(root) {
    return root && root.contains(document.activeElement) && /^(INPUT|SELECT|TEXTAREA)$/.test(document.activeElement.tagName);
  }

  var pollTimer = 0;
  var loading = 0;      // 가장 최근에 시작한 요청만 화면에 반영한다

  // 받아 온 문서(doc)를 현재 화면에 반영한다. force 는 사용자가 직접 누른 경우(아래 패널도 즉시 교체).
  function applyDoc(doc, force) {
    var fresh = doc.getElementById('dgm-svg');
    if (!fresh) return null;
    // 구성도: 달라졌고 끄는 중이 아닐 때만(같으면 신호 애니메이션이 처음부터 다시 시작되므로 건드리지 않는다).
    if (!drag && fresh.innerHTML !== lastSvg) {
      svg.innerHTML = fresh.innerHTML;
      var oldFrame = frameHeight();
      svg.style.height = fresh.style.height;   // 노드 수가 바뀌면 틀 크기도 따라간다
      var newFrame = frameHeight();
      var vb = fresh.getAttribute('viewBox').split(' ').map(parseFloat);
      var untouched = current.x === home.x && current.y === home.y && current.w === home.w && current.h === home.h;
      home = { x: vb[0], y: vb[1], w: vb[2], h: vb[3] };
      if (untouched) { current = { x: home.x, y: home.y, w: home.w, h: home.h }; applyView(); }
      else if (oldFrame > 0 && newFrame > 0 && oldFrame !== newFrame) { current.h *= newFrame / oldFrame; applyView(); saveView(); }   // 틀만 커졌을 때 내용이 따라 커 보이지 않게 배율을 유지   // 직접 옮기지 않았다면 새 내용에 맞춰 다시 맞춤
      lastSvg = fresh.innerHTML;
      bind();
      syncSpeed();
      if (IS_POPUP) { var ph = popupHome(); if (untouched) { home = ph; current = { x: ph.x, y: ph.y, w: ph.w, h: ph.h }; applyView(); } else home = ph; }
    }
    swapText(doc, '.dgm-head .chip');
    syncNote(doc, '.dgm-card > .dgm-wait');   // "상태를 읽는 중" 안내는 읽고 나면 없앤다
    syncNote(doc, '.dgm-card > .warn');
    swapText(doc, '#term');
    swapText(doc, '.sigpath');
    syncClearLink(doc);
    var next = fresh.getAttribute('data-refresh') || '';   // 빈 문자열 = 더 읽을 것이 없다(null 은 실패를 뜻한다)
    if (next) svg.setAttribute('data-refresh', next); else svg.removeAttribute('data-refresh');
    // 작업이 끝났거나 사용자가 직접 눌렀다면 아래 패널(탭, VM 표, 컨테이너·Pod 목록)도 최신으로. 입력 중이면 건드리지 않는다.
    if (force || !next) {
      var panel = document.getElementById('panel');
      var freshPanel = doc.getElementById('panel');
      if (panel && freshPanel && (force || !formHasFocus(panel)) && panel.innerHTML !== freshPanel.innerHTML) panel.innerHTML = freshPanel.innerHTML;
    }
    return next;
  }

  // "선택 해제" 링크는 선택 상태에 따라 있다가 없어진다(나머지 버튼은 그대로 둔다).
  function syncClearLink(doc) {
    var bar = document.querySelector('.zoombar'), nowLink = document.querySelector('.zoombar .clearsel'), nextLink = doc.querySelector('.zoombar .clearsel');
    if (!bar) return;
    if (nextLink && nowLink) nowLink.setAttribute('href', nextLink.getAttribute('href'));
    else if (nextLink) bar.insertBefore(nextLink.cloneNode(true), bar.firstChild);
    else if (nowLink) nowLink.remove();
  }

  // 새 창은 작업을 시작한 쪽(본 화면)을 모르므로, 할 일이 없어 보여도 계속 다시 읽는다.
  var POPUP_IDLE_MS = 4000;
  var popupUrl = location.pathname + location.search;   // 새 창에서 마지막으로 보던 화면(선택 상태 유지)

  function schedule(next) {
    clearTimeout(pollTimer);
    if (next) pollTimer = setTimeout(function () { loadPage(next, { quiet: true }); }, POLL_MS);
    else if (IS_POPUP) pollTimer = setTimeout(function () { loadPage(popupUrl, { quiet: true }); }, POPUP_IDLE_MS);
  }

  // 페이지를 새로 열지 않고 주소(탭·선택)나 폼 전송 결과만 받아 와 바꾼다 → 스크롤이 움직이지 않는다.
  function loadPage(url, options) {
    options = options || {};
    var ticket = ++loading;
    var init = { cache: 'no-store', credentials: 'same-origin' };
    if (options.body) { init.method = 'POST'; init.body = options.body; }
    return fetch(url, init)
      .then(function (r) { return r.text().then(function (html) { return { html: html, url: r.url }; }); })
      .then(function (res) {
        if (ticket !== loading) return;      // 더 나중 요청이 있으면 이 결과는 버린다
        var doc = new DOMParser().parseFromString(res.html, 'text/html');
        var next = applyDoc(doc, !options.quiet);
        if (next === null) {                 // 올바른 화면이 아니면(404 등) 그냥 그 주소를 연다
          if (!options.quiet) location.href = options.body ? '/integrated' : url;
          return;
        }
        // 새 창은 주소를 바꾸지 않는다(popup=1 이 빠지면 새로고침 때 전체 화면이 떠 버린다).
        if (IS_POPUP) popupUrl = res.url;
        else if (options.history === 'push') history.pushState(null, '', res.url);
        else if (options.history === 'replace') history.replaceState(null, '', res.url);
        // 새 창에서 시작한 작업은 본 화면에도 알려서 터미널이 따라오게 한다.
        if (IS_POPUP && options.body) { try { localStorage.setItem(KICK_KEY, String(Date.now())); } catch (e) { /* 무시 */ } }
        schedule(next);
      })
      .catch(function () {
        if (options.quiet) { pollTimer = setTimeout(function () { loadPage(url, options); }, POLL_MS * 2); }
        else location.href = url;           // 받아 오지 못하면 평소처럼 페이지를 연다
      });
  }

  function sameApp(href) {
    try { var u = new URL(href, location.href); return u.origin === location.origin && u.pathname === '/integrated'; } catch (e) { return false; }
  }

  document.addEventListener('click', function (event) {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    var link = event.target.closest && event.target.closest('a');
    // 구성도(SVG) 안의 <a> 는 link.href 가 문자열이 아니라 SVGAnimatedString 이라서 속성 값을 읽어야 한다.
    var href = link && link.getAttribute('href');
    if (!href || !sameApp(href)) return;
    if (!link.closest('.tabs2, #dgm-svg, .zoombar')) return;
    event.preventDefault();
    loadPage(new URL(href, location.href).href, { history: 'push' });
  });

  document.addEventListener('submit', function (event) {
    var form = event.target;
    if (!form || form.method.toLowerCase() !== 'post' || !sameApp(form.action) && !/^\/integrated\//.test(new URL(form.action, location.href).pathname)) return;
    if (!form.closest(IS_POPUP ? '#panel, #term, #vm-pop' : '#panel, #term')) return;
    if (IS_POPUP && form.closest('#vm-pop')) document.getElementById('vm-pop').hidden = true;
    event.preventDefault();
    loadPage(form.action, { body: new URLSearchParams(new FormData(form)), history: 'replace' });
  });

  window.addEventListener('popstate', function () { loadPage(location.href, {}); });
  window.addEventListener('storage', function (event) {
    if (!IS_POPUP && event.key === KICK_KEY) loadPage(location.href, { quiet: true });
  });

  schedule(svg.getAttribute('data-refresh'));
})();

// 안내 토스트는 한 번만: 주소에 남은 notice 를 지워서 새로고침해도 다시 뜨지 않게 한다.
(function () {
  try {
    var url = new URL(window.location.href);
    if (url.searchParams.has('notice')) {
      url.searchParams.delete('notice');
      history.replaceState(null, '', url.pathname + url.search + url.hash);
    }
  } catch (e) { /* 무시 */ }
})();

// ── VM 사양 변경 팝업: 화면을 막지 않고(모달 아님) 옮길 수 있게 떠 있다 ──
(function () {
  var pop = document.getElementById('vm-pop'), svgEl = document.getElementById('dgm-svg');
  if (!pop || !svgEl) return;
  var data = document.getElementById('vp-data');
  function field(id) { return document.getElementById(id); }
  function flavorOf(vm) {
    var li = data && data.querySelector('li[data-vm="' + (window.CSS && CSS.escape ? CSS.escape(vm) : vm) + '"]');
    return li ? li.getAttribute('data-flavor') : null;
  }
  function open(vm, anchor) {
    var flavor = flavorOf(vm);
    if (flavor === null) return;                                   // 아직 만드는 중인 자리표시 VM 은 바꿀 수 없다
    var m = /c(\d+)-(\d+)m-(\d+)g(?:-p(\d+))?/.exec(flavor) || [];
    field('vp-name').value = vm;
    field('vp-title').textContent = vm + ' 사양 변경';
    field('vp-vcpus').value = m[1] || '2';
    field('vp-ram').value = m[2] || '2048';
    field('vp-disk').value = m[3] || '10';
    field('vp-limit').value = m[4] || '';
    pop.hidden = false;
    var box = anchor.getBoundingClientRect(), w = pop.offsetWidth, h = pop.offsetHeight;
    var left = box.right + 10, top = box.top;
    if (left + w > window.innerWidth - 8) left = Math.max(8, box.left - w - 10);
    if (top + h > window.innerHeight - 8) top = Math.max(8, window.innerHeight - h - 8);
    pop.style.left = left + 'px'; pop.style.top = top + 'px';
  }
  svgEl.addEventListener('click', function (event) {
    var gear = event.target.closest && event.target.closest('.gear');
    if (!gear) return;
    event.preventDefault(); event.stopPropagation();
    open(gear.getAttribute('data-vm').replace(/^vm-/, ''), gear.querySelector('rect'));
  });
  field('vp-close').addEventListener('click', function () { pop.hidden = true; });
  document.addEventListener('keydown', function (event) { if (event.key === 'Escape') pop.hidden = true; });
  // 제목줄을 끌어 옮긴다
  var head = pop.querySelector('.vp-head'), moving = null;
  head.addEventListener('pointerdown', function (event) {
    if (event.target.closest('button')) return;
    var r = pop.getBoundingClientRect();
    moving = { id: event.pointerId, dx: event.clientX - r.left, dy: event.clientY - r.top };
    head.setPointerCapture(event.pointerId);
  });
  head.addEventListener('pointermove', function (event) {
    if (!moving || event.pointerId !== moving.id) return;
    pop.style.left = Math.max(0, Math.min(window.innerWidth - 60, event.clientX - moving.dx)) + 'px';
    pop.style.top = Math.max(0, Math.min(window.innerHeight - 40, event.clientY - moving.dy)) + 'px';
  });
  head.addEventListener('pointerup', function () { moving = null; });
})();

// ── 새 창: 구성도만 별도 창으로 띄우면 본 화면에서는 구성도를 감추고 터미널·탭만 남긴다 ─────────
(function () {
  var ALIVE = 'cic-dgm-popup-alive', root = document.documentElement;
  var btn = document.getElementById('dgm-pop');
  var popup = /[?&]popup=1(&|$)/.test(location.search);
  // 새 창(창 이름이 cic-diagram)이 어떤 이유로든 일반 주소로 이동했으면 구성도 전용 화면으로 되돌린다.
  if (!popup && window.name === 'cic-diagram') {
    location.replace(location.pathname + (location.search ? location.search + '&' : '?') + 'popup=1');
    return;
  }
  if (popup) {
    root.classList.add('popup');
    document.title = '구성도 · 클라우드 인프라 구축 센터';
    var beat = function () { try { localStorage.setItem(ALIVE, String(Date.now())); } catch (e) { /* 무시 */ } };
    beat(); setInterval(beat, 1000);
    window.addEventListener('pagehide', function () { try { localStorage.removeItem(ALIVE); } catch (e) { /* 무시 */ } });
    if (btn) { btn.hidden = false; btn.textContent = '↙ 본 화면으로 돌아가기'; btn.onclick = function () { window.close(); }; }
    return;
  }
  function sync() {
    var t = 0;
    try { t = parseInt(localStorage.getItem(ALIVE) || '0', 10) || 0; } catch (e) { /* 무시 */ }
    var out = Date.now() - t < 3000;
    root.classList.toggle('dgm-out', out);
    if (btn) btn.textContent = out ? '↗ 새 창 보기' : '↗ 새 창으로';
  }
  if (btn) {
    btn.hidden = false;
    btn.onclick = function () {
      var w = window.open('/integrated?popup=1', 'cic-diagram', 'popup=yes,width=1500,height=950');
      if (w) { try { localStorage.setItem(ALIVE, String(Date.now())); } catch (e) { /* 무시 */ } sync(); w.focus(); }
      else btn.textContent = '팝업이 막혔습니다. 허용해 주세요';
    };
  }
  window.addEventListener('storage', function (e) { if (e.key === ALIVE) sync(); });
  setInterval(sync, 1000);
  sync();
})();
