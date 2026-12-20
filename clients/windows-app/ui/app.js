"use strict";
// Freefall popover. Everything that comes from the brain or the screen is put
// in the page with textContent, never innerHTML.
const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);

const MODES = [
  { id: "dry-run", label: "Dry-run", note: "Plans each step and shows it. Nothing is clicked or typed." },
  { id: "background", label: "Background", note: "Works inside one app. Your pointer stays put." },
  { id: "guide", label: "Guide", note: "Points at what to do next. You do the clicking." },
  { id: "drive", label: "Drive", note: "Uses your mouse and keyboard. Press Esc twice to stop." },
];
const EXAMPLES = ["Open Notepad and type a shopping list", "Find the Wi-Fi settings", "Search the web for the weather in Indore"];
const ICON = {
  ok: '<path d="M5 12.500l4.500 4.500L19 7.500"/>',
  bad: '<path d="M6 6l12 12M18 6L6 18"/>',
};

let S = null; // what get_state returned
let run = { state: "idle", title: "", steps: [], items: [], detail: "", startedAt: 0 };
let confirmCard = null;
let notices = [];
let tick = null;
const $ = (id) => document.getElementById(id);

function h(tag, props = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") el.className = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (v === true) el.setAttribute(k, "");
    else if (v !== false && v != null) el.setAttribute(k, v);
  }
  for (const kid of kids.flat()) if (kid != null) el.append(kid.nodeType ? kid : document.createTextNode(String(kid)));
  return el;
}
function svg(inner) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.innerHTML = inner; // fixed icon markup from this file only
  return s;
}
const fmt = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
const secs = (n) => (n < 10 ? n.toFixed(1) : Math.round(n)) + " s";

// ---- state -----------------------------------------------------------------
async function load() {
  S = await invoke("get_state");
  if (S.damaged) notice("Your settings file was unreadable, so Freefall started with its defaults.", true);
  paintAll();
  if (!S.settings.onboarded) show("onboard");
}
async function patch(change) {
  try {
    S = await invoke("save_settings", { new: { ...S.settings, ...change } });
    return null;
  } catch (e) {
    return String(e);
  }
}
function notice(text, bad = false) {
  if (!notices.some((n) => n.text === text)) notices.push({ text, bad });
  paintBanners();
}
function show(view) {
  for (const v of ["main", "settings", "onboard"]) $("view-" + v).hidden = v !== view;
  if (view === "settings") { draft = { ...S.settings }; paintSettings(); invoke("speech_status").catch(() => {}); } else draft = null;
  if (view === "onboard") paintOnboard(0);
  if (view === "main") $("task").focus();
}

