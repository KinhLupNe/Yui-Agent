// Yui's command bar. States: idle (typing or speaking), working (Yui runs
// the request), done / failed (the result shows, then the bar fades out).
// Voice: while the bar is open (and while Yui works) Yui listens; the wave
// moves with the voice, the words appear as they are heard, and the
// sentence is sent when the user stops. Said while Yui works, it cuts in.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const bar = document.getElementById("bar");
const form = document.getElementById("form");
const input = document.getElementById("input");
const hint = document.getElementById("hint");
const status = document.getElementById("status");
const mic = document.getElementById("mic");
const bars = [...document.querySelectorAll("#wave i")];
const tool = document.getElementById("tool");
const job = document.getElementById("job");

// Live mode (design 8): one conversation with Yui, who hears, sees the
// screen and works. "fallback": speak or type a request, yui ask runs it.
let mode = "live";
// Live: hide the bar after this long with nothing said or done.
const LIVE_QUIET_MS = 20000;
let quietTimer = null;
let liveWorking = false;
// Live in turns ("giả live"): the same talk, another way inside.
let turns = false;

let state = "idle";
let fadeTimer = null;
let voice = true;
// The text in the box came from the voice (typing takes it over).
let voiceOwned = false;
// Conversation: after a spoken request is done the bar keeps listening a
// while, and a follow-up goes with the request before it.
const FOLLOW_UP_MS = 15000;
let lastRequest = "";
let lastByVoice = false;

function placeholder() {
  if (mode === "live") {
    const how = turns ? "Giả live" : "Live";
    input.placeholder = voice ? `${how}: cứ nói chuyện với Yui, hoặc gõ...` : `${how}: gõ để nói với Yui...`;
  } else {
    input.placeholder = voice ? "Nói hoặc gõ để nhờ Yui..." : "Nhờ Yui làm gì đó...";
  }
}

function setVoice(on) {
  voice = on;
  bar.classList.toggle("voice", on);
  mic.setAttribute("aria-pressed", String(on));
  placeholder();
  if (!on) wave([0, 0, 0, 0], false);
}

function setState(next) {
  state = next;
  bar.className = `bar ${next}${voice ? " voice" : ""}`;
  input.readOnly = next !== "idle";
  hint.textContent = next === "working" ? "Esc 2 lần hoặc nói \u201cdừng lại\u201d" : "Enter";
}

function show(text, error = false) {
  status.textContent = text;
  status.classList.toggle("error", error);
}

function reset() {
  clearTimeout(fadeTimer);
  bar.classList.remove("fading");
  setState("idle");
  input.value = "";
  voiceOwned = false;
  show("");
  input.focus();
}

function hideBar() {
  invoke("hide").then(reset);
}

function fadeOut(ms) {
  clearTimeout(fadeTimer);
  fadeTimer = setTimeout(() => {
    bar.classList.add("fading");
    setTimeout(hideBar, 180);
  }, ms);
}

async function send(text, byVoice = false, before = null) {
  setState("working");
  show("Đang nghĩ...");
  lastRequest = text;
  lastByVoice = byVoice;
  try {
    await invoke("submit", { text, before });
  } catch (err) {
    setState("idle");
    show(String(err), true);
  }
}

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  const text = input.value.trim();
  if (!text) return;
  if (mode === "live") {
    try {
      await invoke("live_text", { text });
      input.value = "";
      voiceOwned = false;
      show(`🗣 ${text}`);
      liveQuiet();
    } catch (err) {
      show(String(err), true);
    }
    return;
  }
  if (state !== "idle") return;
  send(text);
});

input.addEventListener("input", () => {
  voiceOwned = false;
});

mic.addEventListener("click", async () => {
  setVoice(await invoke("toggle_voice"));
  if (state === "idle") input.focus();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && state !== "working") {
    e.preventDefault();
    hideBar();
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
    if (lastByVoice && voice) {
      show(`${status.textContent} · Cần gì nữa cứ nói tiếp`);
      fadeOut(FOLLOW_UP_MS);
    } else {
      fadeOut(3500);
    }
  } else {
    setState("failed");
    status.classList.add("error");
    fadeOut(8000);
  }
});

// The user talked over Yui: the new request runs now.
listen("yui-restart", ({ payload }) => {
  clearTimeout(fadeTimer);
  setState("working");
  input.value = payload;
  lastRequest = String(payload);
  lastByVoice = true;
  show("↪ Làm theo câu mới...");
});

// A one-off message when the bar starts (which hotkey opens it).
listen("bar-notice", ({ payload }) => {
  if (state !== "idle") return;
  show(String(payload));
  input.focus();
});

listen("bar-open", async () => {
  if (state !== "working") reset();
  setVoice(await invoke("listen", { on: true }));
  mode = await invoke("voice_mode");
  if (mode === "live") {
    tool.textContent = "";
    placeholder();
    liveQuiet();
  }
});

