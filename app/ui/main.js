// Main window: engine state, profile row, the "ajustar efeitos" drawer and the ⚙ screen.
// Text is Portuguese; event and command names come from engine_host.rs.
const { listen } = window.__TAURI__.event;
const { invoke } = window.__TAURI__.core;

const $ = (id) => document.getElementById(id);

const REASONS = {
  TooShort: "fala curta demais",
  Empty: "nada para enviar",
  Hallucination: "ruído",
  NoSpeech: "sem fala",
};

const EFFECTS = [
  { kind: "robot", label: "🤖 Robô" },
  { kind: "radio", label: "📻 Rádio" },
  { kind: "echo", label: "🔊 Eco" },
  { kind: "megaphone", label: "📢 Megafone" },
];
const NEW_EFFECT_INTENSITY = 0.7;

const MAX_SOUNDS = 9;

let book = null; // ProfileBook from the engine
let editing = null; // { index: number | null, draft: Profile } while the drawer is open
let voices = [];
let sounds = []; // SoundEntry list from the engine
let stopKey = ""; // the key that stops a sound ("" = none)
let translationOn = true;
let playing = null; // { name, progress } while a sound plays
let previewing = null; // name of a sound clicked in the window (headset only)
// Waiting for a key press: { file } for a sound, { file: null } for "Parar", { setting } for a
// key of the ⚙ screen ("talk_key"…). `message` is what the line under the grid (or under the
// keys card) says: the prompt, or why the last key was refused.
let capturing = null;
let captureQueue = []; // files of sounds just added, still waiting for a key
let settings = null; // Settings from the engine, once it has started
let settingsOpen = false;
let devices = { inputs: [], outputs: [] }; // Windows' device names, read when ⚙ opens
let glossaryRows = []; // { pt, en, saved } shown in ⚙; unsaved rows are new ones not filled in yet
let glossarySaved = []; // [pt, en] pairs the glossary file holds, put back after a refusal
let swapping = false; // a device change is opening the new devices

const NO_HEADSET = "\u0000nenhum"; // the "nenhum" option of the headset list

// The home screen is showing (not the drawer, not ⚙): it sizes the window to its content.
function onHome() {
  return !editing && !settingsOpen && !setupStep;
}

// ---------- window size ----------

async function resize(height) {
  const w = window.__TAURI__.window;
  const dpi = window.__TAURI__.dpi;
  if (!w || !dpi) return;
  try {
    await w.getCurrentWindow().setSize(new dpi.LogicalSize(380, height));
  } catch (e) {
    console.warn("setSize", e);
  }
}

function homeHeight() {
  const profileRows = book ? Math.ceil(book.profiles.length / 4) : 1;
  const tiles = sounds.length + (sounds.length < MAX_SOUNDS ? 1 : 0);
  const soundRows = Math.max(1, Math.ceil(tiles / 3));
  return 345 + profileRows * 55 + soundRows * 94;
}

// ---------- state bar and messages ----------

function setState(text, dotClass) {
  $("state").textContent = text;
  $("dot").className = "dot " + dotClass;
}

function showWarn(message) {
  $("warn").textContent = message;
  $("warn").hidden = false;
}

function onNotification(n) {
  if (n.state === "Ready" && !engineReady) {
    engineReady = true;
    if (setupStep === "5") renderTest();
  }
  if (setupStep === "5") onTestNotification(n);
  switch (n.state) {
    case "Ready":
      setState("pronto", "ready");
      if (!settings) loadSettings();
      break;
    case "Recording":
      setState("gravando…", "busy");
      $("warn").hidden = true;
      break;
    case "Live":
      setState("ao vivo · sua voz com efeitos", "busy");
      $("warn").hidden = true;
      break;
    case "Translating":
      setState("traduzindo…", "busy");
      break;
    case "Speaking":
      setState("enviando", "busy");
      $("sent").textContent = n.en;
      $("last-title").textContent = "Último envio · " + (n.latency_ms / 1000).toLocaleString("pt-BR", { minimumFractionDigits: 2, maximumFractionDigits: 2 }) + " s";
      break;
    case "Previewing":
      setState("testando no fone", "busy");
      break;
    case "Ignored":
      setState("ignorado (" + (REASONS[n.reason] || n.reason) + ")", "ready");
      break;
    case "Error":
      setState("erro: " + n.message, "error");
      showWarn(n.message);
      break;
    case "Warning":
      showWarn(n.message);
      break;
  }
}

function onFatal(f) {
  setState("não deu para iniciar", "error");
  if (setupStep) leaveSetup();
  $("home").hidden = true;
  $("drawer").hidden = true;
  $("settings").hidden = true;
  $("fatal").textContent = f.message + "\nConfira os arquivos em " + f.data_dir + " e reinicie.";
  $("fatal").hidden = false;
  resize(300);
}

async function call(command, args) {
  try {
    return await invoke(command, args);
  } catch (e) {
    showWarn(String(e));
    throw e;
  }
}

// ---------- profile row ----------

function renderProfiles() {
  const box = $("profiles");
  box.replaceChildren();
  book.profiles.forEach((p, i) => {
    const tile = document.createElement("div");
    tile.className = "p" + (i === book.active ? " sel" : "");
    tile.title = p.name;
    const e = document.createElement("div");
    e.className = "e";
    e.textContent = p.emoji;
    tile.append(e, document.createTextNode(p.name));
    tile.addEventListener("click", async () => {
      book = await call("select_profile", { index: i });
      renderProfiles();
    });
    box.append(tile);
  });
}

function onProfiles(newBook) {
  book = newBook;
  renderProfiles();
  if (onHome()) resize(homeHeight());
}

// ---------- translation toggle ----------

