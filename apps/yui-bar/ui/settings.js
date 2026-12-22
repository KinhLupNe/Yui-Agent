// Yui's settings window: reads and writes %LOCALAPPDATA%\Yui\settings.json
// through the bar. Keys are never shown, only how many Yui found.
"use strict";

const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
const FIELDS = ["voice_on_start", "show_in_capture", "start_with_windows"];

async function load() {
  const v = await invoke("settings_get");
  const s = v.settings;
  $("version").textContent = `bản ${v.version}`;
  $("hotkey").value = s.hotkey || "";
  $("hotkeyNow").textContent = v.hotkey_now
    ? `Đang dùng: ${v.hotkey_now}. Để trống để Yui tự chọn (Ctrl+Alt+Y, Win+Alt+Y hoặc Ctrl+Shift+Y).`
    : "Chưa đăng ký được phím nào: bấm icon Yui ở khay để mở thanh lệnh.";
  for (const f of FIELDS) $(f).checked = !!s[f];
  const talk = s.talk || (s.live === false ? "hold" : "live");
  for (const r of document.getElementsByName("talk")) r.checked = r.value === talk;
  $("draw_fade_s").value = s.draw_fade_s;
  $("keys").textContent =
    v.keys > 0 ? `Yui tìm thấy ${v.keys} khoá trong biến môi trường.` : "Chưa có khoá nào: Yui chưa nói chuyện được.";
  $("logDir").textContent = v.log_dir;
  $("boardsDir").textContent = v.boards_dir;
}

$("form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const settings = {
    hotkey: $("hotkey").value.trim() || null,
    draw_fade_s: Math.max(0, Math.min(600, Number($("draw_fade_s").value) || 0)),
  };
  for (const f of FIELDS) settings[f] = $(f).checked;
  settings.talk = [...document.getElementsByName("talk")].find((r) => r.checked)?.value || "live";
  const st = $("status");
  try {
    st.className = "";
    st.textContent = await invoke("settings_set", { settings });
  } catch (err) {
    st.className = "err";
    st.textContent = String(err);
  }
});

window.addEventListener("DOMContentLoaded", () => load().catch((e) => ($("status").textContent = String(e))));
