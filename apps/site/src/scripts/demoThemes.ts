import "../styles/demo-themes.css";
import { browserGradient, browserThemes, demoGradient, demoThemes } from "../data/demoThemes";

const panel = document.querySelector<HTMLElement>("[data-demo-themes]")!;
const stage = document.querySelector<HTMLElement>(".scene-stage")!;
const bar = document.querySelector<HTMLElement>(".bar")!;
const toggle = panel.querySelector<HTMLButtonElement>("button")!;
const options = panel.querySelector<HTMLElement>("[role=radiogroup]")!;
const name = panel.querySelector<HTMLElement>("output")!;

const palettes = {
  chrome: browserThemes.map(theme => ({ ...theme, gradient: browserGradient(theme) })),
  theme: demoThemes.map(theme => ({ ...theme, gradient: demoGradient(theme) })),
};

function selected<T extends { id: string }>(choices: T[], id: string | null) {
  return choices.find(choice => choice.id === id) ?? choices[0];
}

function apply() {
  const params = new URLSearchParams(location.search);
  const browser = selected(palettes.chrome, params.get("chrome"));
  const backdrop = selected(palettes.theme, params.get("theme"));
  stage.style.setProperty("--demo-gradient", backdrop.gradient);
  stage.style.setProperty("--browser-gradient", browser.gradient);
  stage.dataset.browserTone = browser.dark ? "dark" : "light";
  bar.dataset.themeInk = backdrop.bright ? "dark" : "light";

  const mode = panel.querySelector<HTMLInputElement>("input[name=surface]:checked")!.value === "chrome" ? "chrome" : "theme";
  const current = mode === "chrome" ? browser : backdrop;
  if (options.dataset.mode !== mode) {
    options.dataset.mode = mode;
    options.setAttribute("aria-label", mode === "chrome" ? "Browser colors" : "Painted backdrop");
    options.replaceChildren(...palettes[mode].map(theme => {
      const radio = document.createElement("input");
      radio.type = "radio";
      radio.name = mode;
      radio.value = theme.id;
      radio.setAttribute("aria-label", theme.name);
      radio.dataset.hint = theme.name;
      radio.style.setProperty("--swatch", theme.gradient);
      return radio;
    }));
  }
  options.querySelector<HTMLInputElement>(`[value="${current.id}"]`)!.checked = true;
  name.textContent = current.name;
}

panel.addEventListener("change", event => {
  const input = event.target as HTMLInputElement;
  if (options.contains(input)) {
    const url = new URL(location.href);
    url.searchParams.set(input.name, input.value);
    history.replaceState(history.state, "", url);
  }
  apply();
});
toggle.addEventListener("click", () => {
  options.hidden = !options.hidden;
  toggle.setAttribute("aria-expanded", String(!options.hidden));
});
window.addEventListener("popstate", apply);
apply();
panel.hidden = false;
