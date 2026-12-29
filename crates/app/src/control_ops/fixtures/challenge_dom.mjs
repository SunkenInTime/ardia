import { readFileSync } from "node:fs";
import vm from "node:vm";

const plan = JSON.parse(readFileSync(process.argv[2], "utf8"));

const parseCompound = (text) => {
  const parts = { tag: null, ids: [], classes: [], attrs: [], nots: [] };
  let at = 0;
  const name = () => {
    const found = /^[A-Za-z0-9_-]+/.exec(text.slice(at));
    if (!found) {
      throw new Error(`unsupported selector ${text} at ${at}`);
    }
    at += found[0].length;
    return found[0];
  };
  if (/[A-Za-z]/.test(text[0] ?? "")) {
    parts.tag = name().toUpperCase();
  }
  while (at < text.length) {
    if (text[at] === "#") {
      at += 1;
      parts.ids.push(name());
    } else if (text[at] === ".") {
      at += 1;
      parts.classes.push(name());
    } else if (text[at] === "[") {
      const end = text.indexOf("]", at);
      const found = /^\[([A-Za-z0-9_-]+)(?:([*^$]?=)"([^"]*)")?\]$/.exec(text.slice(at, end + 1));
      if (!found) {
        throw new Error(`unsupported selector ${text} at ${at}`);
      }
      parts.attrs.push({ key: found[1], op: found[2], value: found[3] });
      at = end + 1;
    } else if (text.startsWith(":not(", at)) {
      let depth = 0;
      let end = at + 4;
      for (; end < text.length; end += 1) {
        if (text[end] === "(") {
          depth += 1;
        } else if (text[end] === ")") {
          depth -= 1;
          if (depth === 0) {
            break;
          }
        }
      }
      parts.nots.push(parseCompound(text.slice(at + 5, end)));
      at = end + 1;
    } else {
      throw new Error(`unsupported selector ${text} at ${at}`);
    }
  }
  return parts;
};

const attributeMatches = (actual, { op, value }) => {
  if (actual === undefined) {
    return false;
  }
  switch (op) {
    case undefined:
      return true;
    case "=":
      return actual === value;
    case "*=":
      return value !== "" && actual.includes(value);
    case "^=":
      return value !== "" && actual.startsWith(value);
    case "$=":
      return value !== "" && actual.endsWith(value);
    default:
      throw new Error(`unsupported attribute operator ${op}`);
  }
};

const matches = (el, parts) =>
  (parts.tag === null || el.tagName === parts.tag) &&
  parts.ids.every((id) => el.attrs.id === id) &&
  parts.classes.every((name) => (el.attrs.class ?? "").split(/\s+/).includes(name)) &&
  parts.attrs.every((attr) => attributeMatches(el.attrs[attr.key], attr)) &&
  parts.nots.every((inner) => !matches(el, inner));

class Element {
  constructor(spec, parent, page) {
    this.spec = spec;
    this.page = page;
    this.parentElement = parent;
    this.tagName = spec.tag.toUpperCase();
    this.attrs = spec.attrs ?? {};
    if (this.tagName === "TEXTAREA" || this.tagName === "INPUT") {
      this.value = spec.value ?? "";
    }
    this.children = (spec.children ?? []).map((child) => new Element(child, this, page));
  }

  get src() {
    const raw = this.attrs.src;
    if (raw === undefined) {
      return "";
    }
    try {
      return new URL(raw, this.page.href).href;
    } catch {
      return raw;
    }
  }

  contains(other) {
    for (let up = other; up; up = up.parentElement) {
      if (up === this) {
        return true;
      }
    }
    return false;
  }

  descendants() {
    return this.children.flatMap((child) => [child, ...child.descendants()]);
  }

  querySelectorAll(selector) {
    const parts = parseCompound(selector);
    return this.descendants().filter((el) => matches(el, parts));
  }

  querySelector(selector) {
    return this.querySelectorAll(selector)[0] ?? null;
  }

  undisplayed() {
    for (let up = this; up; up = up.parentElement) {
      if (up.spec.style?.display === "none") {
        return true;
      }
    }
    return false;
  }

  getBoundingClientRect() {
    const [x, y, width, height] = this.undisplayed() ? [0, 0, 0, 0] : (this.spec.box ?? [0, 0, 0, 0]);
    return { x, y, width, height, left: x, top: y, right: x + width, bottom: y + height };
  }
}

const computedStyle = (el) => {
  let visibility = "visible";
  for (let up = el; up; up = up.parentElement) {
    if (up.spec.style?.visibility) {
      visibility = up.spec.style.visibility;
      break;
    }
  }
  return {
    display: el.spec.style?.display ?? "block",
    visibility,
    opacity: String(el.spec.style?.opacity ?? 1),
  };
};

const facts = plan.frames.map((frame) => {
  const page = { href: frame.url };
  const root = new Element({ tag: "html", box: [0, 0, frame.width, frame.height], children: frame.nodes }, null, page);
  const everything = () => [root, ...root.descendants()];
  const document = {
    querySelectorAll: (selector) => {
      const parts = parseCompound(selector);
      return everything().filter((el) => matches(el, parts));
    },
    querySelector: (selector) => document.querySelectorAll(selector)[0] ?? null,
  };
  const context = vm.createContext({
    document,
    getComputedStyle: computedStyle,
    innerWidth: frame.width,
    innerHeight: frame.height,
    location: page,
    URL,
    URLSearchParams,
  });
  const read = JSON.parse(JSON.stringify(vm.runInContext(plan.expression, context)));
  return { ...read, top: frame.top };
});

process.stdout.write(JSON.stringify(facts));
