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
  const viewport = { box: { left: 0, right: innerWidth, bottom: innerHeight }, clientWidth: innerWidth, clientHeight: innerHeight };
  const onScrollbar = (element) => {
    const { direction, overflowX, overflowY, scrollbarWidth } = getComputedStyle(element);
    if (scrollbarWidth === "none") return false;
    const root = element === page;
    const { box, clientWidth, clientHeight } = root ? viewport : { box: element.getBoundingClientRect(), clientWidth: element.clientWidth, clientHeight: element.clientHeight };
    const { scrollWidth, scrollHeight } = root ? (document.scrollingElement ?? page) : element;
    const scrolls = (overflow) => (root ? !/hidden|clip/.test(overflow) : /auto|scroll/.test(overflow));
    const down = scrolls(overflowY) && scrollHeight > clientHeight;
    const across = scrolls(overflowX) && scrollWidth > clientWidth;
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