function renderTranslation() {
  const card = $("translation");
  card.classList.toggle("on", translationOn);
  card.setAttribute("aria-checked", String(translationOn));
  $("translation-sub").textContent = translationOn
    ? "ligada: você fala português, o time ouve inglês"
    : "desligada = sua voz com efeitos";
}

function wireTranslation() {
  $("translation").addEventListener("click", async () => {
    try {
      translationOn = await call("set_translation", { on: !translationOn });
      renderTranslation();
    } catch {
      // message already shown
    }
  });
}

// ---------- soundboard ----------

function renderSounds() {
  const grid = $("sounds");
  grid.replaceChildren();
  sounds.forEach((s, i) => {
    const tile = document.createElement("div");
    tile.className = "s";
    tile.dataset.name = s.name;
    tile.title = s.name + " · clique para ouvir no fone";
    const key = keyBadge(s.key, s.file);
    const x = document.createElement("span");
    x.className = "x";
    x.textContent = "✕";
    x.title = "remover";
    x.addEventListener("click", async (e) => {
      e.stopPropagation();
      onSounds(await call("remove_sound", { index: i }).catch(() => ({ sounds, stop_key: stopKey })));
    });
    const emoji = document.createElement("div");
    emoji.className = "e";
    emoji.textContent = s.emoji;
    const name = document.createElement("div");
    name.className = "n";
    name.textContent = s.name;
    const progress = document.createElement("div");
    progress.className = "progress";
    progress.append(document.createElement("i"));
    tile.append(x, key, emoji, name, progress);
    tile.addEventListener("click", () => {
      previewing = s.name;
      call("preview_sound", { index: i }).catch(() => {});
    });
    grid.append(tile);
  });
  if (sounds.length < MAX_SOUNDS) {
    const add = document.createElement("div");
    add.className = "s add";
    add.innerHTML = '<div class="e">＋</div><div class="n">arrastar um .mp3</div>';
    add.addEventListener("click", () => showWarn("Arraste um arquivo .mp3, .wav ou .ogg para esta janela."));
    grid.append(add);
  }
  $("stop").querySelector(".key")?.remove();
  $("stop").append(keyBadge(stopKey, null));
  renderPlaying();
}

// The key a sound (file) or "Parar" (null) answers to; a click picks another one.
function keyBadge(name, file) {
  const key = document.createElement("span");
  const listening = capturing !== null && capturing.file === file;
  key.className = "key pick" + (name ? "" : " none") + (listening ? " listening" : "");
  key.textContent = listening ? "aperte…" : name || "＋ tecla";
  key.title = name ? "clique para trocar a tecla" : "clique para escolher uma tecla";
  key.addEventListener("click", (e) => {
    e.stopPropagation();
    if (listening) endCapture(true);
    else startCapture(file);
  });
  return key;
}

function renderPlaying() {
  for (const tile of $("sounds").querySelectorAll(".s[data-name]")) {
    const on = playing !== null && tile.dataset.name === playing.name;
    tile.classList.toggle("playing", on);
    tile.querySelector(".progress i").style.width = on ? Math.round(playing.progress * 100) + "%" : "0";
  }
  const line = $("playing");
  const soundCapture = capturing !== null && !capturing.setting;
  line.classList.toggle("capture", soundCapture);
  if (soundCapture) {
    line.textContent = capturing.message;
    line.title = capturing.message;
  } else {
    line.textContent = playing
      ? "tocando: " + playing.name + (previewing === playing.name ? " · só no seu fone" : " · também no seu fone")
      : "—";
    line.title = "";
  }
}

// ---------- picking a key ----------

// KeyboardEvent.code -> the engine's key name (letters, top-row digits, F1–F12, numpad).
function keyName(code) {
  let m;
  if ((m = /^Key([A-Z])$/.exec(code))) return m[1];
  if ((m = /^Digit([0-9])$/.exec(code))) return m[1];
  if ((m = /^Numpad([0-9])$/.exec(code))) return "Num" + m[1];
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  return null;
}

function captureTarget(file) {
  if (file === null) return "parar o som";
  const s = sounds.find((s) => s.file === file);
  return s ? '"' + s.name + '"' : null;
}

const GAME_HINT = "A tecla também chega ao jogo: escolha uma que você não usa lá (F1–F12 ou um número costumam servir).";

function startCapture(file) {
  const target = captureTarget(file);
  if (target === null) return endCapture(false);
  capturing = { file, message: "Aperte a tecla para " + target + " · Esc cancela · Del limpa" };
  if ($("warn").hidden) showWarn(GAME_HINT); // never over a warning that matters more
  renderSounds();
}

// The next sound just added that still has no key, if any.
function nextCapture() {
  while (captureQueue.length > 0) {
    const file = captureQueue.shift();
    const s = sounds.find((s) => s.file === file);
    if (s && !s.key) {
      startCapture(file);
      return true;
    }
  }
  return false;
}

// Done with this key. `stopAll` (Esc) also forgets the other sounds waiting for one.
function endCapture(stopAll) {
  const wasSetting = capturing !== null && capturing.setting;
  capturing = null;
  if (stopAll) captureQueue = [];
  if (!wasSetting && nextCapture()) return;
  if ($("warn").textContent === GAME_HINT) $("warn").hidden = true;
  renderSounds();
  if (settingsOpen) renderSettingKeys();
}

// The names the settings keys have in the window ("talk_key" is what settings.toml calls it).
const KEY_LABELS = { talk_key: "falar", profile_key: "trocar de perfil", summon_key: "chamar esta janela" };

function startSettingCapture(setting) {
  capturing = { setting, message: "Aperte a tecla para " + KEY_LABELS[setting] + " · Esc cancela" };
  if ($("warn").hidden) showWarn(GAME_HINT);
  renderSettingKeys();
}

