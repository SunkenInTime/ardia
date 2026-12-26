((hit) => {
  if (!hit) return false;
  const [node, x] = hit;
  const page = document.documentElement;
  if (page.clientWidth <= x) return false;
  const releases = ["click", "mouseup", "pointerup"];
  const kinds = [...releases, "dragstart", "mousedown", "mousemove", "pointerdown", "pointermove", "pointerrawupdate"];
  const isRoot = (element) => element === page || element === document.body;
  const spansPage = (element) => {
    if (isRoot(element)) return true;
    if (element.parentElement === document.body && getComputedStyle(element).display === "contents") return true;
    const box = element.getBoundingClientRect();
    return page.clientWidth > 0 && box.left < 1 && box.right > page.clientWidth - 1;
  };
  for (let element = node; element; element = element.parentElement) {
    if (element.shadowRoot) return false;
    const rootHit = element === node && isRoot(element);
    const heard = getEventListeners(element);
    const listens = kinds.some((kind) => heard[kind]?.length && !(rootHit && releases.includes(kind)));
    if (listens && (element === node || !spansPage(element))) return false;
  }
  return true;
})(__HIT__)
