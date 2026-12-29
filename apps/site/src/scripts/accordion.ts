export {};

const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const easing = "cubic-bezier(0.22, 1, 0.36, 1)";
const running = new Map<HTMLDetailsElement, { animations: Animation[]; finish: () => void }>();
const isOpen = (details: HTMLDetailsElement) => details.open && !details.hasAttribute("data-closing");

reduced.addEventListener("change", () => {
  if (reduced.matches) {
    for (const slide of running.values()) slide.finish();
  }
});

function slide(details: HTMLDetailsElement, open: boolean) {
  if (isOpen(details) === open) return;
  const panel = details.querySelector<HTMLElement>(".panel")!;
  const text = panel.firstElementChild!;
  const height = details.open ? panel.getBoundingClientRect().height : 0;
  const opacity = details.open ? getComputedStyle(text).opacity : "0";
  running.get(details)?.animations.forEach((animation) => animation.cancel());
  running.delete(details);
  details.toggleAttribute("data-closing", !open);
  if (open) details.open = true;

  const settle = () => {
    if (!open) details.open = false;
    details.removeAttribute("data-closing");
  };
  if (reduced.matches) return settle();

  const duration = open ? 320 : 240;
  const animations = [
    panel.animate({ height: [`${height}px`, `${open ? panel.offsetHeight : 0}px`] }, { duration, easing, fill: "forwards" }),
    text.animate({ opacity: [opacity, open ? "1" : "0"] }, { duration: open ? 240 : 120, easing: "ease-out", fill: "forwards" }),
  ];
  const finish = () => {
    if (running.get(details)?.animations !== animations) return;
    settle();
    animations.forEach((animation) => animation.cancel());
    running.delete(details);
  };
  running.set(details, { animations, finish });
  animations[0].onfinish = finish;
}

for (const accordion of document.querySelectorAll<HTMLElement>("[data-accordion]")) {
  const all = [...accordion.querySelectorAll("details")];

  const show = (details: HTMLDetailsElement) => {
    for (const other of all) slide(other, other === details);
  };

  accordion.addEventListener("click", (event) => {
    const details = (event.target as Element).closest("summary")?.closest("details");
    if (!details) return;
    event.preventDefault();
    if (isOpen(details)) slide(details, false);
    else show(details);
  });

  const openLinked = () => {
    const linked = all.find((details) => details.id && `#${details.id}` === location.hash);
    if (!linked) return;
    show(linked);
    linked.scrollIntoView();
  };
  addEventListener("hashchange", openLinked);
  openLinked();
}
