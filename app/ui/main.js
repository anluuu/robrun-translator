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
let translationOn = true;
let playing = null; // { name, progress } while a sound plays
let previewing = null; // name of a sound clicked in the window (headset only)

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
    const key = document.createElement("span");
    key.className = "key";
    key.textContent = s.key;
    const x = document.createElement("span");
    x.className = "x";
    x.textContent = "✕";
    x.title = "remover";
    x.addEventListener("click", async (e) => {
      e.stopPropagation();
      sounds = await call("remove_sound", { index: i }).catch(() => sounds);
      onSounds(sounds);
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
  renderPlaying();
}

function renderPlaying() {
  for (const tile of $("sounds").querySelectorAll(".s[data-name]")) {
    const on = playing !== null && tile.dataset.name === playing.name;
    tile.classList.toggle("playing", on);
    tile.querySelector(".progress i").style.width = on ? Math.round(playing.progress * 100) + "%" : "0";
  }
  $("playing").textContent = playing
    ? "tocando: " + playing.name + (previewing === playing.name ? " · só no seu fone" : " · também no seu fone")
    : "—";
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

function onSounds(list) {
  sounds = list;
  renderSounds();
  if (!editing) resize(homeHeight());
}

async function addFiles(paths) {
  for (const path of paths) {
    try {
      onSounds(await call("add_sound", { path }));
    } catch {
      // message already shown
    }
  }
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