// ---- main view -------------------------------------------------------------
function paintAll() {
  $("hint").replaceChildren("Hold ", h("kbd", {}, S.settings.hotkey.replace(/\+/g, " + ")), " and speak. Tap it to open Freefall.");
  paintModes();
  paintBanners();
  paintTask();
  paintStatus();
}
function paintBanners() {
  const box = $("banners");
  box.replaceChildren(
    ...notices.map((n, i) =>
      h("div", { class: "banner" + (n.bad ? " bad" : ""), role: "alert" }, h("span", {}, n.text),
        h("button", { "aria-label": "Dismiss", onclick: () => { notices.splice(i, 1); paintBanners(); } }, "×")),
    ),
  );
}
function paintModes() {
  const cur = S.settings.mode;
  $("modes").replaceChildren(
    ...MODES.map((m) =>
      h("button", { role: "radio", "data-mode": m.id, "aria-checked": String(m.id === cur), onclick: async () => {
        const err = await patch({ mode: m.id });
        if (err) notice(err, true);
        paintModes();
      } }, m.label)),
  );
  $("mode-note").textContent = MODES.find((m) => m.id === cur).note;
  const needsApp = cur === "background" || cur === "guide";
  $("app-row").hidden = !needsApp;
  $("private-app").value = S.settings.private_app || "";
}
function paintStatus() {
  const labels = { idle: "Waiting for you", starting: "Starting", listening: "Listening", transcribing: "Transcribing", running: "Working", done: "Done", stopped: "Stopped", failed: "Stopped with an error" };
  const el = $("status");
  el.dataset.s = run.state;
  el.querySelector("b").textContent = run.label || labels[run.state] || "Waiting for you";
  $("mic").classList.toggle("live", run.state === "listening");
  if (run.state !== "listening") $("mic").style.removeProperty("--lvl");
}
function paintTask() {
  const area = $("task-area");
  if (run.state === "idle") {
    area.replaceChildren(
      h("p", { class: "label" }, "Try one of these"),
      h("div", { class: "chips" }, EXAMPLES.map((e) => h("button", { class: "chip", onclick: () => { $("task").value = e; $("task").focus(); } }, e))),
    );
    return;
  }
  const working = ["starting", "listening", "transcribing", "running"].includes(run.state);
  const elapsed = run.startedAt ? ((run.endedAt || Date.now()) - run.startedAt) / 1000 : 0;
  area.replaceChildren(
    h("p", { class: "label" }, working ? "Now" : "Last task"),
    h("div", { class: "card" },
      h("div", { class: "card-head" },
        h("h2", { title: run.title }, run.title || "Task"),
        h("span", { class: "time", id: "elapsed" }, fmt(elapsed)),
        working ? h("button", { class: "btn danger", onclick: () => invoke("stop_task") }, h("i"), "Stop") : null),
      h("ol", { class: "steps" }, run.steps.map(stepRow)),
      run.items.map((t) => h("div", { class: "say" }, t)),
      run.state === "failed" ? h("p", { class: "fail" }, run.detail || "The task stopped.") : null,
      run.state === "starting" ? h("p", { class: "empty" }, "Starting the brain. The first task takes a few seconds.") : null,
      run.state === "listening" ? h("p", { class: "empty" }, "Speak your task, then let go of the key.") : null,
      run.state === "transcribing" ? h("p", { class: "empty" }, "Turning your voice into words…") : null,
      run.state === "done" && !run.steps.length ? h("p", { class: "empty" }, "Nothing needed doing on screen.") : null),
  );
}
function stepRow(s) {
  const mark = s.ok === true ? svg(ICON.ok) : s.ok === false ? svg(ICON.bad) : null;
  return h("li", { "data-ok": String(s.ok) },
    h("span", { class: "dot" }, mark), h("span", { class: "t" }, s.text),
    s.secs != null ? h("span", { class: "s" }, secs(s.secs)) : null);
}

async function submit(consent = false) {
  const text = $("task").value.trim();
  if (!text) return;
  const mode = S.settings.mode;
  if ((mode === "background") && !S.settings.private_app) {
    notice("Background mode works inside one app. Enter its name below, for example notepad.exe.", true);
    $("private-app").focus();
    return;
  }
  if (mode === "drive" && !consent) return driveConsent();
  run = { state: "starting", title: text, steps: [], items: [], detail: "", startedAt: Date.now() };
  startTimer();
  paintTask(); paintStatus();
  try {
    await invoke("run_task", { text, mode, consent });
    $("task").value = "";
  } catch (e) {
    run.state = "failed"; run.detail = String(e); stopTimer(); paintTask(); paintStatus();
  }
}
function startTimer() {
  stopTimer();
  tick = setInterval(() => { const el = $("elapsed"); if (el && run.startedAt) el.textContent = fmt((Date.now() - run.startedAt) / 1000); }, 500);
}
function stopTimer() { if (tick) clearInterval(tick); tick = null; run.endedAt = Date.now(); }

// ---- events from the task thread ------------------------------------------
function onAgent(e) {
  switch (e.type) {
    case "state":
      // A spoken task begins in the task thread, not in this form.
      if (e.state === "listening" && !["listening", "transcribing"].includes(run.state)) {
        run = { state: "listening", title: "Listening…", steps: [], items: [], detail: "", startedAt: Date.now() };
        startTimer();
      }
      run.state = e.state; run.label = null;
      if (e.detail) run.detail = e.detail;
      if (["done", "stopped", "failed"].includes(e.state)) { stopTimer(); confirmCard = null; closeSheet(); }
      break;
    case "step": {
      const i = run.steps.findIndex((s) => s.id === e.id);
      const row = { id: e.id, text: e.text, ok: e.ok, secs: e.secs };
      if (i >= 0) run.steps[i] = row; else run.steps.push(row);
      break;
    }
    case "say":
      run.items.push(e.text);
      if (S.settings.speak_replies && "speechSynthesis" in window) speechSynthesis.speak(new SpeechSynthesisUtterance(e.text));
      break;
    case "label": run.label = e.text; break;
    case "title": run.title = e.text; break;
    case "speech": onSpeech(e); break;
    case "notice": notice(e.text, false); break;
    case "confirm": confirmCard = e; openConfirm(e); break;
  }
  paintTask(); paintStatus();
}

