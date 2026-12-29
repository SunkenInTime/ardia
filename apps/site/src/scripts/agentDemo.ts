const reduced = matchMedia("(prefers-reduced-motion: reduce)");

type State = "idle" | "running" | "stopped" | "done";

function mount(root: HTMLElement) {
  const beats = root.dataset.beats!.split(" ").map(Number);
  const replay = root.querySelector<HTMLButtonElement>("[data-agent-replay]")!;
  const stage = root.querySelector<HTMLElement>("[data-agent-start]")!;
  let visible = false;
  let startedAt = 0;
  let remaining = 0;
  let timer: number | undefined;

  function update(step: number, state: State) {
    root.dataset.step = String(step);
    root.dataset.reached = Array.from({ length: step }, (_, index) => index + 1).join(" ");
    root.dataset.state = state;
  }

  function schedule() {
    const paused = !visible || document.hidden;
    root.toggleAttribute("data-paused", paused);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      timer = undefined;
      remaining -= performance.now() - startedAt;
    }
    if (root.dataset.state !== "running" || paused) return;
    startedAt = performance.now();
    timer = window.setTimeout(() => {
      timer = undefined;
      const step = Number(root.dataset.step) + 1;
      if (step > beats.length) return update(step, "done");
      remaining = beats[step - 1];
      update(step, "running");
      schedule();
    }, remaining);
  }

  function restart() {
    window.clearTimeout(timer);
    timer = undefined;
    root.removeAttribute("data-pill-hidden");
    update(0, "idle");
    void root.offsetWidth;
    remaining = beats[0];
    update(1, "running");
    schedule();
  }

  function finish() {
    update(beats.length + 1, "done");
    schedule();
  }

  const picks = document.querySelectorAll<HTMLButtonElement>("[data-agent-pick]");
  for (const pick of picks) {
    pick.addEventListener("click", () => {
      for (const other of picks) other.setAttribute("aria-pressed", String(other === pick));
      for (const part of root.querySelectorAll<HTMLElement>("[data-for]")) part.hidden = part.dataset.for !== pick.dataset.agentPick;
      const { top, bottom } = stage.getBoundingClientRect();
      if (bottom > innerHeight || top < 0) {
        root.scrollIntoView({ block: root.offsetHeight > innerHeight ? "start" : "end", behavior: reduced.matches ? "auto" : "smooth" });
      }
      if (reduced.matches) finish();
      else restart();
    });
  }

  if (!reduced.matches) update(0, "idle");
  reduced.addEventListener("change", () => {
    if (reduced.matches && (root.dataset.state === "idle" || root.dataset.state === "running")) finish();
  });
  replay.addEventListener("click", restart);
  root.querySelector("[data-agent-stop]")!.addEventListener("click", () => {
    if (root.dataset.state !== "running") return;
    update(Number(root.dataset.step), "stopped");
    schedule();
    replay.focus({ preventScroll: true });
  });
  root.querySelector("[data-agent-hide]")!.addEventListener("click", () => {
    root.setAttribute("data-pill-hidden", "");
    replay.focus({ preventScroll: true });
  });

  new IntersectionObserver((entries) => {
    visible = entries[entries.length - 1].isIntersecting;
    schedule();
  }).observe(root);
  new IntersectionObserver((entries) => {
    if (entries[entries.length - 1].isIntersecting && root.dataset.state === "idle" && !reduced.matches) {
      visible = true;
      restart();
    }
  }, { threshold: 0.6 }).observe(stage);
  document.addEventListener("visibilitychange", schedule);
}

document.querySelectorAll<HTMLElement>("[data-agent-demo]").forEach(mount);

export {};
