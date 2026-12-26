export {};

const root = document.documentElement;
const bar = document.querySelector<HTMLElement>(".bar")!;
const track = document.querySelector<HTMLElement>(".scene-track")!;
const stage = track.querySelector<HTMLElement>(".scene-stage")!;
const viewport = stage.querySelector<HTMLElement>(".site-window")!;
const showcase = stage.querySelector<HTMLElement>(".showcase")!;
const plate = showcase.querySelector<HTMLElement>(".showcase-plate")!;
const demo = showcase.querySelector<HTMLElement>("[data-demo]")!;
const frame = demo.querySelector<HTMLIFrameElement>(".demo-frame")!;
const motion = matchMedia("(prefers-reduced-motion: no-preference)");
const sidebarWidth = 256;

interface Opening {
  x: number;
  y: number;
  width: number;
  height: number;
  radius: number;
}

function roundedBox(x: number, y: number, w: number, h: number, top: number, bottom = top) {
  return `M${x + top} ${y}h${w - 2 * top}a${top} ${top} 0 0 1 ${top} ${top}v${h - top - bottom}a${bottom} ${bottom} 0 0 1 ${-bottom} ${bottom}h${2 * bottom - w}a${bottom} ${bottom} 0 0 1 ${-bottom} ${-bottom}v${top + bottom - h}a${top} ${top} 0 0 1 ${top} ${-top}z`;
}

