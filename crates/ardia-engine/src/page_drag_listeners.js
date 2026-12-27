((hit) => {
  if (!hit) return false;
  const [node, x, y] = hit;
  const page = document.documentElement;
  if (page.clientWidth <= x || node.localName?.includes("-")) return false;
  const releases = ["click", "mouseup", "pointerup"];
  const kinds = [...releases, "dragstart", "mousedown", "mousemove", "pointerdown", "pointermove", "pointerrawupdate"];
  const isRoot = (element) => element === page || element === document.body;
  const spansPage = (element) => {
    if (isRoot(element)) return true;
    if (element.parentElement === document.body && getComputedStyle(element).display === "contents") return true;
    const box = element.getBoundingClientRect();
    return page.clientWidth > 0 && box.left < 1 && box.right > page.clientWidth - 1;
  };
  const scrollbar = 16;
  const onScrollbar = (element) => {
    const { direction, overflowX, overflowY } = getComputedStyle(element);
    const box = element === page ? { left: 0, right: page.clientWidth, bottom: page.clientHeight } : element.getBoundingClientRect();
    const scrolls = (overflow, content, seen) => content > seen && (element === page ? !/hidden|clip/.test(overflow) : /auto|scroll/.test(overflow));
    const down = scrolls(overflowY, element.scrollHeight, element.clientHeight);
    const across = scrolls(overflowX, element.scrollWidth, element.clientWidth);
    return (down && (x >= box.right - scrollbar || (direction === "rtl" && x < box.left + scrollbar))) || (across && y >= box.bottom - scrollbar);
  };
  for (let element = node; element; element = element.parentElement) {
    if (element.shadowRoot || onScrollbar(element)) return false;
    const rootHit = element === node && isRoot(element);
    const heard = getEventListeners(element);
    const listens = kinds.some((kind) => heard[kind]?.length && !(rootHit && releases.includes(kind)));
    if (listens && (element === node || !spansPage(element))) return false;
  }
  return true;
})(__HIT__)