// ---- sheets: confirm and drive consent -------------------------------------
function openSheet(panel) { $("sheet").replaceChildren(panel); $("sheet").hidden = false; }
function closeSheet() { $("sheet").hidden = true; $("sheet").replaceChildren(); }
const RISK = { send: "This sends something.", delete: "This deletes something and may not be undoable.", pay: "This spends money or places an order.", account: "This touches an account or a password.", other: "" };
function openConfirm(c) {
  let left = Math.round(c.countdown_s), timer;
  const count = h("p", {}, `If you do nothing, this is denied in ${left} s.`);
  const answer = (approved) => { clearInterval(timer); invoke("answer_confirm", { id: c.id, approved }); confirmCard = null; closeSheet(); };
  timer = setInterval(() => { left -= 1; count.textContent = `If you do nothing, this is denied in ${Math.max(left, 0)} s.`; if (left <= 0) answer(false); }, 1000);
  // A key you were typing elsewhere must not be able to approve: Deny holds the
  // focus, and Allow waits a moment before it works.
  const allow = h("button", { class: "btn primary", disabled: true, onclick: () => answer(true) }, "Allow");
  setTimeout(() => { allow.disabled = false; }, 700);
  const deny = h("button", { class: "btn", onclick: () => answer(false) }, "Deny");
  openSheet(h("div", { class: "panel", role: "alertdialog", "aria-label": "Confirm" },
    h("h2", {}, "Allow this step?"), h("p", { class: "q" }, c.summary),
    RISK[c.risk] ? h("p", {}, RISK[c.risk]) : null, count, h("div", { class: "actions" }, deny, allow)));
  deny.focus();
}
function driveConsent() {
  const go = h("button", { class: "btn primary", disabled: true, onclick: () => { closeSheet(); submit(true); } }, "Let Freefall drive");
  setTimeout(() => { go.disabled = false; }, 1200); // time to read, not a reflex click
  openSheet(h("div", { class: "panel", role: "dialog", "aria-label": "Drive mode" },
    h("h2", {}, "Let Freefall use your mouse and keyboard?"),
    h("p", {}, "It will click and type in whatever window is in front, as you would."),
    h("ul", {},
      h("li", {}, "Press Esc twice at any time to stop. Touching the mouse or keyboard also pauses it."),
      h("li", {}, "Steps that send, delete or pay still ask you first."),
      h("li", {}, "Windows blocks clicks into apps running as administrator.")),
    h("div", { class: "actions" }, h("button", { class: "btn", onclick: closeSheet }, "Cancel"), go)));
}

// ---- settings --------------------------------------------------------------
// Edits go to `draft`; nothing is saved (or visible to other screens) until Save.
let draft = null;
function field(label, ...ctl) { return h("label", { class: "field" }, h("span", {}, label), ...ctl); }
function toggle(checked, onchange, label) {
  return h("label", { class: "row" }, h("span", {}, label), h("span", { class: "sw" }, h("input", { type: "checkbox", checked, onchange: (e) => onchange(e.target.checked) }), h("b")));
}
const example = (id) => S.vendors.find((v) => v.id === id)?.example || "";
const spec = (vendor, model) => (vendor === "fake" ? "fake:demo" : vendor === "local" || vendor === "whisper-local" ? vendor : `${vendor}:${model || example(vendor)}`);
const split = (value) => { const i = value.indexOf(":"); return i < 0 ? [value, ""] : [value.slice(0, i), value.slice(i + 1)]; };

const STT_EXAMPLE = { openai: "gpt-4o-mini-transcribe", gemini: "gemini-3.1-flash-lite" };
const speech = {}; // model spec → { state, progress, detail } from the brain's speech-model command
function onSpeech(e) {
  speech[e.model] = { state: e.state, progress: e.progress, detail: e.detail };
  if (!$("view-settings").hidden) paintSettings();
}
const SPEECH_NOTE = {
  "whisper:small": "Understands Hindi, English and 90+ languages. A good default.",
  "whisper:turbo": "Understands Hindi, English and 90+ languages. Most accurate, slower on a CPU.",
  "parakeet:v3": "Fast, but only European languages. It does not understand Hindi.",
  "canary:180m-flash": "Small and quick: English and a few European languages.",
};
function speechBlock(model) {
  const star = speech["*"]?.state, m = speech[model];
  const pct = Math.round((m?.progress || 0) * 100);
  const get = h("button", { class: "btn", type: "button", onclick: async () => {
    try { await invoke("speech_install", { model }); speech[model] = { state: "downloading", progress: 0 }; }
    catch (err) { speech[model] = { state: "error", detail: String(err) }; }
    paintSettings();
  } }, "Download this model");
  const box = h("div", { class: "speech" }, h("p", { class: "small" }, SPEECH_NOTE[model] || ""));
  if (star === "unavailable") box.append(h("p", { class: "err" }, "This Python is too old for on-device speech. The brain needs Python 3.11 or newer."));
  else if (star === "needs_runtime") box.append(h("p", { class: "small" }, "The brain's voice add-on is missing. In the Freefall folder run: pip install -e .[local-stt]"));
  else if (m?.state === "ready") box.append(h("p", { class: "small ok" }, "Ready. Your voice stays on this PC."));
  else if (m?.state === "downloading") box.append(h("div", { class: "bar" }, h("i", { style: `width:${pct}%` })), h("p", { class: "small" }, `Downloading… ${pct}%`));
  else if (m?.state === "error") box.append(h("p", { class: "err" }, m.detail || "The download failed."), get);
  else box.append(h("p", { class: "small" }, m ? "This model is not downloaded yet." : "Checking what is downloaded…"), m ? get : null);
  return box;
}

