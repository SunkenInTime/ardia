import { readFileSync } from "node:fs";
import vm from "node:vm";

type Listener = (event: FakeEvent) => void;
type FakeEvent = { type?: string; target?: unknown; isTrusted?: boolean; preventDefault?: () => void; stopPropagation?: () => void };
type Message = Record<string, unknown>;

const SCRIPT = readFileSync(new URL("../ext/autofill.js", import.meta.url), "utf8");
const BOX = { width: 160, height: 24, left: 0, right: 160, top: 0, bottom: 24 };

export class FakeNode {
  page: Page;
  tagName: string;
  children: FakeNode[] = [];
  parent: FakeNode | null = null;
  shadow: FakeNode | null = null;
  listeners = new Map<string, Listener[]>();
  style: Record<string, string> = {};
  attrs = new Map<string, string>();
  type = "";
  form: FakeForm | null = null;
  private text = "";

  constructor(page: Page, tagName: string) {
    this.page = page;
    this.tagName = tagName.toUpperCase();
  }

  getAttribute(name: string): string | null {
    return this.attrs.get(name) ?? null;
  }

  get parentElement(): FakeNode | null {
    return this.parent;
  }

  querySelectorAll(selector: string): FakeInput[] {
    return this.page.select(selector, this);
  }

  get isConnected(): boolean {
    let node: FakeNode | null = this;
    while (node) {
      if (node === this.page.root) return true;
      node = node.parent;
    }
    return false;
  }

  get textContent(): string {
    return this.text;
  }

  set textContent(value: string) {
    for (const child of this.children) child.parent = null;
    this.children = [];
    this.text = value;
  }

  append(...nodes: FakeNode[]): void {
    for (const node of nodes) {
      node.parent = this;
      this.children.push(node);
    }
  }

  remove(): void {
    if (this.parent) this.parent.children = this.parent.children.filter((child) => child !== this);
    this.parent = null;
  }

  attachShadow(): FakeNode {
    const root = new FakeNode(this.page, "#shadow");
    root.parent = this;
    this.shadow = root;
    return root;
  }

  addEventListener(type: string, listener: Listener): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  dispatchEvent(): boolean {
    return true;
  }

  getBoundingClientRect() {
    return BOX;
  }

  click(): void {
    for (const listener of this.listeners.get("click") ?? []) listener({ isTrusted: true, preventDefault: () => {}, stopPropagation: () => {} });
  }

  closest(selector: string): FakeNode | null {
    const match = (node: FakeNode): boolean => {
      if (selector === "form") return node instanceof FakeForm;
      if (selector === 'button,input[type="submit"],input[type="button"]') {
        return node.tagName === "BUTTON" || (node.tagName === "INPUT" && (node.type === "submit" || node.type === "button"));
      }
      return false;
    };
    let current: FakeNode | null = this;
    while (current) {
      if (match(current)) return current;
      current = current.parent;
    }
    return null;
  }

  descendants(): FakeNode[] {
    return this.children.flatMap((child) => [child, ...child.descendants()]);
  }
}

export class FakeForm extends FakeNode {
  action = "";

  querySelectorAll(selector: string): FakeInput[] {
    return this.page.select(selector, this);
  }
}

export class FakeInput extends FakeNode {
  type: string;
  form: FakeForm | null;
  autocomplete = "";
  disabled = false;
  readOnly = false;
  private current = "";

  constructor(page: Page, type: string, form: FakeForm | null) {
    super(page, "input");
    this.type = type;
    this.form = form;
  }

  get value(): string {
    return this.current;
  }

  set value(next: string) {
    this.current = next;
  }

  focus(): void {
    this.page.focus(this);
  }
}

export class Page {
  root: FakeNode;
  activeElement: FakeNode | null = null;
  sent: Message[] = [];
  answer: (message: Message) => Promise<unknown> = async () => ({ ok: false });
  documentListeners = new Map<string, Listener[]>();
  extensionListener: ((message: Message, sender: { id: string }, reply: (value: unknown) => void) => void) | null = null;

