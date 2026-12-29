import { calm, springs, whenSeen } from "./features/spring.ts";

const design = 660;
const travel = 308;
const catchRadius = 84;
const slop = 5;
const carry = { response: 0.34, damping: 0.86 };
const swallow = { response: 0.3, damping: 1 };

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

function install(root: HTMLElement) {
  const app = root.querySelector<HTMLElement>("[data-app]")!;
  const folders = [...root.querySelectorAll<HTMLElement>("[data-folder], [data-front]")];
  const download = root.closest("section")!.querySelector<HTMLAnchorElement>("[data-download]")!;
  const unit = () => root.clientWidth / design;
  let held: { id: number; x: number; y: number; moved: boolean } | undefined;
  let busy = false;
  let finishMotion: (() => void) | undefined;
  const waitForMotion = (ms: number) =>
    new Promise<void>((resolve) => {
      if (calm()) return resolve();
      const finish = () => {
        clearTimeout(timer);
        finishMotion = undefined;
        resolve();
      };
      const timer = setTimeout(finish, ms);
      finishMotion = finish;
    });

  const icon = springs({ x: 0, y: 0, size: 1, shown: 1 }, carry, ({ x, y, size, shown }) => {
    const u = unit();
    app.style.transform = `translate3d(${(x * u).toFixed(2)}px, ${(y * u).toFixed(2)}px, 0) scale(${size.toFixed(4)})`;
    app.style.opacity = shown.toFixed(3);
  });
  const folder = springs({ size: 1 }, { response: 0.32, damping: 0.55 }, ({ size }) => {
    for (const layer of folders) layer.style.transform = `scale(${size.toFixed(4)})`;
  });
  const over = (yes: boolean) => {
    if (root.hasAttribute("data-over") === yes) return;
    root.toggleAttribute("data-over", yes);
    folder.to({ size: yes ? 1.07 : 1 });
  };
  const near = () => Math.hypot(icon.at.x - travel, icon.at.y) < catchRadius;
  const settle = () => {
    over(false);
    root.removeAttribute("data-carrying");
    icon.to({ x: 0, y: 0, size: 1 }, { feel: carry });
  };

  const drop = async () => {
    busy = true;
    over(true);
    icon.to({ x: travel, y: 10, size: 0.42 }, { feel: swallow });
    await waitForMotion(260);
    icon.to({ shown: 0 }, { feel: swallow });
    over(false);
    folder.kick({ size: 2.2 });
    download.click();
    await pause(1100);
    icon.jump({ x: 0, y: 0, size: 0.94 });
    root.removeAttribute("data-carrying");
    icon.to({ size: 1, shown: 1 }, { feel: carry });
    busy = false;
  };
  const glide = async () => {
    busy = true;
    root.setAttribute("data-carrying", "");
    icon.to({ x: travel, y: 0, size: 1.05 }, { feel: { response: 0.5, damping: 1 } });
    await waitForMotion(340);
    await drop();
  };

  app.addEventListener("pointerdown", (event) => {
    if (busy || !event.isPrimary || event.button !== 0) return;
    app.setPointerCapture(event.pointerId);
    held = { id: event.pointerId, x: event.clientX - icon.at.x * unit(), y: event.clientY - icon.at.y * unit(), moved: false };
    icon.to({ size: 1.05 }, { feel: carry });
  });
  app.addEventListener("pointermove", (event) => {
    if (held?.id !== event.pointerId) return;
    const x = (event.clientX - held.x) / unit();
    const y = (event.clientY - held.y) / unit();
    if (!held.moved && Math.hypot(x, y) < slop) return;
    held.moved = true;
    root.setAttribute("data-carrying", "");
    icon.jump({ x, y });
    over(near());
  });
  const letGo = (event: PointerEvent) => {
    if (held?.id !== event.pointerId) return;
    const { moved } = held;
    held = undefined;
    if (event.type === "pointercancel") return settle();
    if (!moved) return void glide();
    if (near()) void drop();
    else settle();
  };
  app.addEventListener("pointerup", letGo);
  app.addEventListener("pointercancel", letGo);

  matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", () => {
    if (!calm()) return;
    root.removeAttribute("data-undrawn");
    root.removeAttribute("data-drawn");
    icon.jump(icon.goal);
    folder.jump(folder.goal);
    finishMotion?.();
  });

  if (calm()) return;
  root.setAttribute("data-undrawn", "");
  whenSeen(root, () => {
    if (!root.hasAttribute("data-undrawn") || calm()) return;
    root.removeAttribute("data-undrawn");
    root.setAttribute("data-drawn", "");
  });
}

for (const root of document.querySelectorAll<HTMLElement>("[data-installer]")) install(root);