function paintSettings() {
  if (!draft) draft = { ...S.settings };
  const [pv, pm] = split(draft.provider), [dv, dm] = split(draft.decider), [sv, sm] = split(draft.stt);
  const onDevice = S.speech_models.some(([m]) => m === draft.stt);
  const sttRemote = !onDevice && draft.stt !== "whisper-local";
  const sttCur = sttRemote ? sv : draft.stt;
  const vendorSel = (cur, only, extra, onpick) => {
    const sel = h("select", {}, [...extra.map((e) => h("option", { value: e.v, selected: e.v === cur }, e.l)),
      ...S.vendors.filter(only).map((v) => h("option", { value: v.id, selected: v.id === cur }, v.name))]);
    sel.addEventListener("change", () => { onpick(sel.value); paintSettings(); });
    return sel;
  };
  const modelIn = (value, enabled, onedit) => {
    const i = h("input", { value, spellcheck: "false", disabled: !enabled });
    i.addEventListener("change", () => onedit(i.value.trim()));
    return i;
  };
  const planner = vendorSel(pv, () => true, [], (v) => { draft.provider = spec(v, ""); });
  const decider = vendorSel(dv, (v) => v.env, [{ v: "local", l: "On this PC (offline)" }], (v) => { draft.decider = spec(v, ""); });
  const sttExtras = [...S.speech_models.map(([v, l]) => ({ v, l })), { v: "whisper-local", l: "On this PC: a whisper.cpp server you run" }];
  const stt = vendorSel(sttCur, (v) => v.id in STT_EXAMPLE, sttExtras, (v) => { draft.stt = v in STT_EXAMPLE ? `${v}:${STT_EXAMPLE[v]}` : v; });
  const hot = h("input", { value: draft.hotkey, spellcheck: "false" });
  const lang = h("input", { value: draft.stt_language, placeholder: "auto", maxlength: 8 });
  hot.addEventListener("input", () => { draft.hotkey = hot.value; });
  lang.addEventListener("input", () => { draft.stt_language = lang.value; });
  const err = h("p", { class: "err", role: "alert" });
  const used = [...new Set([pv, dv, sv])].map((id) => S.vendors.find((v) => v.id === id)).filter((v) => v && v.env);
  const keys = used.map((v) => {
    const input = h("input", { type: "password", placeholder: S.keys[v.id] ? "Saved. Paste to replace" : "Paste your key", autocomplete: "off", spellcheck: "false" });
    return h("div", { class: "keyrow" }, h("span", {}, v.name), h("div", {}, input,
      h("button", { class: "btn", type: "button", onclick: async () => {
        if (!input.value.trim()) return;
        try { S = await invoke("set_key", { vendor: v.id, key: input.value }); paintSettings(); } catch (e) { err.textContent = String(e); }
      } }, "Save"),
      S.keys[v.id] ? h("button", { class: "btn", type: "button", onclick: async () => { S = await invoke("clear_key", { vendor: v.id }); paintSettings(); } }, "Remove") : null));
  });
  $("view-settings").replaceChildren(
    h("button", { class: "back", onclick: () => show("main") }, "← Back"),
    h("div", { class: "group" }, h("h3", {}, "Model"), field("Planner", planner),
      pv !== "fake" ? field("Model", modelIn(pm, true, (m) => { draft.provider = spec(pv, m); })) : null),
    h("div", { class: "group" }, h("h3", {}, "API keys"), keys.length ? keys : h("p", { class: "small" }, "The demo needs no key."),
      h("p", { class: "small" }, "Keys are saved in Windows Credential Manager for your account, never in a file."),
      h("p", { class: "small" }, S.disclosure)),
    h("div", { class: "group" }, h("h3", {}, "Safety checker"), field("Checker", decider),
      dv !== "local" ? field("Model", modelIn(dm, true, (m) => { draft.decider = spec(dv, m); })) : null),
    h("div", { class: "group" }, h("h3", {}, "Voice"), field("Transcribe", stt),
      sttRemote ? field("Model", modelIn(sm, true, (m) => { draft.stt = spec(sv, m); })) : null,
      onDevice ? speechBlock(draft.stt) : null,
      field("Language", lang),
      h("p", { class: "small" }, "Hold " + draft.hotkey.replace(/\+/g, " + ") + " and speak, or click the microphone. Language can stay on auto.")),
    h("div", { class: "group" }, h("h3", {}, "Shortcut"), field("Open with", hot)),
    h("div", { class: "group" },
      toggle(draft.speak_replies, (v) => { draft.speak_replies = v; }, "Read replies aloud"),
      toggle(draft.launch_at_login, (v) => { draft.launch_at_login = v; }, "Start with Windows")),
    h("div", { class: "group" }, h("h3", {}, "This PC"),
      h("p", { class: "small" }, S.elevated ? "Freefall is running as administrator." : "Freefall runs as a normal app. It cannot click into windows that run as administrator, and Esc twice does not reach it while one has focus."),
      h("p", { class: "small" }, `Version ${S.version}`)),
    err,
    h("div", { class: "actions sticky" }, h("button", { class: "btn primary", onclick: async () => {
      const e = await patch({ provider: draft.provider, decider: draft.decider, stt: draft.stt, stt_language: lang.value.trim(),
        hotkey: hot.value.trim(), speak_replies: draft.speak_replies, launch_at_login: draft.launch_at_login });
      if (e) { err.textContent = e; return; }
      draft = null; paintAll(); show("main");
    } }, "Save changes")));
}