  constructor(origin: string) {
    this.root = new FakeNode(this, "html");
    const page = this;
    const document = {
      documentElement: this.root,
      visibilityState: "visible",
      get activeElement() {
        return page.activeElement;
      },
      hasFocus: () => true,
      querySelectorAll: (selector: string) => this.select(selector, this.root),
      createElement: (tag: string) => new FakeNode(this, tag),
      addEventListener: (type: string, listener: Listener) => this.documentListeners.set(type, [...(this.documentListeners.get(type) ?? []), listener]),
    };
    const chrome = {
      runtime: {
        id: "companion",
        sendMessage: (message: Message) => {
          this.sent.push(message);
          return this.answer(message);
        },
        onMessage: { addListener: (listener: Page["extensionListener"]) => (this.extensionListener = listener) },
      },
    };
    const context = vm.createContext({
      document,
      chrome,
      URL,
      location: { origin, href: `${origin}/` },
      Event: class {
        type: string;
        constructor(type: string) {
          this.type = type;
        }
      },
      HTMLInputElement: FakeInput,
      HTMLFormElement: FakeForm,
      Element: FakeNode,
      getComputedStyle: () => ({ visibility: "visible", display: "block", opacity: "1" }),
    });
    context.window = context;
    context.top = context;
    vm.runInContext(SCRIPT, context);
  }

  select(selector: string, scope: FakeNode): FakeInput[] {
    const inputs = scope.descendants().filter((node): node is FakeInput => node instanceof FakeInput);
    if (selector === "input") return inputs;
    if (selector === "input[type=password]") return inputs.filter((input) => input.type === "password");
    if (selector === 'input[autocomplete="one-time-code"]') return inputs.filter((input) => input.autocomplete === "one-time-code");
    throw new Error(`the fake page doesn't know ${selector}`);
  }

  group(parent: FakeNode = this.root): FakeNode {
    const div = new FakeNode(this, "div");
    parent.append(div);
    return div;
  }

  form(): FakeForm {
    const form = new FakeForm(this, "form");
    this.root.append(form);
    return form;
  }

  input(parent: FakeNode, type: string): FakeInput {
    const input = new FakeInput(this, type, parent instanceof FakeForm ? parent : null);
    parent.append(input);
    return input;
  }

  button(parent: FakeNode, type = "submit"): FakeNode {
    const button = new FakeNode(this, "button");
    button.type = type;
    button.form = parent instanceof FakeForm ? parent : null;
    parent.append(button);
    return button;
  }

  typeInput(input: FakeInput, value: string, trusted = true): void {
    input.value = value;
    for (const listener of this.documentListeners.get("input") ?? []) listener({ target: input, isTrusted: trusted });
  }

  clickNode(node: FakeNode, trusted = true): void {
    for (const listener of this.documentListeners.get("click") ?? []) listener({ target: node, isTrusted: trusted });
  }

  submitForm(form: FakeForm, trusted = true): void {
    for (const listener of this.documentListeners.get("submit") ?? []) listener({ target: form, isTrusted: trusted });
  }

  focus(node: FakeNode): void {
    this.activeElement = node;
    for (const listener of this.documentListeners.get("focusin") ?? []) listener({ target: node, isTrusted: true });
  }

  picker(): FakeNode {
    const host = this.root.children.find((node) => node.tagName === "CLOUD-VAULT-KEY");
    const panel = host?.shadow?.children.find((node) => node.tagName === "DIV");
    if (!panel) throw new Error("the picker isn't showing");
    return panel;
  }

  send(message: Message): unknown {
    let answer: unknown = null;
    this.extensionListener?.(message, { id: "companion" }, (value) => (answer = value));
    return answer;
  }
}

export const settle = () => new Promise((done) => setImmediate(done));