// A key for the ⚙ screen: never empty, never one of the other two, never a soundboard key
// (the engine says whose).
async function pickSettingKey(key) {
  const setting = capturing.setting;
  const other = Object.keys(KEY_LABELS).find((k) => k !== setting && settings[k] === key);
  if (key === "") {
    capturing.message = "Essa tecla não pode ficar sem nada · aperte outra (Esc cancela)";
  } else if (other) {
    capturing.message = key + " já é a tecla de " + KEY_LABELS[other] + " · aperte outra (Esc cancela)";
  } else {
    try {
      settings = await invoke("set_settings", { settings: { ...settings, [setting]: key } });
      renderKeys();
      return endCapture(false);
    } catch (e) {
      capturing.message = plainSettingsError(e) + " · aperte outra (Esc cancela)";
    }
  }
  renderSettingKeys();
}

// "talk_key: Num1 já é a tecla de …" reads as "Num1 já é a tecla de …" in the window.
function plainSettingsError(e) {
  return String(e).replace(/^\w+_key:? /, "");
}

async function pickKey(key) {
  if (capturing.setting) return pickSettingKey(key);
  const file = capturing.file;
  const index = file === null ? null : sounds.findIndex((s) => s.file === file);
  if (index === -1) return endCapture(false);
  try {
    onSounds(await invoke("set_sound_key", { index, key }));
    endCapture(false);
  } catch (e) {
    capturing.message = String(e) + " · aperte outra (Esc cancela)";
    renderPlaying();
  }
}

function wireCapture() {
  document.addEventListener(
    "keydown",
    (e) => {
      if (!capturing) {
        // In a text field, Esc only leaves the field (and keys are for typing).
        if (isTextField(e.target)) {
          if (e.code === "Escape") e.target.blur();
          return;
        }
        // Brought over the game by the summon key: Esc or the summon key send it back
        // (no-op when the window was opened normally).
        const summon = settings !== null && keyName(e.code) === settings.summon_key;
        if (e.code === "Escape" || summon) invoke("hide_main").catch(() => {});
        return;
      }
      e.preventDefault(); // F5 must not reload the window, etc.
      e.stopPropagation();
      if (e.repeat) return;
      if (e.code === "Escape") return endCapture(true);
      if (e.code === "Backspace" || e.code === "Delete") return pickKey("");
      const key = keyName(e.code);
      if (key === null) {
        capturing.message = "Essa tecla não dá: use uma letra, um número, F1–F12 ou o teclado numérico";
        renderPlaying();
        return;
      }
      pickKey(key);
    },
    true,
  );
}

function onSound(state) {
  if (state.playing === null) {
    playing = null;
    previewing = null;
  } else {
    if (playing === null || playing.name !== state.playing) {
      // A sound started by a key in the game is not a preview.
      if (previewing !== state.playing) previewing = null;
    }
    playing = { name: state.playing, progress: state.progress };
  }
  renderPlaying();
}

function isTextField(el) {
  return el instanceof HTMLTextAreaElement || (el instanceof HTMLInputElement && el.type !== "range");
}

function onSounds(board) {
  sounds = board.sounds;
  stopKey = board.stop_key;
  // Its sound was removed.
  if (capturing && !capturing.setting && captureTarget(capturing.file) === null) capturing = null;
  renderSounds();
  if (onHome()) resize(homeHeight());
}

// Adds each file, then asks for a key for each new sound in turn.
async function addFiles(paths) {
  for (const path of paths) {
    const before = new Set(sounds.map((s) => s.file));
    try {
      onSounds(await call("add_sound", { path }));
      captureQueue.push(...sounds.filter((s) => !before.has(s.file)).map((s) => s.file));
    } catch {
      // message already shown
    }
  }
  if (!capturing) nextCapture();
}

function wireSounds() {
  $("stop").addEventListener("click", () => call("stop_sound").catch(() => {}));
  const webview = window.__TAURI__.webview;
  if (!webview) return;
  webview.getCurrentWebview().onDragDropEvent((e) => {
    const grid = $("sounds");
    switch (e.payload.type) {
      case "enter":
      case "over":
        grid.classList.add("dragging");
        break;
      case "drop":
        grid.classList.remove("dragging");
        if (onHome()) addFiles(e.payload.paths);
        break;
      default:
        grid.classList.remove("dragging");
    }
  });
}

// ---------- drawer ----------

function formatPitch(p) {
  return p > 0 ? "+" + p : p < 0 ? "−" + -p : "0";
}

function formatSpeed(s) {
  return s.toLocaleString("pt-BR", { maximumFractionDigits: 2 }) + "×";
}

function renderDrawer() {
  const d = editing.draft;
  $("drawer-title").textContent = "Perfil " + d.emoji + " " + d.name;
  $("emoji").value = d.emoji;
  $("name").value = d.name;
  const select = $("voice");
  select.replaceChildren();
  const options = voices.includes(d.voice) ? voices : [d.voice, ...voices];
  for (const v of options) {
    const o = document.createElement("option");
    o.value = v;
    o.textContent = v;
    select.append(o);
  }
  select.value = d.voice;
  $("speed").value = d.speed;
  $("speed-v").textContent = formatSpeed(d.speed);
  $("pitch").value = d.pitch;
  $("pitch-v").textContent = formatPitch(d.pitch);
  renderEffects();
  $("delete").disabled = editing.index === null || book.profiles.length <= 1;
}

