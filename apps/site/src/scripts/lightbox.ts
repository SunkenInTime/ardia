type Full = { src: string; w: number; h: number };

let dialog: HTMLDialogElement | null = null;

function build() {
  const d = document.createElement("dialog");
  d.className = "lightbox";
  d.setAttribute("aria-label", "Screenshot");
  d.addEventListener("click", () => d.close());
  d.addEventListener("close", () => d.replaceChildren());
  document.body.append(d);
  return d;
}

function open(button: HTMLElement) {
  let shots: Full[];
  try {
    shots = JSON.parse(button.dataset.lightbox ?? "[]");
  } catch {
    return;
  }
  if (!shots.length) return;
  dialog ??= build();
  const wrap = document.createElement("div");
  wrap.className = "lightbox-images";
  for (const s of shots) {
    const img = document.createElement("img");
    img.src = s.src;
    img.width = s.w;
    img.height = s.h;
    img.alt = shots.length > 1 ? "" : (button.dataset.lightboxAlt ?? "");
    img.decoding = "async";
    img.style.setProperty("--shot-width", `${Math.round(s.w / 2)}px`);
    wrap.append(img);
  }
  if (shots.length > 1) wrap.setAttribute("aria-label", button.dataset.lightboxAlt ?? "");
  dialog.replaceChildren(wrap);
  dialog.showModal();
  if (dialog.scrollWidth > dialog.clientWidth) {
    const d = dialog;
    const center = () => d.scrollTo({ left: (d.scrollWidth - d.clientWidth) / 2 });
    setTimeout(center, 0);
    wrap.querySelector("img")?.addEventListener("load", center, { once: true });
  }
}

document.addEventListener("click", (e) => {
  const button = (e.target as Element | null)?.closest<HTMLElement>(".zoom-hit");
  if (button) open(button);
});
