export {};

const wall = document.querySelector<HTMLElement>(".feature-wall")!;
const browse = wall.querySelector<HTMLElement>(".wall-browse")!;
const search = wall.querySelector<HTMLInputElement>('input[type="search"]')!;
const gems = wall.querySelector<HTMLButtonElement>(".wall-gems")!;
const gemCount = gems.querySelector<HTMLElement>(".gem-count")!;
const rail = wall.querySelector<HTMLElement>(".wall-categories")!;
const filters = [...rail.querySelectorAll<HTMLButtonElement>("button")];
const empty = wall.querySelector<HTMLElement>(".wall-empty")!;
const dialog = wall.querySelector<HTMLDialogElement>(".wall-guide")!;
const content = dialog.querySelector<HTMLElement>(".guide-content")!;
const prev = dialog.querySelector<HTMLButtonElement>("[data-prev]")!;
const next = dialog.querySelector<HTMLButtonElement>("[data-next]")!;
const position = dialog.querySelector<HTMLElement>("nav > span")!;
const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const hover = matchMedia("(any-hover: hover)");
const previews = wall.querySelectorAll<HTMLVideoElement>("a video");
const cards = [...wall.querySelectorAll<HTMLElement>(".wall-grid article")].map(tile => {
  const template = tile.querySelector("template")!;
  const hash = tile.querySelector("a")!.hash;
  const title = tile.querySelector("h3")!.textContent!;
  const text = [
    title,
    tile.querySelector("p")!.textContent,
    tile.querySelector(".wall-tags")!.textContent,
    template.content.querySelector("p")!.textContent,
    template.content.querySelector(".guide-path")?.textContent,
  ].join(" ").toLowerCase();
  return { tile, hash, title, text, template };
});
let category = "";
let results = cards;
let current = 0;

function pausePreviews() {
  for (const video of previews) video.pause();
}

function loadPoster(video: HTMLVideoElement) {
  const poster = video.dataset.poster;
  if (!poster) return;
  video.poster = poster;
  delete video.dataset.poster;
}

function preview(video: HTMLVideoElement | null) {
  if (video && !reduced.matches && !dialog.open) {
    loadPoster(video);
    video.muted = true;
    void video.play().catch(() => {});
  }
}

const visibility = new IntersectionObserver(entries => {
  for (const entry of entries) {
    if (!entry.isIntersecting) (entry.target as HTMLVideoElement).pause();
  }
});

const posters = new IntersectionObserver(entries => {
  for (const entry of entries) {
    if (!entry.isIntersecting) continue;
    const video = entry.target as HTMLVideoElement;
    loadPoster(video);
    posters.unobserve(video);
  }
}, { rootMargin: "300px 0px" });

for (const video of previews) {
  visibility.observe(video);
  if (video.dataset.poster) posters.observe(video);
  const link = video.closest("a")!;
  link.addEventListener("pointerenter", e => {
    if (hover.matches && e.pointerType !== "touch") preview(video);
  });
  link.addEventListener("pointerleave", () => video.pause());
  video.addEventListener("playing", () => link.classList.add("playing"));
  video.addEventListener("pause", () => link.classList.remove("playing"));
}

reduced.addEventListener("change", () => {
  if (reduced.matches) {
    pausePreviews();
    content.querySelector("video")?.pause();
  }
});

function filter() {
  if (browse.getBoundingClientRect().top < 0) browse.scrollIntoView({ behavior: "instant" });
  pausePreviews();
  const query = search.value.trim().toLowerCase();
  const gemsOnly = gems.getAttribute("aria-pressed") === "true";
  const counts = new Map<string, number>();
  let matchingGems = 0;
  results = cards.filter(({ tile, text }) => {
    const id = tile.dataset.category!;
    const inSearch = text.includes(query);
    if (inSearch && tile.hasAttribute("data-gem") && (!category || category === id)) matchingGems++;
    const matches = (!gemsOnly || tile.hasAttribute("data-gem")) && inSearch;
    if (matches) {
      counts.set("", (counts.get("") ?? 0) + 1);
      counts.set(id, (counts.get(id) ?? 0) + 1);
    }
    tile.hidden = !matches || Boolean(category && category !== id);
    return !tile.hidden;
  });
  for (const button of filters) {
    const count = counts.get(button.value) ?? 0;
    button.setAttribute("aria-pressed", String(button.value === category));
    button.toggleAttribute("data-empty", count === 0);
  }
  gemCount.textContent = String(matchingGems);
  empty.hidden = results.length > 0;
}

