// Yui's command bar. States: idle (typing), working (Yui runs the
// request), done / failed (the result shows, then the bar fades out).
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const bar = document.getElementById("bar");
const form = document.getElementById("form");
const input = document.getElementById("input");
const hint = document.getElementById("hint");
const status = document.getElementById("status");

let state = "idle";
let fadeTimer = null;

function setState(next) {
  state = next;
  bar.className = `bar ${next}`;
  input.readOnly = next !== "idle";
  hint.textContent = next === "working" ? "Esc 2 lần để dừng" : "Enter";
}

function show(text, error = false) {
  status.textContent = text;
  status.classList.toggle("error", error);
}

function reset() {
  clearTimeout(fadeTimer);
  setState("idle");
  input.value = "";
  show("");
  input.focus();
}

function fadeOut(ms) {
  clearTimeout(fadeTimer);
  fadeTimer = setTimeout(() => {
    bar.classList.add("fading");
    setTimeout(() => invoke("hide").then(reset), 180);
  }, ms);
}

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (state !== "idle") return;
  const text = input.value.trim();
  if (!text) return;
  setState("working");
  show("Đang nghĩ...");
  try {
    await invoke("submit", { text });
  } catch (err) {
    setState("idle");
    show(String(err), true);
  }
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && state !== "working") {
    e.preventDefault();
    invoke("hide").then(reset);
  }
});

// A line from yui ask. Lines that matter are shown as they arrive.
listen("yui-line", ({ payload }) => {
  if (state !== "working") return;
  const text = payload.text.trim();
  if (text) show(text, payload.error && !text.startsWith("■"));
});

listen("yui-done", ({ payload }) => {
  if (payload.code === 0) {
    setState("done");
    if (!status.textContent.startsWith("✅")) show("✅ Xong");
    fadeOut(3500);
  } else {
    setState("failed");
    status.classList.add("error");
    fadeOut(8000);
  }
});

// A one-off message when the bar starts (which hotkey opens it).
listen("bar-notice", ({ payload }) => {
  if (state !== "idle") return;
  show(String(payload));
  input.focus();
});

listen("bar-open", () => {
  if (state !== "working") reset();
});

window.addEventListener("blur", () => {
  if (state === "idle" && !input.value) invoke("hide");
});