window.addEventListener("blur", () => {
  if (state === "idle" && !input.value) hideBar();
});

// ---- Voice ----

function wave(b, speaking) {
  bars.forEach((el, i) => {
    // A floor so the bars never vanish; the middle two a little taller.
    const v = Math.max(0.12, Math.min(1, b[i] * (i === 1 || i === 2 ? 1.15 : 0.95)));
    el.style.transform = `scaleY(${v.toFixed(3)})`;
  });
  bar.classList.toggle("speaking", speaking);
}

listen("voice-state", ({ payload }) => setVoice(payload));

listen("voice-level", ({ payload }) => {
  if (voice) wave(payload.b, payload.s);
});

listen("voice-start", () => {
  if (mode === "live") {
    clearTimeout(fadeTimer);
    bar.classList.remove("fading");
    // A new sentence: the last one heard leaves the box (typed text stays).
    if (voiceOwned) input.value = "";
    liveQuiet();
    return;
  }
  if (state === "idle" && (!input.value || voiceOwned)) {
    show("🎤 Đang nghe...");
  }
});

listen("voice-interim", ({ payload }) => {
  const text = String(payload);
  if (mode === "live") {
    if (input.value && !voiceOwned && document.activeElement === input) return;
    input.value = text;
    voiceOwned = true;
    input.scrollLeft = input.scrollWidth;
    liveQuiet();
    return;
  }
  if (state === "idle") {
    if (input.value && !voiceOwned) return; // the user is typing
    input.value = text;
    voiceOwned = true;
    input.scrollLeft = input.scrollWidth;
    show("🎤 Đang nghe...");
  } else if (state === "working") {
    show(`🎤 ${text}`);
  } else if (lastByVoice) {
    // Done, and the user goes on talking: hold the bar open.
    clearTimeout(fadeTimer);
    bar.classList.remove("fading");
    show(`🎤 ${text}`);
  }
});

listen("voice-final", async ({ payload }) => {
  const text = String(payload).trim();
  if (!text) return;
  if (state === "working") {
    show(`↪ Chen ngang: ${text}`);
    try {
      const stopOnly = await invoke("barge", { text });
      if (stopOnly) show("■ Đã dừng theo lời bạn");
    } catch (err) {
      show(String(err), true);
    }
    return;
  }
  // A follow-up while the last result still shows: same conversation.
  const followUp = (state === "done" || state === "failed") && lastByVoice ? lastRequest : null;
  if (state === "done" || state === "failed") reset();
  if (input.value && !voiceOwned) return; // typed text wins
  input.value = text;
  voiceOwned = true;
  send(text, true, followUp);
});

listen("voice-none", () => {
  if (state === "idle" && status.textContent.startsWith("🎤")) show("");
  if ((state === "done" || state === "failed") && status.textContent.startsWith("🎤")) {
    show("Cần gì nữa cứ nói tiếp");
    fadeOut(FOLLOW_UP_MS);
  }
});

listen("voice-note", ({ payload }) => {
  if (state !== "idle") return;
  const text = String(payload);
  if (text === "micro sẵn sàng") return;
  show(`ℹ ${text}`);
});

listen("voice-error", ({ payload }) => {
  if (state === "idle") show(`🎤 ${payload}`, true);
});

placeholder();

// ---- Live ----

// Hide the bar when the conversation goes quiet (Yui keeps the session a
// few minutes, so speaking after Ctrl+Alt+Y goes on where it was).
function liveQuiet() {
  clearTimeout(quietTimer);
  quietTimer = setTimeout(() => {
    if (mode === "live" && !liveWorking && !bar.classList.contains("speaking")) {
      bar.classList.add("fading");
      setTimeout(() => invoke("hide").then(() => {
        bar.classList.remove("fading");
        reset();
      }), 180);
    } else {
      liveQuiet();
    }
  }, LIVE_QUIET_MS);
}

listen("voice-mode", ({ payload }) => {
  mode = String(payload);
  placeholder();
  if (mode === "fallback") {
    tool.textContent = "";
    if (state === "idle") show("ℹ Chưa dùng được Live, Yui chuyển về cách nói từng lệnh");
  }
});

listen("talk-turns", ({ payload }) => {
  turns = Boolean(payload);
  placeholder();
});

listen("live-user", ({ payload }) => {
  input.value = String(payload);
  voiceOwned = true;
  liveQuiet();
});

listen("live-yui", ({ payload }) => {
  show(`💬 ${payload}`);
  liveQuiet();
});

listen("live-job", ({ payload }) => {
  job.textContent = String(payload);
});

listen("live-tool", ({ payload }) => {
  tool.textContent = String(payload);
  liveQuiet();
});

listen("live-working", ({ payload }) => {
  liveWorking = Boolean(payload);
  clearTimeout(fadeTimer);
  bar.classList.remove("fading");
  setState(liveWorking ? "working" : "idle");
  input.readOnly = false;
  if (!liveWorking) liveQuiet();
});
