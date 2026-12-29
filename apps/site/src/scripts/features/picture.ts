import { hand, type Scene } from "./conductor";
import { calm, springs, whileVisible } from "./spring";

type Point = { x: number; y: number };
type Place = "home" | "corner";

const throwFeel = { response: 0.9, damping: 0.9 };
const liftFeel = { response: 0.66, damping: 0.84 };
const inset = 12;
const flingSpeed = 350;
const cornerPull = 80;
const ends = ["pointerup", "pointercancel", "lostpointercapture"] as const;
const velocityWindow = 100;
const velocityStale = 50;

export function picture(card: HTMLElement, touched: () => void): Scene {
  const stage = card.querySelector<HTMLElement>("[data-picture-stage]")!;
  const film = card.querySelector<HTMLElement>("[data-picture-film]")!;
  const slot = card.querySelector<HTMLElement>("[data-picture-slot]")!;
  const video = film.querySelector("video")!;
  const tabs = [...card.querySelectorAll<HTMLElement>("[data-picture-tab]")];
  const cursor = hand(card.querySelector<HTMLElement>("[data-hand]")!);
  const pages = [...card.querySelectorAll<HTMLElement>("[data-page]")];
  const elapsed = card.querySelector<HTMLElement>("[data-film-elapsed]")!;
  const left = card.querySelector<HTMLElement>("[data-film-left]")!;
  const track = card.querySelector<HTMLElement>("[data-film-track]")!;

  let place: Place = "corner";
  let corner = { right: true, bottom: true };
  let loose: Point | undefined;
  let paused = calm();
  const radius = parseFloat(getComputedStyle(film).borderRadius);

  const body = springs({ x: 0, y: 0, size: 1 }, liftFeel, ({ x, y, size }) => {
    film.style.transform = `translate3d(${x.toFixed(2)}px, ${y.toFixed(2)}px, 0) scale(${size.toFixed(4)})`;
    const home = Math.min(1, Math.max(0, (size - 1) / Math.max(0.01, slotSize() - 1)));
    film.style.borderRadius = `${((radius + (6 - radius) * home) / size).toFixed(2)}px`;
  });

  let slotScale = 1;
  function slotSize() {
    return slotScale;
  }
  const bounds = () => ({ x: stage.clientWidth - film.offsetWidth - inset, y: stage.clientHeight - film.offsetHeight - inset });
  const cornerAt = ({ right, bottom }: typeof corner) => {
    const far = bounds();
    return { x: right ? far.x : inset, y: bottom ? far.y : inset };
  };
  const target = () => {
    if (place === "home") {
      const from = stage.getBoundingClientRect();
      const box = slot.getBoundingClientRect();
      slotScale = Math.max(box.width / film.offsetWidth, box.height / film.offsetHeight);
      return { x: box.left - from.left, y: box.top - from.top, size: slotScale };
    }
    const far = bounds();
    const spot = loose ? { x: Math.min(Math.max(loose.x, inset), far.x), y: Math.min(Math.max(loose.y, inset), far.y) } : cornerAt(corner);
    return { ...spot, size: 1 };
  };

  const show = (page: "video" | "notes", moving = true) => {
    for (const tab of tabs) tab.toggleAttribute("data-current", tab.dataset.pictureTab === page);
    for (const view of pages) view.hidden = view.dataset.page !== page;
    const next: Place = page === "video" ? "home" : "corner";
    if (next === "corner" && place === "home") {
      corner = { right: true, bottom: true };
      loose = undefined;
    }
    place = next;
    film.toggleAttribute("data-home", place === "home");
    if (moving) body.to(target(), { feel: liftFeel });
    else body.jump(target());
  };

  const play = () => {
    paused = false;
    void video.play().catch(() => {});
  };
  const pause = () => {
    paused = true;
    video.pause();
  };

  film.setAttribute("data-placed", "");
  show(calm() ? "notes" : "video", false);

  for (const tab of tabs) {
    tab.addEventListener("click", () => {
      touched();
      show(tab.dataset.pictureTab as "video" | "notes");
    });
  }

  film.addEventListener("click", (event) => {
    const action = (event.target as Element).closest<HTMLElement>("[data-film]")?.dataset.film;
    if (!action || film.hasAttribute("data-held")) return;
    touched();
    if (action === "back") show("video");
    if (action === "play") (video.paused ? play : pause)();
  });

  const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;
  const report = () => {
    if (!video.duration) return;
    elapsed.textContent = clock(video.currentTime);
    left.textContent = `−${clock(Math.ceil(video.duration - video.currentTime))}`;
    track.style.transform = `scaleX(${(video.currentTime / video.duration).toFixed(4)})`;
  };
  for (const type of ["timeupdate", "seeked", "loadedmetadata"]) video.addEventListener(type, report);
  for (const type of ["play", "pause"]) video.addEventListener(type, () => film.toggleAttribute("data-playing", !video.paused));
  whileVisible(stage, (visible) => {
    if (!visible) video.pause();
    else if (!paused) void video.play().catch(() => {});
  });

  film.addEventListener("pointerdown", (event) => {
    if (place !== "corner" || event.button !== 0) return;
    event.preventDefault();
    touched();
    const grab = { x: event.clientX - body.at.x, y: event.clientY - body.at.y };
    const from = { ...body.at };
    const samples = [{ t: event.timeStamp, x: event.clientX, y: event.clientY }];
    let moved = false;
    body.jump({ ...body.at });

    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      if (!moved) {
        if (Math.hypot(next.clientX - event.clientX, next.clientY - event.clientY) <= 3) return;
        moved = true;
        film.setPointerCapture(event.pointerId);
        film.setAttribute("data-held", "");
      }
      samples.push({ t: next.timeStamp, x: next.clientX, y: next.clientY });
      const far = bounds();
      const at = {
        x: Math.min(Math.max(next.clientX - grab.x, 0), far.x + inset),
        y: Math.min(Math.max(next.clientY - grab.y, 0), far.y + inset),
      };
      body.jump(at);
      loose = at;
    };
    const release = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      film.removeEventListener("pointermove", move);
      for (const type of ends) film.removeEventListener(type, release);
      film.removeAttribute("data-held");
      if (!moved) {
        body.to(target());
        return;
      }
      const recent = samples.filter(({ t }) => t >= next.timeStamp - velocityWindow);
      const [first] = recent;
      const final = samples[samples.length - 1];
      const span = first ? (final.t - first.t) / 1000 : 0;
      const live = recent.length > 1 && next.timeStamp - final.t <= velocityStale && span > 0;
      const speed = live ? { x: (final.x - first.x) / span, y: (final.y - first.y) / span } : { x: 0, y: 0 };
      if (Math.hypot(speed.x, speed.y) > flingSpeed) {
        const frame = stage.getBoundingClientRect();
        const heading = Math.atan2(speed.y, speed.x);
        const apart = ({ right, bottom }: typeof corner) => {
          const angle = Math.atan2((bottom ? frame.bottom : frame.top) - final.y, (right ? frame.right : frame.left) - final.x);
          return Math.abs(Math.atan2(Math.sin(angle - heading), Math.cos(angle - heading)));
        };
        corner = [true, false].flatMap((right) => [true, false].map((bottom) => ({ right, bottom }))).sort((a, b) => apart(a) - apart(b))[0];
        loose = undefined;
      } else {
        const near = [true, false]
          .flatMap((right) => [true, false].map((bottom) => ({ right, bottom })))
          .map((spot) => ({ spot, away: Math.hypot(cornerAt(spot).x - body.at.x, cornerAt(spot).y - body.at.y), was: Math.hypot(cornerAt(spot).x - from.x, cornerAt(spot).y - from.y) }))
          .sort((a, b) => a.away - b.away)[0];
        if (near.away <= cornerPull && near.was > cornerPull) {
          corner = near.spot;
          loose = undefined;
        }
      }
      body.to(target(), { feel: throwFeel, speed });
    };
    film.addEventListener("pointermove", move);
    for (const type of ends) film.addEventListener(type, release);
  });

  new ResizeObserver(() => body.jump(target())).observe(stage);

  const middle = (node: Element, across = 0.5, down = 0.5) => {
    const from = stage.getBoundingClientRect();
    const box = node.getBoundingClientRect();
    return [box.left - from.left + box.width * across, box.top - from.top + box.height * down] as const;
  };

  const click = async (tab: HTMLElement, page: "video" | "notes", wait: (ms: number) => Promise<void>) => {
    cursor.glide(...middle(tab, 0.62, 0.6));
    await wait(1000);
    cursor.press();
    await wait(110);
    show(page);
    await wait(90);
    cursor.release();
  };

  return {
    card,
    reset() {
      show("video");
      if (paused) play();
    },
    stop() {
      cursor.hide();
      if (place === "corner") body.to(target(), { feel: throwFeel });
    },
    async play(wait) {
      cursor.show(...middle(stage, 0.6, 0.78));
      await wait(700);
      await click(tabs[1], "notes", wait);
      await wait(700);
      cursor.glide(...middle(stage, 0.5, 0.72));
      await wait(2200);
      await click(tabs[0], "video", wait);
      await wait(700);
      cursor.hide();
      await wait(1500);
    },
  };
}