// ---- first run -------------------------------------------------------------
function paintOnboard(step) {
  const v = $("view-onboard");
  const bar = h("div", { class: "progress" }, [0, 1, 2].map((i) => h("i", { class: i <= step ? "on" : "" })));
  const next = (label, fn) => h("div", { class: "actions" }, h("button", { class: "btn primary", onclick: fn }, label));
  const pages = [
    () => [h("h2", {}, "Freefall works your PC for you"), h("p", { class: "small" }, "Tell it what you want. It looks at the screen, plans the steps, and shows each one before it acts."),
      h("p", { class: "small" }, "You are in charge: Esc twice stops everything, and anything that sends, deletes or pays asks first."),
      h("p", {}, S.disclosure), next("Continue", () => paintOnboard(1))],
    () => [h("h2", {}, "Start with the demo"), h("p", { class: "small" }, "The demo runs offline with no key, so you can see how Freefall plans a task. Add a real model and its key later in Settings."),
      h("p", { class: "small" }, "Freefall starts in Dry-run: it shows what it would do and clicks nothing."),
      next("Continue", () => paintOnboard(2))],
    () => [h("h2", {}, "Open it from anywhere"), h("p", {}, "Press ", h("kbd", {}, S.settings.hotkey), " to open Freefall, or click its icon in the tray."),
      h("p", { class: "small" }, "Tray icons can hide under the ^ arrow. Drag Freefall out to keep it visible."),
      next("Start", async () => { await patch({ onboarded: true }); show("main"); })],
  ];
  v.replaceChildren(bar, ...pages[step]());
}

// ---- wiring ----------------------------------------------------------------
$("ask").addEventListener("submit", (e) => { e.preventDefault(); submit(); });
$("mic").addEventListener("click", () => invoke("voice_toggle"));
T.event.listen("mic-level", (e) => $("mic").style.setProperty("--lvl", Math.min(1, e.payload * 3)));
$("gear").addEventListener("click", () => show($("view-settings").hidden ? "settings" : "main"));
$("private-app").addEventListener("change", async (e) => {
  const v = e.target.value.trim();
  const err = await patch({ private_app: v || null });
  if (err) notice(err, true);
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (!$("sheet").hidden) { if (confirmCard) return; closeSheet(); } else if (!$("view-settings").hidden) show("main"); else invoke("hide_popover");
});
T.event.listen("agent", (e) => onAgent(e.payload));
T.event.listen("focus-input", () => { show($("view-onboard").hidden ? "main" : "onboard"); });
load();
