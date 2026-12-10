/** The app's interface palettes, in the order of Settings › Board & pieces. */
export const themes = [
  { id: "forest", name: "Forest" },
  { id: "obsidian", name: "Obsidian" },
  { id: "oled", name: "Pure black" },
  { id: "slate", name: "Slate" },
  { id: "plum", name: "Plum" },
  { id: "paper", name: "Paper" },
  { id: "sand", name: "Sand" },
];

const listeners = [];

/** Read the palette the page is showing, as set by the inline script in the page head. */
export function currentTheme() {
  const id = document.documentElement.dataset.theme;
  return themes.some((theme) => theme.id === id) ? id : "forest";
}

/** Call back with the palette id whenever the reader picks another palette. */
export function onThemeChange(listener) {
  listeners.push(listener);
}

/** Tint the mobile browser's toolbar with the page background. */
function syncBrowserColour() {
  const background = getComputedStyle(document.documentElement)
    .getPropertyValue("--bg")
    .trim();
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute("content", background);
}

/** Show the page in a palette, remember it for later visits and tell listeners. */
function applyTheme(id) {
  document.documentElement.dataset.theme = id;
  try {
    localStorage.setItem("fast-theme", id);
  } catch {
    // Private windows may refuse storage; the choice then lasts for this page only.
  }
  syncBrowserColour();
  listeners.forEach((listener) => listener(id));
}

/** Fill the palette menu in the top bar and switch the page when it changes. */
export function setUpThemePicker() {
  const picker = document.querySelector(".theme-picker");
  const select = picker?.querySelector("select");
  if (!select) return;
  for (const theme of themes) select.add(new Option(theme.name, theme.id));
  select.value = currentTheme();
  select.addEventListener("change", () => applyTheme(select.value));
  picker.hidden = false;
  syncBrowserColour();
}
