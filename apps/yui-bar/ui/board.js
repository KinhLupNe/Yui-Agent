// The drawing board (design 7.3): the picture comes from the bar, which
// owns the board and draws it with the same renderer as the screen overlay.
// Here the person draws with the mouse; each stroke goes to the bar as a
// Yui draw line in board units (1600 x 1000).
"use strict";

const T = window.__TAURI__;
const invoke = T.core.invoke;
const W = 1600;
const H = 1000;
const MAX_POINTS = 400;

const $ = (id) => document.getElementById(id);
const paper = $("paper");
const view = $("view");
const ink = $("ink");
const ctx = ink.getContext("2d");

const state = {
  tool: "pen",
  color: "accent",
  picked: false,
  copied: false,
  points: null,
  name: null,
  dirty: false,
  pending: false,
  again: false,
};

const COLORS = {
  accent: "#8b5cf6",
  red: "#ef4444",
  yellow: "#f59e0b",
  green: "#22c55e",
  blue: "#3b82f6",
  white: "#ffffff",
};

function status(text) {
  $("status").textContent = text;
}

// ---- layout: the paper keeps the board's shape and fills the window

function layout() {
  const stage = $("stage").getBoundingClientRect();
  const k = Math.min((stage.width - 20) / W, (stage.height - 20) / H);
  paper.style.width = `${Math.floor(W * k)}px`;
  paper.style.height = `${Math.floor(H * k)}px`;
  const dpr = window.devicePixelRatio || 1;
  const r = paper.getBoundingClientRect();
  ink.width = Math.round(r.width * dpr);
  ink.height = Math.round(r.height * dpr);
  report();
  refresh();
}

/// Tell the bar where the paper is, so Yui's drawings land on it.
function report() {
  const r = paper.getBoundingClientRect();
  invoke("board_view", { x: r.left, y: r.top, w: r.width, h: r.height }).catch(() => {});
}

async function refresh() {
  // One picture at a time; a change during it asks for one more.
  if (state.pending) {
    state.again = true;
    return;
  }
  state.pending = true;
  try {
    const r = paper.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    view.src = await invoke("board_image", {
      w: Math.round(r.width * dpr),
      h: Math.round(r.height * dpr),
      scale: dpr,
    });
  } catch (e) {
    status(`Không vẽ được bảng: ${e}`);
  } finally {
    state.pending = false;
    if (state.again) {
      state.again = false;
      refresh();
    }
  }
}

function showInfo(i) {
  state.name = i.name;
  state.dirty = i.dirty;
  const sel = $("files");
  const keep = sel.value;
  sel.replaceChildren(new Option("Mở bảng…", ""));
  for (const f of i.files) sel.append(new Option(f, f));
  sel.value = keep && i.files.includes(keep) ? keep : "";
  const name = i.name ? `“${i.name}”` : "Bảng chưa lưu";
  status(`${name}${i.dirty ? " (chưa lưu thay đổi)" : ""} · ${i.count} hình`);
  document.title = `Yui: bảng vẽ ${i.name ? "· " + i.name : ""}${i.dirty ? " *" : ""}`;
}

// ---- drawing with the mouse

function unit(e) {
  const r = ink.getBoundingClientRect();
  return [
    Math.round(((e.clientX - r.left) / r.width) * W),
    Math.round(((e.clientY - r.top) / r.height) * H),
  ];
}

