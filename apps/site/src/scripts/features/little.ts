import { hand, smooth, sweep, type Scene } from "./conductor";
import { springs } from "./spring";

const arrive = { response: 0.46, damping: 0.78 };
const opening = { response: 0.44, damping: 0.84 };
const closing = { response: 0.26, damping: 1 };
const readable = 128;

export function little(card: HTMLElement, touched: () => void): Scene {
  const find = <T extends HTMLElement>(name: string) => card.querySelector<T>(`[data-little-${name}]`)!;
  const [stage, frame, article, link, close, latest, chat] = ["stage", "window", "article", "link", "close", "latest", "chat"].map((name) => find(name));
  const cursor = hand(card.querySelector<HTMLElement>("[data-hand]")!);
  const found = card.querySelector<HTMLElement>('[data-little-line="found"]')!;
  let turn = 0;

  const sent = [...chat.querySelectorAll<HTMLElement>(".mine")];
  const shade = () => {
    const { top, height } = chat.getBoundingClientRect();
    for (const bubble of sent) {
      bubble.style.setProperty("--at", (bubble.getBoundingClientRect().top - top).toFixed(1));
      bubble.style.setProperty("--tall", height.toFixed(1));
    }
  };
  new ResizeObserver(shade).observe(chat);

  const lines = Object.fromEntries(
    ["typing", "found", "link", "reply"].map((name) => {
      const line = card.querySelector<HTMLElement>(`[data-little-line="${name}"]`)!;
      const shown = line.style.getPropertyValue("--in") === "0" ? 0 : 1;
      return [name, springs({ shown }, arrive, ({ shown: at }) => {
        line.style.setProperty("--in", Math.max(0, at).toFixed(4));
        line.style.setProperty("--rows", `${Math.max(0, at).toFixed(4)}fr`);
        if (name === "typing") line.toggleAttribute("data-typing", at > 0);
        shade();
      })];
    }),
  );
  const pop = springs({ open: 1 }, opening, ({ open }) => {
    frame.style.transform = `scale(${(0.5 + 0.5 * open).toFixed(4)})`;
    frame.style.opacity = Math.min(1, Math.max(0, open * 2.2 - 0.2)).toFixed(3);
    frame.style.visibility = open < 0.06 ? "hidden" : "visible";
  });
  const scroll = (y: number) => (article.style.transform = `translate3d(0, ${(-y).toFixed(2)}px, 0)`);

  const spot = (node: Element, across: number, down: number) => {
    const from = stage.getBoundingClientRect();
    const box = node.getBoundingClientRect();
    return [box.left - from.left + box.width * across, box.top - from.top + box.height * down] as const;
  };
  const show = () => {
    const [x, y] = spot(link, 0.5, 0.4);
    frame.style.setProperty("--from", `${(x - frame.offsetLeft).toFixed(1)}px ${(y - frame.offsetTop).toFixed(1)}px`);
    scroll(0);
    card.setAttribute("data-open", "");
    pop.to({ open: 1 }, { feel: opening });
  };
  const hide = () => {
    card.removeAttribute("data-open");
    pop.to({ open: 0 }, { feel: closing });
  };
  link.addEventListener("click", () => {
    touched();
    show();
  });
  close.addEventListener("click", () => {
    touched();
    hide();
  });

  return {
    card,
    reset() {
      turn++;
      hide();
      latest.textContent = "Where are we going in February?";
      for (const line of Object.values(lines)) line.to({ shown: 0 }, { feel: closing });
    },
    stop() {
      turn++;
      cursor.hide();
      link.removeAttribute("data-pressed");
      lines.typing.jump({ shown: 0 });
      latest.textContent = lines.reply.goal.shown ? "Yes. Booking flights now" : "Kirkjufell - Wikipedia";
      found.setAttribute("data-followed", "");
      for (const name of ["found", "link"]) lines[name].to({ shown: 1 }, { feel: arrive });
    },
    async play(wait) {
      const mine = turn;
      const alive = () => mine === turn;
      lines.typing.to({ shown: 1 }, { feel: arrive });
      await wait(1150);
      lines.typing.jump({ shown: 0 });
      lines.found.to({ shown: 1 }, { feel: arrive });
      found.removeAttribute("data-followed");
      latest.textContent = "Found it";
      await wait(480);
      found.setAttribute("data-followed", "");
      lines.link.to({ shown: 1 }, { feel: arrive });
      latest.textContent = "Kirkjufell - Wikipedia";
      await wait(850);
      cursor.show(stage.clientWidth * 0.86, stage.clientHeight * 0.8);
      await wait(260);
      cursor.glide(...spot(link, 0.56, 0.5));
      await wait(980);
      cursor.press();
      link.setAttribute("data-pressed", "");
      await wait(150);
      cursor.release();
      link.removeAttribute("data-pressed");
      show();
      await wait(1300);
      await sweep(1500, smooth, (t) => scroll(readable * t), alive);
      await wait(1100);
      cursor.glide(...spot(close.firstElementChild!, 0.5, 0.5));
      await wait(1050);
      cursor.press();
      await wait(140);
      cursor.release();
      hide();
      await wait(750);
      cursor.hide();
      lines.reply.to({ shown: 1 }, { feel: arrive });
      latest.textContent = "Yes. Booking flights now";
      await wait(2200);
    },
  };
}