function renderEffects() {
  const d = editing.draft;
  const tiles = $("fx");
  tiles.replaceChildren();
  const sliders = $("fx-sliders");
  sliders.replaceChildren();
  for (const { kind, label } of EFFECTS) {
    const fx = d.effects.find((e) => e.kind === kind);
    const tile = document.createElement("div");
    tile.className = "f" + (fx ? " on" : "");
    const name = document.createElement("span");
    name.textContent = label;
    tile.append(name);
    if (fx) {
      const pct = document.createElement("span");
      pct.className = "muted";
      pct.textContent = Math.round(fx.intensity * 100) + "%";
      tile.append(pct);
    }
    tile.addEventListener("click", () => {
      if (fx) d.effects = d.effects.filter((e) => e.kind !== kind);
      else d.effects.push({ kind, intensity: NEW_EFFECT_INTENSITY });
      renderEffects();
    });
    tiles.append(tile);

    if (fx) {
      const row = document.createElement("div");
      row.className = "slider";
      const caption = document.createElement("span");
      caption.textContent = label.split(" ")[1];
      const range = document.createElement("input");
      range.type = "range";
      range.min = "0";
      range.max = "100";
      range.step = "5";
      range.value = String(Math.round(fx.intensity * 100));
      const value = document.createElement("span");
      value.className = "value";
      value.textContent = range.value + "%";
      range.addEventListener("input", () => {
        fx.intensity = Number(range.value) / 100;
        value.textContent = range.value + "%";
        tile.lastChild.textContent = range.value + "%";
      });
      row.append(caption, range, value);
      sliders.append(row);
    }
  }
}

async function openDrawer(index, draft) {
  if (!book) return;
  if (voices.length === 0) {
    voices = await call("list_voices").catch(() => []);
  }
  editing = { index, draft };
  renderDrawer();
  $("home").hidden = true;
  $("drawer").hidden = false;
  $("gear").classList.add("disabled");
  resize(640);
}

function closeDrawer() {
  editing = null;
  $("drawer").hidden = true;
  $("gear").classList.remove("disabled");
  $("home").hidden = false;
  renderProfiles();
  resize(homeHeight());
}

function wireDrawer() {
  $("edit").addEventListener("click", () => {
    if (book) openDrawer(book.active, structuredClone(book.profiles[book.active]));
  });
  $("back").addEventListener("click", closeDrawer);
  $("emoji").addEventListener("input", (e) => {
    editing.draft.emoji = e.target.value;
    $("drawer-title").textContent = "Perfil " + editing.draft.emoji + " " + editing.draft.name;
  });
  $("name").addEventListener("input", (e) => {
    editing.draft.name = e.target.value;
    $("drawer-title").textContent = "Perfil " + editing.draft.emoji + " " + editing.draft.name;
  });
  $("voice").addEventListener("change", (e) => (editing.draft.voice = e.target.value));
  $("speed").addEventListener("input", (e) => {
    editing.draft.speed = Number(e.target.value);
    $("speed-v").textContent = formatSpeed(editing.draft.speed);
  });
  $("pitch").addEventListener("input", (e) => {
    editing.draft.pitch = parseInt(e.target.value, 10);
    $("pitch-v").textContent = formatPitch(editing.draft.pitch);
  });
  $("listen").addEventListener("click", () => call("preview_voice", { profile: editing.draft }).catch(() => {}));
  $("save").addEventListener("click", async () => {
    try {
      book = await call("save_profile", { index: editing.index, profile: editing.draft });
      closeDrawer();
    } catch {
      // message already shown in the warn line
    }
  });
  $("new").addEventListener("click", () => {
    const copy = structuredClone(editing.draft);
    copy.name = "Novo perfil";
    editing = { index: null, draft: copy };
    renderDrawer();
  });
  $("delete").addEventListener("click", async () => {
    if (editing.index === null) return;
    try {
      book = await call("delete_profile", { index: editing.index });
      closeDrawer();
    } catch {
      // message already shown
    }
  });

  // Hold to talk, like T: press starts recording, release (or leaving the button) sends.
  const test = $("test");
  // Resolves to true once recording started; a quick release waits for it, so the stop
  // never reaches the engine before the start.
  let started = null;
  test.addEventListener("pointerdown", () => {
    if (started) return;
    test.classList.add("holding");
    started = call("test_voice_start", { profile: editing.draft }).then(
      () => true,
      () => false,
    );
  });
  const release = async () => {
    const pending = started;
    if (!pending) return;
    started = null; // pointerleave + pointerup both fire: stop only once
    test.classList.remove("holding");
    const ok = await pending;
    if (ok) call("test_voice_stop", { profile: editing.draft }).catch(() => {});
  };
  test.addEventListener("pointerup", release);
  test.addEventListener("pointerleave", release);
}

// ---------- keys everywhere, focus in the top bar ----------

// Every badge that shows one of the settings keys (translation card, profile title, footer).
function renderKeys() {
  if (!settings) return;
  for (const el of document.querySelectorAll("[data-key]")) el.textContent = settings[el.dataset.key];
}

async function loadSettings() {
  try {
    settings = await invoke("get_settings");
    renderKeys();
  } catch {
    // still loading: the next "pronto" tries again
  }
}

function onSettings(s) {
  settings = s;
  renderKeys();
  if (settingsOpen) renderSettings();
}

// "App" (this window) counts as out of focus: the keys only work in the game.
function onFocus(foreground) {
  const on = foreground === "Game";
  $("focus").textContent = on ? "· Rob Run em foco" : "· Rob Run fora de foco";
  $("focus").classList.toggle("on", on);
}

// ---------- ⚙ screen ----------

// The Windows name a setting points to: "" stays "" (Windows' default), otherwise the first
// device whose name contains it (that is how the engine finds it), or null if none does.
function resolveName(names, query) {
  if (query.trim() === "") return "";
  const q = query.trim().toLowerCase();
  return names.find((n) => n.toLowerCase() === q) ?? names.find((n) => n.toLowerCase().includes(q)) ?? null;
}