function preview() {
  const pts = state.points;
  ctx.clearRect(0, 0, ink.width, ink.height);
  if (!pts || pts.length < 1) return;
  const k = ink.width / W;
  ctx.save();
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  if (state.tool === "marker") {
    ctx.strokeStyle = COLORS[state.color === "accent" ? "yellow" : state.color];
    ctx.globalAlpha = 0.38;
    ctx.lineWidth = 16 * k;
  } else if (state.tool === "eraser") {
    ctx.strokeStyle = "rgba(255,255,255,0.5)";
    ctx.setLineDash([6, 6]);
    ctx.lineWidth = 2 * (window.devicePixelRatio || 1);
  } else if (state.tool === "select") {
    ctx.strokeStyle = "#e6e9ef";
    ctx.setLineDash([8, 6]);
    ctx.lineWidth = 1.5 * (window.devicePixelRatio || 1);
  } else {
    ctx.strokeStyle = COLORS[state.color];
    ctx.lineWidth = 3 * (window.devicePixelRatio || 1);
  }
  ctx.beginPath();
  pts.forEach(([x, y], i) => (i ? ctx.lineTo(x * k, y * k) : ctx.moveTo(x * k, y * k)));
  if (state.tool === "select") ctx.closePath();
  ctx.stroke();
  ctx.restore();
}

/// Points as "X Y DX DY ...", at most MAX_POINTS, near points dropped.
function path(pts) {
  let keep = [pts[0]];
  for (const p of pts.slice(1)) {
    const l = keep[keep.length - 1];
    if (Math.hypot(p[0] - l[0], p[1] - l[1]) >= 3) keep.push(p);
  }
  if (keep.length === 1) keep.push([keep[0][0] + 1, keep[0][1]]);
  while (keep.length > MAX_POINTS) keep = keep.filter((_, i) => i % 2 === 0 || i === keep.length - 1);
  const out = [`${keep[0][0]} ${keep[0][1]}`];
  for (let i = 1; i < keep.length; i++) {
    out.push(`${keep[i][0] - keep[i - 1][0]} ${keep[i][1] - keep[i - 1][1]}`);
  }
  return out.join(" ");
}

async function send(line) {
  try {
    const r = await invoke("board_user", { line });
    return r;
  } catch (e) {
    status(`Lỗi: ${e}`);
    return null;
  }
}

function pickTool(tool) {
  state.tool = tool;
  for (const b of document.querySelectorAll("[data-tool]")) b.classList.toggle("on", b.dataset.tool === tool);
  ink.style.cursor = tool === "paste" ? "copy" : "crosshair";
}

function setPicked(on) {
  state.picked = on;
  $("copy").disabled = !on;
  $("cut").disabled = !on;
}

function setCopied(on) {
  state.copied = on;
  $("pasteTool").disabled = !on;
}

ink.addEventListener("pointerdown", async (e) => {
  if (e.button !== 0) return;
  const p = unit(e);
  if (state.tool === "paste") {
    const r = await send(`paste ${p[0]} ${p[1]}`);
    if (r) status(r);
    return;
  }
  ink.setPointerCapture(e.pointerId);
  state.points = [p];
  preview();
});

ink.addEventListener("pointermove", (e) => {
  if (!state.points) return;
  for (const ev of e.getCoalescedEvents ? e.getCoalescedEvents() : [e]) state.points.push(unit(ev));
  preview();
});

async function finish() {
  const pts = state.points;
  state.points = null;
  if (!pts) return;
  const tool = state.tool;
  let line = null;
  if (tool === "pen" || tool === "marker") {
    const color = tool === "marker" && state.color === "accent" ? "" : ` ${state.color}`;
    line = `${tool} ${path(pts)}${color}`;
  } else if (tool === "eraser") {
    line = `eraser ${path(pts)}`;
  } else if (tool === "select") {
    if (pts.length < 4) {
      preview();
      return;
    }
    line = `select ${path(pts)}`;
  }
  if (!line) return;
  const r = await send(line);
  // The preview stays until the new picture is in, so nothing blinks.
  if (tool !== "select") {
    view.addEventListener("load", () => ctx.clearRect(0, 0, ink.width, ink.height), { once: true });
  }
  if (r && tool === "select") {
    const got = r.startsWith("đã chọn");
    setPicked(got);
    status(got ? `${r}: bấm Chép hoặc Cắt` : r);
    if (!got) setTimeout(() => ctx.clearRect(0, 0, ink.width, ink.height), 600);
  } else if (r && tool === "eraser") {
    status(r);
  }
}

ink.addEventListener("pointerup", finish);
ink.addEventListener("pointercancel", finish);

