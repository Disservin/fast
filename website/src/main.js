import "./style.css";
import { currentTheme, onThemeChange, setUpThemePicker } from "./theme.js";

// Forest screenshots sit in docs/screenshots/, the other palettes in a folder each.
const shots = import.meta.glob(
  [
    "../../docs/screenshots/{analyse,database,train,play,tournament,settings}.png",
    "../../docs/screenshots/*/{analyse,database,train,play,tournament,settings}.png",
  ],
  { eager: true, import: "default", query: "?url" },
);

/** Find a screen's screenshot in a palette, falling back to Forest. */
function screenshot(name, theme) {
  const file = `${name.toLowerCase()}.png`;
  return (
    shots[`../../docs/screenshots/${theme}/${file}`] ??
    shots[`../../docs/screenshots/${file}`]
  );
}

const screens = [
  {
    name: "Analyse",
    description:
      "Compare UCI engines, explore variations and inspect evaluation, time and depth.",
    alt: "Analyse with a chessboard, Stockfish and Lc0 lines, scoresheet and evaluation graph",
  },
  {
    name: "Database",
    description:
      "Filter your games, find positions and review where you left your repertoire.",
    alt: "Database with game filters, a game table and board preview",
  },
  {
    name: "Train",
    description:
      "Practise opening lines with spaced repetition and drills from your own games.",
    alt: "Repertoire training with a chessboard, scheduled lines and grading controls",
  },
  {
    name: "Play",
    description:
      "Play an engine at your chosen strength, with clocks and optional premoves.",
    alt: "An engine game with a chessboard, clocks and scoresheet",
  },
  {
    name: "Tournament",
    description:
      "Run engine matches with fastchess and follow the games on live boards.",
    alt: "Live engine tournament overview with six live chessboards",
  },
  {
    name: "Settings",
    description:
      "Manage engines, option profiles, appearance and keyboard shortcuts.",
    alt: "Engine settings showing installed engines and their UCI options",
  },
];
const tablist = document.querySelector(".screen-tabs");
let selected = 0;

/** Show the chosen workspace screen and keep its accessible tab state in sync. */
function selectScreen(index, focus = false) {
  selected = index;
  const screen = screens[index];
  const image = screenshot(screen.name, currentTheme());
  tablist.querySelectorAll("button").forEach((tab, i) => {
    tab.setAttribute("aria-selected", String(i === index));
    tab.tabIndex = i === index ? 0 : -1;
    if (i === index && focus) tab.focus();
  });
  document.querySelector(".screen-caption .text-link").href =
    `./docs.html#${screen.name === "Tournament" ? "tournament" : screen.name.toLowerCase()}`;
  const img = document.querySelector("#screenshot");
  img.src = image;
  img.alt = screen.alt;
  const link = document.querySelector("#screenshot-link");
  link.href = image;
  link.setAttribute("aria-label", `Open full-size ${screen.name} screenshot`);
  document.querySelector("#screen-title").textContent = screen.name;
  document.querySelector("#screen-description").textContent =
    screen.description;
  document
    .querySelector("#screen-panel")
    .setAttribute("aria-labelledby", `tab-${index}`);
}

screens.forEach((screen, index) => {
  const tab = document.createElement("button");
  tab.type = "button";
  tab.id = `tab-${index}`;
  tab.textContent = screen.name;
  tab.setAttribute("role", "tab");
  tab.setAttribute("aria-controls", "screen-panel");
  tab.addEventListener("click", () => selectScreen(index));
  tab.addEventListener("keydown", (event) => {
    const targets = {
      ArrowRight: (index + 1) % screens.length,
      ArrowLeft: (index + screens.length - 1) % screens.length,
      Home: 0,
      End: screens.length - 1,
    };
    if (Object.hasOwn(targets, event.key)) {
      event.preventDefault();
      selectScreen(targets[event.key], true);
    }
  });
  tablist.append(tab);
});
setUpThemePicker();
onThemeChange(() => selectScreen(selected));
selectScreen(0);