function fillSelect(select, options, value) {
  select.replaceChildren();
  for (const { value: v, label, disabled } of options) {
    const o = document.createElement("option");
    o.value = v;
    o.textContent = label;
    o.disabled = !!disabled;
    select.append(o);
  }
  select.value = value;
}

// A setting that matches no device is still listed, so the list shows what is saved.
function deviceOptions(names, query, extra) {
  const resolved = resolveName(names, query);
  const options = names.map((n) => ({ value: n, label: n }));
  if (resolved === null) options.unshift({ value: query, label: query + " (não encontrado)" });
  return { options: [...extra, ...options], value: resolved ?? query };
}

function renderDevices() {
  const s = settings;
  const cable = resolveName(devices.outputs, s.cable);
  const headset = s.use_headset ? resolveName(devices.outputs, s.headset) : null;

  const mic = deviceOptions(devices.inputs, s.mic, [{ value: "", label: "padrão do Windows" }]);
  fillSelect($("s-mic"), mic.options, mic.value);

  // The CABLE is never the headset, and the other way round: the other list's pick is greyed out.
  const out = deviceOptions(devices.outputs, s.cable, []);
  out.options.forEach((o) => (o.disabled = headset !== null && headset !== "" && o.value === headset));
  fillSelect($("s-cable"), out.options, out.value);

  const hs = deviceOptions(devices.outputs, s.headset, [{ value: "", label: "padrão do Windows" }]);
  hs.options.forEach((o) => (o.disabled = o.value !== "" && o.value === cable));
  hs.options.push({ value: NO_HEADSET, label: "nenhum" });
  fillSelect($("s-headset"), hs.options, s.use_headset ? hs.value : NO_HEADSET);

  for (const [id, volume] of [["s-cable-volume", s.cable_volume], ["s-headset-volume", s.headset_volume]]) {
    $(id).value = String(Math.round(volume * 100));
    $(id + "-v").textContent = Math.round(volume * 100) + "%";
  }
  $("s-headset-volume").disabled = !s.use_headset;
  $("s-monitor").classList.toggle("on", s.monitor_live_voice);
  $("s-monitor").setAttribute("aria-checked", String(s.monitor_live_voice));
  renderSwapping();
}

function renderSwapping() {
  $("s-swapping").hidden = !swapping;
  for (const id of ["s-mic", "s-cable", "s-headset"]) $(id).disabled = swapping;
}

function settingBadge(setting) {
  const key = document.createElement("span");
  const listening = capturing !== null && capturing.setting === setting;
  key.className = "key pick" + (listening ? " listening" : "");
  key.textContent = listening ? "aperte…" : settings[setting];
  key.title = "clique para trocar a tecla";
  key.addEventListener("click", () => {
    if (listening) endCapture(true);
    else startSettingCapture(setting);
  });
  return key;
}

function renderSettingKeys() {
  for (const setting of Object.keys(KEY_LABELS)) $("s-" + setting).replaceChildren(settingBadge(setting));
  const settingCapture = capturing !== null && capturing.setting;
  $("s-keys-msg").textContent = settingCapture ? capturing.message : "clique numa tecla para trocar";
  $("s-keys-msg").classList.toggle("capture", !!settingCapture);
}

function renderSettings() {
  renderDevices();
  renderSettingKeys();
  $("s-focus-only").classList.toggle("on", settings.only_when_game_focused);
  $("s-focus-only").setAttribute("aria-checked", String(settings.only_when_game_focused));
  $("s-process").value = settings.game_process;
  $("s-min").value = settings.min_speech_s;
  $("s-max").value = settings.max_speech_s;
  $("s-nospeech").value = settings.no_speech_threshold;
}

// Saves one change at once. A refusal shows why, and every control goes back to what is saved.
async function saveSettings(patch, isDevice = false) {
  if (isDevice) {
    swapping = true;
    renderSwapping();
  }
  try {
    settings = await invoke("set_settings", { settings: { ...settings, ...patch } });
  } catch (e) {
    showWarn(plainSettingsError(e));
  } finally {
    swapping = false;
    renderSettings();
    renderKeys();
  }
}

function renderGlossary() {
  const box = $("glossary");
  box.replaceChildren();
  glossaryRows.forEach((row, i) => {
    const line = document.createElement("div");
    line.className = "g";
    const pt = document.createElement("input");
    pt.value = row.pt;
    pt.placeholder = "como eu falo";
    pt.spellcheck = false;
    const en = document.createElement("input");
    en.value = row.en;
    en.placeholder = "como sai em inglês";
    en.spellcheck = false;
    const arrow = document.createElement("span");
    arrow.className = "arrow";
    arrow.textContent = "→";
    const x = document.createElement("span");
    x.className = "x";
    x.textContent = "✕";
    x.title = "remover";
    for (const [input, side] of [[pt, "pt"], [en, "en"]]) {
      input.addEventListener("input", () => (row[side] = input.value));
      input.addEventListener("change", saveGlossary);
      input.addEventListener("keydown", (e) => {
        if (e.key === "Enter") input.blur();
      });
    }
    x.addEventListener("click", () => {
      glossaryRows.splice(i, 1);
      if (row.saved) saveGlossary();
      else renderGlossary();
    });
    line.append(pt, arrow, en, x);
    box.append(line);
  });
}

function savedRows(terms) {
  return terms.map(([pt, en]) => ({ pt, en, saved: true }));
}