function mount() {
  root.setAttribute("data-takeover", "");
  const controller = new AbortController();
  const { signal } = controller;

  let distance = 0;
  let exit = 0;
  let paint: (at: number) => void;
  let tick = 0;
  let smooth = 0;
  let last = 0;
  let openings: Opening[] = [];
  let left = sidebarWidth;

  function measure() {
    const w = stage.clientWidth;
    const h = stage.clientHeight;
    const style = getComputedStyle(demo);
    const dw = parseFloat(style.width);
    if (!dw || !w || !h) return;
    const pageTop = Number(style.getPropertyValue("--page-top"));
    const topRadius = Number(style.getPropertyValue("--top-radius"));
    const unit = dw / parseFloat(frame.style.width || "1360");
    const top = pageTop * unit;
    const inset = 9 * unit;
    const natural = h * (dw - sidebarWidth * unit - inset) / w;
    const contentH = Math.max(natural, Math.min(natural * 1.16, h * .8 - top - inset));
    const scale = contentH / h;
    const height = contentH + top + inset;
    demo.style.height = height + "px";
    demo.style.setProperty("--unit", unit + "px");
    const x = (w - dw) / 2;
    const y = showcase.getBoundingClientRect().top - stage.getBoundingClientRect().top;
    showcase.style.scrollMarginTop = y - (parseFloat(getComputedStyle(root).scrollPaddingTop) || 0) + "px";
    const originY = y + top;
    distance = track.clientHeight - h;
    exit = distance + y;
    paint = at => {
      const t = at * at * (3 - 2 * at);
      const sidebar = left * unit;
      const contentW = dw - sidebar - inset;
      const originX = x + sidebar;
      const zoom = 1 + (scale - 1) * t;
      const width = w + (contentW - w) * t;
      const camera = width / contentW;
      const tx = originX * t;
      const ty = originY * t;
      plate.style.transform = `translate3d(${tx - x - sidebar * camera}px, ${ty - y - top * zoom / scale}px, 0) scale(${camera}, ${zoom / scale})`;
      const page = width / zoom;
      const full = Math.max(w, page);
      viewport.style.width = full > w + .5 ? full + "px" : "";
      viewport.style.transform = `translate3d(${tx}px, ${ty}px, 0) scale(${zoom})`;
      const radius = unit / scale * t;
      if (openings.length) {
        const across = unit * camera / zoom;
        const down = unit / scale;
        const outline = roundedBox(-w, 0, w + page, h, topRadius * radius, 8 * radius);
        const cuts = openings.map(box => roundedBox((box.x - left) * across, (box.y - pageTop) * down, box.width * across, box.height * down, box.radius * down));
        viewport.style.clipPath = `path(evenodd, "${outline}${cuts.join("")}")`;
        viewport.style.borderRadius = `${topRadius * radius}px 0 0 ${8 * radius}px`;
      } else {
        viewport.style.clipPath = `inset(0 ${full - page}px 0 0 round ${topRadius * radius}px ${topRadius * radius}px ${8 * radius}px ${8 * radius}px)`;
        viewport.style.borderRadius = "";
      }
      if (w <= 820) viewport.style.setProperty("--picker-scale", String((width / zoom - 32) / (w - 32)));
      bar.toggleAttribute("data-framed", t > .1);
      const interactive = at >= .8;
      stage.toggleAttribute("data-interactive", interactive);
      showcase.toggleAttribute("inert", !interactive);
    };
    const offset = scrollY;
    smooth = distance ? Math.min(1, Math.max(0, offset / distance)) : 1;
    paint(smooth);
    bar.toggleAttribute("data-past-demo", offset > exit);
  }

  function update(now: number) {
    tick = 0;
    const offset = scrollY;
    const target = distance ? Math.min(1, Math.max(0, offset / distance)) : 1;
    const dt = Math.max(0, Math.min(64, now - last));
    last = now;
    if (smooth !== target) {
      smooth += (target - smooth) * (1 - Math.exp(-dt / 66));
      if (Math.abs(target - smooth) < .001) smooth = target;
      else tick = requestAnimationFrame(update);
      paint(smooth);
    }
    bar.toggleAttribute("data-past-demo", offset > exit);
  }

  function scroll() {
    if (tick || (scrollY > exit && bar.hasAttribute("data-past-demo"))) return;
    last = performance.now();
    tick = requestAnimationFrame(update);
  }

  function navigate(hash: string, instant = false) {
    if (hash !== "#demo" && hash !== "#top") return;
    window.scrollTo({ top: hash === "#demo" ? distance : 0, behavior: instant ? "instant" : "smooth" });
  }

  bar.addEventListener("click", event => {
    if (event.defaultPrevented || event.button || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    const link = (event.target as Element).closest<HTMLAnchorElement>('a[data-section="demo"], a.mark');
    if (!link) return;
    event.preventDefault();
    const hash = link.dataset.section === "demo" ? "#demo" : "#top";
    if (location.hash !== hash) history.pushState(history.state, "", hash);
    navigate(hash);
  }, { capture: true, signal });

  demo.addEventListener("ardia-demo:page", event => {
    ({ left, openings } = (event as CustomEvent<{ left: number; openings: Opening[] }>).detail);
    demo.style.setProperty("--page-left", String(left));
    demo.toggleAttribute("data-openings", openings.length > 0);
    paint?.(smooth);
  }, { signal });
  window.addEventListener("hashchange", () => navigate(location.hash), { signal });
  window.addEventListener("scroll", scroll, { passive: true, signal });
  const leave = () => stage.toggleAttribute("data-elsewhere", demo.hasAttribute("data-engaged") && !demo.hasAttribute("data-host-hero"));
  const pages = new MutationObserver(leave);
  pages.observe(demo, { attributes: true, attributeFilter: ["data-engaged", "data-host-hero"] });
  leave();
  const observer = new ResizeObserver(measure);
  const layout = new MutationObserver(measure);
  layout.observe(demo, { attributes: true, attributeFilter: ["data-toolbar"] });
  for (const element of [stage, demo, frame, showcase]) observer.observe(element);
  measure();
  const anchor = document.getElementById(location.hash.slice(1));
  if (anchor && !track.contains(anchor)) anchor.scrollIntoView({ behavior: "instant" });
  else navigate(location.hash, true);
  return () => {
    controller.abort();
    root.removeAttribute("data-takeover");
    observer.disconnect();
    layout.disconnect();
    pages.disconnect();
    stage.removeAttribute("data-elsewhere");
    cancelAnimationFrame(tick);
    viewport.style.removeProperty("transform");
    viewport.style.removeProperty("clip-path");
    viewport.style.removeProperty("border-radius");
    viewport.style.removeProperty("width");
    demo.style.removeProperty("--page-left");
    viewport.style.removeProperty("--picker-scale");
    bar.removeAttribute("data-framed");
    bar.removeAttribute("data-past-demo");
    stage.removeAttribute("data-interactive");
    plate.style.removeProperty("transform");
    demo.removeAttribute("data-openings");
    demo.style.removeProperty("height");
    demo.style.removeProperty("--unit");
    showcase.style.removeProperty("scroll-margin-top");
    showcase.inert = false;
  };
}

let unmount: (() => void) | undefined;
function sync() {
  unmount?.();
  unmount = motion.matches ? mount() : undefined;
}
motion.addEventListener("change", sync);
sync();
