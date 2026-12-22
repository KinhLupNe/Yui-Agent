// The flow-log viewer: reads %LOCALAPPDATA%\Yui\logs\live-*.jsonl through
// the bar's trace_list / trace_read commands and draws every hop as an
// arrow between the parts of Yui (docs/nhat-ky-yui.md).
"use strict";

const invoke = window.__TAURI__.core.invoke;

const LANES = [
  ["user", "Bạn"],
  ["mic", "Micro"],
  ["bar", "Thanh Yui"],
  ["core", "Lõi Yui"],
  ["live", "Gemini Live"],
  ["hands", "Tay"],
  ["vision", "Mắt (model ảnh)"],
  ["screen", "Màn hình"],
  ["overlay", "Lớp vẽ"],
  ["input", "Chuột/phím"],
  ["memory", "Bộ nhớ"],
  ["task", "Việc nền"],
];
const LANE_INDEX = Object.fromEntries(LANES.map(([k], i) => [k, i]));
const MAX_ROWS = 3000;

const $ = (id) => document.getElementById(id);
const state = { file: "", offset: 0, events: [], timer: null };

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

function clock(wall) {
  const d = new Date(wall);
  const p = (n, w = 2) => String(n).padStart(w, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}.${p(d.getMilliseconds(), 3)}`;
}

function dur(ms) {
  if (ms === undefined || ms === null) return "";
  return ms >= 1000 ? `${(ms / 1000).toFixed(2)} s` : `${Math.round(ms)} ms`;
}

function size(b) {
  if (b === undefined || b === null) return "";
  if (b >= 1 << 20) return `${(b / (1 << 20)).toFixed(1)} MB`;
  if (b >= 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${b} B`;
}

function slow(ms) {
  if (ms === undefined || ms === null) return "";
  return ms > 1000 ? "slow" : ms > 300 ? "warn" : "";
}

// ---- reading

async function loadFiles() {
  const files = await invoke("trace_list");
  const sel = $("file");
  const keep = sel.value;
  sel.replaceChildren();
  for (const f of files) {
    const ms = Number((f.name.match(/-(\d+)\.jsonl$/) || [])[1]);
    const when = ms ? new Date(ms).toLocaleString("vi-VN") : f.name;
    const o = el("option", "", `${when} (${size(f.size)})`);
    o.value = f.name;
    sel.append(o);
  }
  if (!files.length) {
    const o = el("option", "", "Chưa có nhật ký nào: mở Yui và nói/gõ một câu");
    o.value = "";
    sel.append(o);
  }
  if (keep && files.some((f) => f.name === keep)) sel.value = keep;
  return files;
}

async function openFile(name) {
  state.file = name;
  state.offset = 0;
  state.events = [];
  $("rows").replaceChildren();
  await pull();
}

async function pull() {
  if (!state.file) {
    render();
    return;
  }
  let text = "";
  try {
    text = await invoke("trace_read", { name: state.file, from: state.offset });
  } catch (e) {
    return;
  }
  if (!text) return;
  state.offset += new TextEncoder().encode(text).length;
  for (const line of text.split("\n")) {
    if (!line.trim()) continue;
    try {
      state.events.push(JSON.parse(line));
    } catch (e) {
      /* a broken line is skipped */
    }
  }
  render();
}

// ---- the per-turn summary

function summarize(events) {
  const turns = new Map();
  for (const e of events) {
    if (!e.turn) continue;
    let t = turns.get(e.turn);
    if (!t) {
      t = { n: e.turn, wall: e.wall - (e.since_turn || 0), said: "", marks: {}, vision: [], end: 0 };
      turns.set(e.turn, t);
    }
    const at = e.since_turn || 0;
    t.end = Math.max(t.end, at);
    const mark = (k) => {
      if (t.marks[k] === undefined) t.marks[k] = at;
    };
    if (e.kind === "gõ chữ") t.said = e.info;
    if (e.kind === "nghe được (chốt)") t.said = (t.said ? t.said + " " : "") + e.info;
    if (e.kind === "ngừng nói (VAD)") mark("stop");
    if (e.kind === "chữ nghe được đầu tiên") mark("heard");
    if (e.kind === "Yui bắt đầu trả lời") mark("said");
    if (e.kind.startsWith("gọi tool")) mark("call");
    if (e.from === "hands" && e.to === "core" && e.kind.includes(" xong (")) mark("done");
    if (e.kind === "Yui xong lượt" || e.kind === "Yui bị ngắt lời") mark("turn");
    if (e.from === "vision" && e.ms) t.vision.push(e.ms);
  }
  return [...turns.values()];
}

const MARKS = [
  ["stop", "Ngừng nói", "m-stop"],
  ["heard", "Nghe chữ đầu", "m-heard"],
  ["said", "Yui trả lời", "m-said"],
  ["call", "Gọi tool", "m-call"],
  ["done", "Tool xong", "m-done"],
  ["turn", "Xong lượt", "m-turn"],
];