async function copyOrCut(verb) {
  if (!state.picked) return;
  const r = await send(verb);
  if (r) {
    status(`${r}: chọn Dán rồi bấm vào chỗ muốn dán`);
    setCopied(true);
    pickTool("paste");
  }
  ctx.clearRect(0, 0, ink.width, ink.height);
  if (verb === "cut") setPicked(false);
}

// ---- save and open

function askName() {
  const dlg = $("saveDlg");
  $("saveName").value = state.name || `Bảng ${new Date().toLocaleDateString("vi-VN").replaceAll("/", "-")}`;
  dlg.showModal();
  $("saveName").select();
}

$("saveDlg").addEventListener("close", async () => {
  if ($("saveDlg").returnValue !== "ok") return;
  const name = $("saveName").value.trim();
  if (!name) return;
  try {
    status(await invoke("board_save", { name }));
  } catch (e) {
    status(`Lỗi: ${e}`);
  }
});

$("files").addEventListener("change", async () => {
  const name = $("files").value;
  if (!name) return;
  if (state.dirty && !confirm("Bảng hiện tại chưa lưu. Vẫn mở bảng khác?")) {
    $("files").value = "";
    return;
  }
  try {
    status(await invoke("board_open", { name }));
  } catch (e) {
    status(`Lỗi: ${e}`);
  }
});

// ---- wiring

for (const b of document.querySelectorAll("[data-tool]")) b.addEventListener("click", () => pickTool(b.dataset.tool));
for (const b of document.querySelectorAll("[data-color]")) {
  b.addEventListener("click", () => {
    state.color = b.dataset.color;
    for (const o of document.querySelectorAll("[data-color]")) o.classList.toggle("on", o === b);
  });
}
$("copy").addEventListener("click", () => copyOrCut("copy"));
$("cut").addEventListener("click", () => copyOrCut("cut"));
$("save").addEventListener("click", askName);
$("clear").addEventListener("click", async () => {
  if (confirm("Xoá hết mọi thứ trên bảng?")) status((await send("clear")) || "");
});
$("new").addEventListener("click", async () => {
  if (state.dirty && !confirm("Bảng hiện tại chưa lưu. Vẫn mở bảng mới?")) return;
  await invoke("board_new");
  setPicked(false);
  setCopied(false);
});

window.addEventListener("keydown", (e) => {
  if ($("saveDlg").open) return;
  const k = e.key.toLowerCase();
  if (e.ctrlKey && e.shiftKey && k === "s") {
    e.preventDefault();
    askName();
  } else if (e.ctrlKey && k === "s") {
    e.preventDefault();
    if (state.name) invoke("board_save", { name: state.name }).then(status, (x) => status(`Lỗi: ${x}`));
    else askName();
  } else if (e.ctrlKey && k === "o") {
    e.preventDefault();
    $("files").focus();
    $("files").showPicker?.();
  } else if (e.ctrlKey && k === "c") copyOrCut("copy");
  else if (e.ctrlKey && k === "x") copyOrCut("cut");
  else if (e.ctrlKey && k === "v" && state.copied) pickTool("paste");
  else if (k === "delete" && state.picked) copyOrCut("cut");
  else if (!e.ctrlKey && !e.altKey) {
    const tool = { p: "pen", h: "marker", e: "eraser", s: "select" }[k];
    if (tool) pickTool(tool);
  }
});

window.addEventListener("resize", layout);
// The window moves without a resize: keep the bar's idea of where the
// paper is fresh.
setInterval(report, 1000);
window.addEventListener("pagehide", () => invoke("board_closed").catch(() => {}));

T.event.listen("board-changed", (ev) => {
  showInfo(ev.payload);
  refresh();
});

// Yui is drawing: only the picture changes.
T.event.listen("board-frame", refresh);

window.addEventListener("DOMContentLoaded", async () => {
  layout();
  try {
    showInfo(await invoke("board_info"));
  } catch (e) {
    status(`Lỗi: ${e}`);
  }
});
