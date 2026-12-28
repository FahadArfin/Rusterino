const views = {
  chat: [
    "Rusterino chat with a highlighted mention and three platform tabs",
    "Hover a message to reply.",
  ],
  picker: [
    "7TV emote grid and preview in the Rusterino picker",
    "Press Ctrl + E to browse emotes.",
  ],
  pause: [
    "Scrolled chat with the More messages below banner",
    "Click the banner to return to live chat.",
  ],
};
function switcher(key, select) {
  const buttons = document.querySelectorAll("[data-" + key + "]");
  for (const button of buttons) {
    button.addEventListener("click", () => {
      for (const option of buttons)
        option.setAttribute("aria-pressed", String(option === button));
      select(button.dataset[key]);
    });
  }
}
switcher("view", (view) => {
  const shot = document.getElementById("shot");
  shot.src = view + ".png";
  shot.alt = views[view][0];
  document.getElementById("full").href = shot.src;
  document.getElementById("caption").textContent =
    "Sample chat · " + views[view][1];
});
switcher("n", (n) => {
  for (const panel of document.querySelectorAll("[data-count]"))
    panel.hidden = panel.dataset.count !== n;
});
function openVerification() {
  if (location.hash === "#verify")
    document.getElementById("verify").open = true;
}
window.addEventListener("hashchange", openVerification);
openVerification();