function renderTurns(turns) {
  const body = $("turns").querySelector("tbody");
  body.replaceChildren();
  for (const t of turns.slice().reverse()) {
    const tr = el("tr");
    tr.dataset.turn = t.n;
    if (String(t.n) === $("turn").value) tr.className = "picked";
    tr.append(el("td", "num", t.n), el("td", "mono", clock(t.wall)), el("td", "said", t.said || "(giọng nói)"));
    for (const [k] of MARKS) {
      const v = t.marks[k];
      tr.append(el("td", `mono ${v === undefined ? "none" : ""}`, v === undefined ? "–" : dur(v)));
    }
    const vis = t.vision.length ? `${t.vision.length} lần, ${t.vision.map(dur).join(" + ")}` : "–";
    tr.append(el("td", "mono", vis));
    // A waterfall: each mark on one line from the turn's start.
    const bar = el("td", "wide");
    const track = el("div", "track");
    const span = Math.max(t.end, 1);
    for (const [k, label, cls] of MARKS) {
      const v = t.marks[k];
      if (v === undefined) continue;
      const m = el("i", `mark ${cls}`);
      m.style.left = `${(v / span) * 100}%`;
      m.title = `${label}: ${dur(v)}`;
      track.append(m);
    }
    const total = el("span", "total", dur(t.end));
    bar.append(track, total);
    tr.append(bar);
    tr.addEventListener("click", () => {
      $("turn").value = $("turn").value === String(t.n) ? "" : String(t.n);
      render();
    });
    body.append(tr);
  }
  // The turn picker.
  const sel = $("turn");
  const keep = sel.value;
  sel.replaceChildren(el("option", "", "Tất cả"));
  sel.firstChild.value = "";
  for (const t of turns.slice().reverse()) {
    const o = el("option", "", `Lượt ${t.n}: ${(t.said || "giọng nói").slice(0, 40)}`);
    o.value = String(t.n);
    sel.append(o);
  }
  sel.value = keep;
}

// ---- the flow chart

function renderLanes() {
  const head = $("lanes");
  head.replaceChildren(el("div", "c-time", "Giờ"), el("div", "c-gap", "+Δ"), el("div", "c-turn", "Lượt / từ đầu lượt"));
  const lanes = el("div", "c-lanes");
  for (const [k, name] of LANES) lanes.append(el("div", `lane-h l-${k}`, name));
  head.append(lanes, el("div", "c-info", "Nội dung"));
}

function shown(events) {
  const turn = $("turn").value;
  const q = $("find").value.trim().toLowerCase();
  const quiet = $("quiet").checked;
  return events.filter((e) => {
    if (turn && String(e.turn) !== turn) return false;
    if (quiet && e.kind === "gửi khung hình") return false;
    if (q && !`${e.kind} ${e.info || ""}`.toLowerCase().includes(q)) return false;
    return true;
  });
}

function row(e, prev) {
  const r = el("div", "row");
  const gap = prev ? e.t - prev.t : 0;
  r.append(
    el("div", "c-time mono", clock(e.wall)),
    el("div", `c-gap mono ${slow(gap)}`, prev ? `+${dur(gap)}` : ""),
    el("div", "c-turn mono", e.turn ? `${e.turn} · ${dur(e.since_turn)}` : "–"),
  );
  const lanes = el("div", "c-lanes");
  const a = LANE_INDEX[e.from] ?? 3;
  const b = LANE_INDEX[e.to] ?? 3;
  const n = LANES.length;
  const label = [e.kind, e.ms !== undefined ? dur(e.ms) : "", e.bytes !== undefined ? size(e.bytes) : ""]
    .filter(Boolean)
    .join(" · ");
  if (a === b) {
    const dot = el("div", `dot l-${e.from} ${slow(e.ms)}`);
    dot.style.left = `${((a + 0.5) / n) * 100}%`;
    const tag = el("span", `tag ${slow(e.ms)}`, label);
    tag.style.left = `${((a + 0.5) / n) * 100}%`;
    lanes.append(dot, tag);
  } else {
    const lo = Math.min(a, b);
    const hi = Math.max(a, b);
    const arrow = el("div", `arrow l-${e.from} ${a < b ? "right" : "left"} ${slow(e.ms)}`);
    arrow.style.left = `${((lo + 0.5) / n) * 100}%`;
    arrow.style.width = `${((hi - lo) / n) * 100}%`;
    arrow.append(el("span", `tag ${slow(e.ms)}`, label));
    lanes.append(arrow);
  }
  r.append(lanes);
  const info = el("div", "c-info", e.info || "");
  r.append(info);
  r.addEventListener("click", () => r.classList.toggle("open"));
  return r;
}

function renderRows(events) {
  const box = $("rows");
  const list = shown(events);
  const from = Math.max(0, list.length - MAX_ROWS);
  const frag = document.createDocumentFragment();
  if (from > 0) frag.append(el("div", "more", `… ${from} bước cũ hơn bị ẩn; chọn một lượt để xem hết`));
  for (let i = from; i < list.length; i++) frag.append(row(list[i], list[i - 1]));
  const flow = $("flowbox");
  const atEnd = flow.scrollTop + flow.clientHeight >= flow.scrollHeight - 40;
  box.replaceChildren(frag);
  if (atEnd && $("follow").checked) flow.scrollTop = flow.scrollHeight;
}

function render() {
  renderTurns(summarize(state.events));
  renderRows(state.events);
}

// ---- wiring

function follow() {
  clearInterval(state.timer);
  if ($("follow").checked) {
    state.timer = setInterval(async () => {
      const files = await loadFiles();
      // A new run started: follow it.
      if (files.length && files[0].name !== state.file && $("file").selectedIndex <= 1) {
        $("file").value = files[0].name;
        await openFile(files[0].name);
      } else {
        await pull();
      }
    }, 1000);
  }
}

window.addEventListener("DOMContentLoaded", async () => {
  renderLanes();
  const files = await loadFiles();
  if (files.length) await openFile(files[0].name);
  else render();
  $("file").addEventListener("change", () => openFile($("file").value));
  $("turn").addEventListener("change", render);
  $("find").addEventListener("input", render);
  $("quiet").addEventListener("change", render);
  $("follow").addEventListener("change", follow);
  $("reload").addEventListener("click", () => openFile($("file").value));
  follow();
});
