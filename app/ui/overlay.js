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
  text.textContent = view.text;
  profile.textContent = view.profile;
});
