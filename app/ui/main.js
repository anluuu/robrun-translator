// Shows the engine state. Text is Portuguese; event names come from engine_host.rs.
const { listen } = window.__TAURI__.event;
const { invoke } = window.__TAURI__.core;

const $ = (id) => document.getElementById(id);

const REASONS = {
  TooShort: "fala curta demais",
  Empty: "nada para enviar",
  Hallucination: "ruído",
  NoSpeech: "sem fala",
};

function setState(text, dotClass) {
  $("state").textContent = text;
  $("dot").className = "dot " + dotClass;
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
      $("latency").textContent = n.latency_ms + " ms";
      break;
    case "Ignored":
      setState("ignorado (" + (REASONS[n.reason] || n.reason) + ")", "ready");
      break;
    case "Error":
      setState("erro: " + n.message, "error");
      $("warn").textContent = n.message;
      $("warn").hidden = false;
      break;
    case "Warning":
      $("warn").textContent = n.message;
      $("warn").hidden = false;
      break;
  }
}

function onFatal(f) {
  setState("não deu para iniciar", "error");
  document.querySelectorAll(".line").forEach((line) => (line.hidden = true));
  const box = $("fatal");
  box.textContent = f.message + "\nConfira o settings.toml em " + f.data_dir + " e reinicie.";
  box.style.whiteSpace = "pre-wrap";
  box.hidden = false;
}

(async () => {
  await listen("engine://notification", (e) => onNotification(e.payload));
  await listen("engine://fatal", (e) => onFatal(e.payload));
  await invoke("ui_ready");
})();