// Sends the saved rows as edited, plus new rows once both sides are filled in. New rows still
// half empty wait (they are not refused); a refusal puts the saved list back.
async function saveGlossary() {
  const ready = (r) => r.saved || (r.pt.trim() !== "" && r.en.trim() !== "");
  const terms = glossaryRows.filter(ready).map((r) => [r.pt, r.en]);
  const waiting = glossaryRows.filter((r) => !ready(r));
  if (JSON.stringify(terms) === JSON.stringify(glossarySaved)) return renderGlossary();
  try {
    const saved = await invoke("set_glossary", { glossary: { terms } });
    glossaryRows = [...savedRows(saved.terms), ...waiting];
  } catch (e) {
    showWarn(String(e));
    glossaryRows = [...savedRows(glossarySaved), ...waiting];
  }
  glossarySaved = glossaryRows.filter((r) => r.saved).map((r) => [r.pt, r.en]);
  renderGlossary();
}

async function openSettings() {
  if (editing || settingsOpen) return;
  try {
    settings = await call("get_settings");
    devices = await call("list_audio_devices");
    glossarySaved = (await call("get_glossary")).terms;
  } catch {
    return; // message already shown
  }
  glossaryRows = savedRows(glossarySaved);
  settingsOpen = true;
  renderSettings();
  renderGlossary();
  $("home").hidden = true;
  $("settings").hidden = false;
  resize(640);
}

function closeSettings() {
  if (capturing && capturing.setting) endCapture(true);
  settingsOpen = false;
  $("settings").hidden = true;
  $("home").hidden = false;
  resize(homeHeight());
}

function wireSettings() {
  $("gear").addEventListener("click", () => (settingsOpen ? closeSettings() : openSettings()));
  $("settings-back").addEventListener("click", closeSettings);
  $("s-mic").addEventListener("change", (e) => saveSettings({ mic: e.target.value }, true));
  $("s-cable").addEventListener("change", (e) => saveSettings({ cable: e.target.value }, true));
  $("s-headset").addEventListener("change", (e) => {
    const v = e.target.value;
    saveSettings(v === NO_HEADSET ? { use_headset: false } : { use_headset: true, headset: v }, true);
  });
  for (const [id, setting] of [["s-cable-volume", "cable_volume"], ["s-headset-volume", "headset_volume"]]) {
    $(id).addEventListener("input", (e) => ($(id + "-v").textContent = e.target.value + "%"));
    $(id).addEventListener("change", (e) => saveSettings({ [setting]: Number(e.target.value) / 100 }));
  }
  $("s-monitor").addEventListener("click", () => saveSettings({ monitor_live_voice: !settings.monitor_live_voice }, true));
  $("s-focus-only").addEventListener("click", () =>
    saveSettings({ only_when_game_focused: !settings.only_when_game_focused }),
  );
  $("s-process").addEventListener("change", (e) => saveSettings({ game_process: e.target.value.trim() }));
  for (const input of document.querySelectorAll("#settings input[type=number]")) {
    input.addEventListener("change", () => {
      const v = Number(input.value);
      if (input.value.trim() === "" || !Number.isFinite(v)) return renderSettings();
      const clamped = Math.min(Number(input.max), Math.max(Number(input.min), v));
      saveSettings({ [input.dataset.setting]: clamped });
    });
  }
  for (const input of document.querySelectorAll("#settings input:not([type=range])")) {
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") input.blur();
    });
  }
  $("g-add").addEventListener("click", () => {
    glossaryRows.push({ pt: "", en: "", saved: false });
    renderGlossary();
    $("glossary").lastChild.querySelector("input").focus();
  });
}

// ---------- first run (and the repair screen) ----------

const GIB = 2 ** 30;
const LEVEL_BARS = 12;
const SETUP_HEIGHT = 540;
let setupStep = null; // "1".."5", "repair", or null when the first-run screens are not shown
let setupRedo = false; // opened from ⚙ with the engine running: ✕ goes back home
let engineReady = false; // the first "pronto" came
let engineStarting = false;
let download = null; // last Progress of the download thread
let setupDevices = null; // SetupDevices of screen 3
let cableName = null; // the CABLE output found on screen 2
let testArmed = false;

