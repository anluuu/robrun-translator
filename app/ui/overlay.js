// Status window over the game. The app decides what shows and when (overlay.rs in the engine);
// this only draws it. `null` fades the pill out; the app hides the window once it has faded.
const { listen } = window.__TAURI__.event;

const pill = document.getElementById("pill");
const text = document.getElementById("text");
const profile = document.getElementById("profile");

listen("overlay://view", ({ payload: view }) => {
  if (!view) {
    pill.classList.add("hidden");
    return;
  }
  pill.className = "pill " + view.kind;
  // "● gravando…": the pill's own red dot already says it.
  text.textContent = view.text.replace(/^● /, "");
  profile.textContent = view.profile;
});
