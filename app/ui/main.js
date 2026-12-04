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

let book = null; // ProfileBook from the engine
let editing = null; // { index: number | null, draft: Profile } while the drawer is open
let voices = [];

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
  const rows = book ? Math.ceil(book.profiles.length / 4) : 1;
  return 250 + rows * 55;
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
  await listen("engine://notification", (e) => onNotification(e.payload));
  await listen("engine://fatal", (e) => onFatal(e.payload));
  await listen("engine://profiles", (e) => onProfiles(e.payload));
  onProfiles(await invoke("get_profiles"));
  await invoke("ui_ready");
})();