const gb = (bytes) => (bytes / GIB).toLocaleString("pt-BR", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
const seconds = (ms) => (ms / 1000).toLocaleString("pt-BR", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
// Phase is "Downloading" … "Done", or { Failed: message }.
const phaseOf = (p) => (typeof p.phase === "string" ? p.phase : Object.keys(p.phase)[0]);
const downloadDone = () => !!download && phaseOf(download) === "Done";

function downloadText(p) {
  switch (phaseOf(p)) {
    case "Downloading":
      return "Baixando… " + gb(p.done) + " de " + gb(p.total) + " GB";
    case "Verifying":
      return "Conferindo " + p.label + "…";
    case "Unpacking":
      return "Instalando " + p.label + "…";
    case "Offline":
      return "Sem internet, tentando de novo…";
    case "Done":
      return "✓ Arquivos baixados";
    case "Failed":
      return p.phase.Failed;
  }
  return "";
}

function renderDownload() {
  const p = download;
  for (const el of document.querySelectorAll(".dl")) {
    if (!p) continue;
    const failed = phaseOf(p) === "Failed";
    el.classList.toggle("failed", failed);
    // The cards have a ↓ icon of their own; the strip says it in the text.
    const arrow = el.id === "dl-strip" && phaseOf(p) === "Downloading" ? "↓ " : "";
    el.querySelector(".dl-text").textContent = arrow + downloadText(p);
    el.querySelector(".prog i").style.width = (p.total ? (100 * p.done) / p.total : 100) + "%";
    el.querySelector(".dl-retry").hidden = !failed;
  }
  const nothingToDo = !p || (downloadDone() && p.total === 0);
  $("pc-download").hidden = nothingToDo;
  $("repair-dl").hidden = !p;
  $("dl-strip").hidden = !p || downloadDone() || !["2", "3", "4", "5"].includes(setupStep);
}

function onProgress(p) {
  const wasDone = downloadDone();
  download = p;
  renderDownload();
  if (downloadDone() && !wasDone) {
    if (setupStep === "repair") {
      startEngine();
      leaveSetup();
      setState("carregando modelos…", "loading");
    } else if (setupStep === "5") renderTest();
  }
}

function startEngine() {
  if (engineReady || engineStarting) return;
  engineStarting = true;
  invoke("setup_start_engine");
}

function openSetup(step, redo) {
  setupRedo = redo;
  $("home").hidden = true;
  $("fatal").hidden = true;
  $("setup").hidden = false;
  $("gear").hidden = true;
  $("footer").hidden = true;
  if (!engineReady) setState(step === "repair" ? "baixando arquivos…" : "configuração inicial", "loading");
  resize(SETUP_HEIGHT);
  showStep(step);
}

// Back home (or to the loading home, after the repair download).
function leaveSetup() {
  showStep(null);
  $("setup").hidden = true;
  $("gear").hidden = false;
  $("footer").hidden = false;
  $("home").hidden = false;
  resize(homeHeight());
}

function showStep(step) {
  if (setupStep === "3" && step !== "3") invoke("setup_meter", { mic: null }).catch(() => {});
  if (setupStep === "5" && step !== "5") disarmTest();
  setupStep = step;
  for (const section of document.querySelectorAll("#setup section")) section.hidden = section.dataset.step !== step;
  const n = Number(step);
  $("setup-steps").hidden = !n;
  $("setup-count").textContent = n ? n + " de 5" : "";
  [...$("setup-steps").children].forEach((bar, i) => (bar.className = i + 1 < n ? "d" : i + 1 === n ? "c" : ""));
  $("setup-close").hidden = !setupRedo;
  renderDownload();
  if (step === "1") checkPc();
  if (step === "2") findCable();
  if (step === "3") loadDevices();
  if (step === "4") renderGameStep();
  if (step === "5") enterTest();
  if (step === "repair") repair();
}

function checkLines(box, report) {
  box.replaceChildren();
  const icons = { Ok: ["ok", "✓"], Warn: ["warn", "!"], Block: ["bad", "✕"] };
  for (const line of report.lines) {
    const [cls, mark] = icons[line.level];
    const row = document.createElement("div");
    row.className = "chk";
    const ic = document.createElement("span");
    ic.className = "ic " + cls;
    ic.textContent = mark;
    const text = document.createElement("div");
    text.textContent = line.text;
    if (line.link) {
      const open = document.createElement("button");
      open.textContent = "Abrir site ↗";
      open.className = "gap";
      open.addEventListener("click", () => call("open_link", { target: line.link }).catch(() => {}));
      const wrap = document.createElement("div");
      wrap.append(open);
      text.append(wrap);
    }
    row.append(ic, text);
    box.append(row);
  }
}

async function checkPc() {
  $("pc-lines").innerHTML = '<div class="chk"><span class="ic run">…</span><div>Checando…</div></div>';
  $("pc-next").hidden = true;
  $("pc-close").hidden = true;
  let report;
  try {
    report = await call("setup_check_pc");
  } catch {
    $("pc-close").hidden = false;
    return;
  }
  if (setupStep !== "1") return;
  checkLines($("pc-lines"), report);
  $("pc-close").hidden = !report.blocked;
  $("pc-next").hidden = report.blocked;
}

async function findCable() {
  $("cable-next").hidden = true;
  cableName = await call("setup_find_cable").catch(() => null);
  if (setupStep !== "2") return;
  const found = !!cableName;
  $("cable-ic").className = "ic " + (found ? "ok" : "bad");
  $("cable-ic").textContent = found ? "✓" : "✕";
  $("cable-text").textContent = found ? "Encontrei o " + cableName + "." : 'Não encontrei o "CABLE Input" no seu PC.';
  $("cable-steps").hidden = found;
  $("cable-site").hidden = found;
  $("cable-check").hidden = found;
  $("cable-next").hidden = !found;
}

function meter(level) {
  const lit = Math.round(Math.min(1, Math.sqrt(level)) * LEVEL_BARS);
  [...$("su-meter").children].forEach((bar, i) => bar.classList.toggle("on", i < lit));
}

async function startMeter() {
  meter(0);
  const mic = $("su-mic").value;
  if (mic) await call("setup_meter", { mic }).catch(() => {});
}

async function loadDevices() {
  try {
    settings = await call("get_settings");
    setupDevices = await call("setup_devices");
  } catch {
    return;
  }
  if (setupStep !== "3") return;
  const { inputs, outputs, mic, headset } = setupDevices;
  fillSelect($("su-mic"), inputs.map((n) => ({ value: n, label: n })), mic);
  const phones = outputs.filter((n) => !n.toUpperCase().includes("CABLE"));
  const options = [{ value: "", label: "nenhum (sem fone)" }, ...phones.map((n) => ({ value: n, label: n }))];
  fillSelect($("su-headset"), options, phones.includes(headset) ? headset : "");
  const volume = setupRedo ? Math.round(settings.headset_volume * 100) : 30;
  $("su-volume").value = volume;
  $("su-volume-v").textContent = volume + "%";
  $("su-cable").textContent = cableName || settings.cable;
  renderBeep();
  startMeter();
}

function renderBeep() {
  $("su-beep").disabled = !$("su-headset").value;
}

async function saveDevices() {
  const headset = $("su-headset").value;
  const patch = {
    mic: $("su-mic").value,
    headset,
    use_headset: headset !== "",
    headset_volume: Number($("su-volume").value) / 100,
  };
  try {
    settings = await call("set_settings", { settings: { ...settings, ...patch } });
  } catch {
    return;
  }
  showStep("4");
}

async function renderGameStep() {
  renderKeys();
  if (!setupDevices) setupDevices = await call("setup_devices").catch(() => null);
  $("default-cable").hidden = !setupDevices || !setupDevices.default_output_is_cable;
}

function enterTest() {
  renderKeys();
  clearTest();
  renderTest();
}

// Waits for the download, then the models, then arms T (headset only, nothing to the game).
function renderTest() {
  if (setupStep !== "5") return;
  let ic = ["run", "↓"];
  let text = "Esperando o download terminar…";
  if (downloadDone() && !engineReady) {
    ic = ["run", "…"];
    text = "Carregando os modelos na placa…";
    startEngine();
  } else if (engineReady) {
    ic = ["ok", "✓"];
    text = "Modelos baixados e carregados na placa";
    if (!testArmed) {
      testArmed = true;
      invoke("setup_arm_test", { on: true });
    }
  }
  $("t-ic").className = "ic " + ic[0];
  $("t-ic").textContent = ic[1];
  $("t-status").textContent = text;
  $("t-finish").disabled = !engineReady;
}

function disarmTest() {
  if (!testArmed) return;
  testArmed = false;
  invoke("setup_arm_test", { on: false });
}

function clearTest() {
  $("t-result").hidden = true;
  $("t-meta").textContent = "";
  $("t-en").textContent = "";
}

function showTest(meta, en) {
  $("t-result").hidden = false;
  $("t-meta").textContent = meta;
  $("t-en").textContent = en || "";
}

function onTestNotification(n) {
  if (!testArmed) return;
  switch (n.state) {
    case "Recording":
      showTest("gravando…", "");
      break;
    case "Translating":
      showTest("traduzindo…", "");
      break;
    // An armed test phrase plays on the headset only, so it comes as Previewing.
    case "Previewing":
    case "Speaking":
      showTest("saiu no seu fone · " + seconds(n.latency_ms) + " s", n.en);
      break;
    case "Ignored":
      showTest("ignorado (" + (REASONS[n.reason] || n.reason) + ")", n.en);
      break;
    case "Error":
      showTest(n.message, "");
      break;
  }
}

async function finishSetup() {
  try {
    await call("setup_finish");
  } catch {
    return;
  }
  testArmed = false; // setup_finish disarmed it
  leaveSetup();
}

async function repair() {
  $("repair-lines").hidden = true;
  $("repair-close").hidden = true;
  let report;
  try {
    report = await call("setup_check_pc");
  } catch {
    $("repair-close").hidden = false;
    return;
  }
  if (report.blocked) {
    checkLines($("repair-lines"), report);
    $("repair-lines").hidden = false;
    $("repair-close").hidden = false;
  }
}

function wireSetup() {
  const quit = () => invoke("setup_quit");
  $("pc-close").addEventListener("click", quit);
  $("repair-close").addEventListener("click", quit);
  $("pc-next").addEventListener("click", () => showStep("2"));
  $("setup-close").addEventListener("click", leaveSetup);
  for (const back of document.querySelectorAll(".setup-back")) {
    back.addEventListener("click", () => showStep(String(Number(setupStep) - 1)));
  }
  for (const retry of document.querySelectorAll(".dl-retry")) {
    retry.addEventListener("click", () => call("setup_retry_download").catch(() => {}));
  }
  $("cable-site").addEventListener("click", () => call("open_link", { target: "VbCable" }).catch(() => {}));
  $("cable-check").addEventListener("click", findCable);
  $("cable-next").addEventListener("click", () => showStep("3"));
  $("su-mic").addEventListener("change", startMeter);
  $("su-headset").addEventListener("change", renderBeep);
  $("su-volume").addEventListener("input", (e) => ($("su-volume-v").textContent = e.target.value + "%"));
  $("su-beep").addEventListener("click", async () => {
    $("su-beep").disabled = true;
    const volume = Number($("su-volume").value) / 100;
    await call("setup_test_beep", { headset: $("su-headset").value, volume }).catch(() => {});
    renderBeep();
  });
  $("su-next").addEventListener("click", saveDevices);
  $("sound-settings").addEventListener("click", () => call("open_link", { target: "SoundSettings" }).catch(() => {}));
  $("game-next").addEventListener("click", () => showStep("5"));
  $("t-again").addEventListener("click", clearTest);
  $("t-finish").addEventListener("click", finishSetup);
  $("s-redo").addEventListener("click", () => {
    closeSettings();
    openSetup("1", true);
  });
}

(async () => {
  wireDrawer();
  wireTranslation();
  wireSounds();
  wireCapture();
  wireSettings();
  wireSetup();
  await listen("setup://needed", (e) => openSetup(e.payload.first_run ? "1" : "repair", false));
  await listen("setup://progress", (e) => onProgress(e.payload));
  await listen("setup://level", (e) => setupStep === "3" && meter(e.payload));
  await listen("engine://focus", (e) => onFocus(e.payload));
  await listen("engine://settings", (e) => onSettings(e.payload));
  await listen("engine://notification", (e) => onNotification(e.payload));
  await listen("engine://fatal", (e) => onFatal(e.payload));
  await listen("engine://profiles", (e) => onProfiles(e.payload));
  await listen("engine://sounds", (e) => onSounds(e.payload));
  await listen("engine://sound", (e) => onSound(e.payload));
  translationOn = await invoke("get_translation");
  renderTranslation();
  onSounds(await invoke("get_sounds"));
  onProfiles(await invoke("get_profiles"));
  await invoke("ui_ready");
})();