function clearFilters() {
  category = "";
  search.value = "";
  gems.setAttribute("aria-pressed", "false");
  rail.scrollLeft = 0;
  filter();
}

for (const button of filters) {
  button.addEventListener("click", () => {
    category = button.value;
    filter();
    button.scrollIntoView({ inline: "nearest", block: "nearest", behavior: "instant" });
  });
}
search.addEventListener("input", filter);
search.addEventListener("keydown", e => {
  if (e.key !== "Escape") return;
  if (search.value) {
    search.value = "";
    filter();
  } else {
    search.blur();
  }
});
document.addEventListener("keydown", e => {
  if (e.key !== "/" || e.metaKey || e.ctrlKey || e.altKey || dialog.open) return;
  const target = e.target as HTMLElement | null;
  if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)) return;
  e.preventDefault();
  search.focus();
  search.select();
});
gems.addEventListener("click", () => {
  gems.setAttribute("aria-pressed", String(gems.getAttribute("aria-pressed") !== "true"));
  filter();
});
empty.querySelector("button")!.addEventListener("click", () => {
  clearFilters();
  search.focus();
});

function show(index: number, play = true, push = false) {
  pausePreviews();
  const n = results.length;
  current = (index + n) % n;
  const item = results[current];
  content.replaceChildren(item.template.content.cloneNode(true));
  content.scrollTop = 0;
  const video = content.querySelector("video");
  if (video) {
    video.muted = true;
    video.autoplay = play && !reduced.matches;
  }
  prev.disabled = next.disabled = n === 1;
  prev.querySelector("span")!.textContent = n === 1 ? "Previous" : results[(current + n - 1) % n].title;
  next.querySelector("span")!.textContent = n === 1 ? "Next" : results[(current + 1) % n].title;
  position.textContent = `${current + 1} / ${n}`;
  if (push) {
    history.pushState({ guide: true }, "", item.hash);
  } else if (location.hash !== item.hash) {
    history.replaceState(history.state, "", item.hash);
  }
  if (!dialog.open) dialog.showModal();
}

function openGuide(hash: string, play = false, push = false) {
  const item = cards.find(card => card.hash === hash);
  if (!item) {
    if (dialog.open) dialog.close();
    return;
  }
  if (dialog.open && results[current]?.hash === hash) return;
  if (item.tile.hidden) clearFilters();
  show(results.indexOf(item), play, push && !dialog.open);
}

wall.addEventListener("click", e => {
  if (e.defaultPrevented || e.button !== 0 || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
  const link = (e.target as Element).closest<HTMLAnchorElement>('a[aria-haspopup="dialog"]');
  if (!link) return;
  e.preventDefault();
  openGuide(link.hash, true, true);
});
prev.addEventListener("click", () => show(current - 1));
next.addEventListener("click", () => show(current + 1));
dialog.addEventListener("keydown", e => {
  if (e.target instanceof HTMLVideoElement || e.metaKey || e.altKey || e.ctrlKey || e.shiftKey) return;
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
  e.preventDefault();
  if (results.length > 1) show(current + (e.key === "ArrowLeft" ? -1 : 1));
});
dialog.addEventListener("click", e => {
  if (e.target === dialog) dialog.close();
});
dialog.addEventListener("close", () => {
  if (dialog.open) return;
  content.replaceChildren();
  if (location.hash !== results[current]?.hash) return;
  if (history.state?.guide) {
    history.back();
  } else {
    history.replaceState(history.state, "", location.pathname + location.search);
  }
});
addEventListener("popstate", () => openGuide(location.hash));
addEventListener("hashchange", () => openGuide(location.hash));
if (search.value) filter();
if (location.hash) openGuide(location.hash);
