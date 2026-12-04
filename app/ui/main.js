// Main window: engine state, profile row and the "ajustar efeitos" drawer.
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
// Waiting for a key press: { file } for a sound, { file: null } for "Parar". `message` is
// what the line under the grid says (the prompt, or why the last key was refused).
let capturing = null;
let captureQueue = []; // files of sounds just added, still waiting for a key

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
  switch (n.state) {
    case "Ready":
      setState("pronto", "ready");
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
  $("home").hidden = true;
  $("drawer").hidden = true;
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
  if (!editing) resize(homeHeight());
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
  line.classList.toggle("capture", capturing !== null);
  if (capturing) {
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
  capturing = null;
  if (stopAll) captureQueue = [];
  if (nextCapture()) return;
  if ($("warn").textContent === GAME_HINT) $("warn").hidden = true;
  renderSounds();
}

async function pickKey(key) {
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
        // Brought over the game by the summon key: Esc sends it back (no-op otherwise).
        if (e.code === "Escape") invoke("hide_main").catch(() => {});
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

function onSounds(board) {
  sounds = board.sounds;
  stopKey = board.stop_key;
  if (capturing && captureTarget(capturing.file) === null) capturing = null; // its sound was removed
  renderSounds();
  if (!editing) resize(homeHeight());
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
        if (!editing) addFiles(e.payload.paths);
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
  resize(640);
}

function closeDrawer() {
  editing = null;
  $("drawer").hidden = true;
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

(async () => {
  wireDrawer();
  wireTranslation();
  wireSounds();
  wireCapture();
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
