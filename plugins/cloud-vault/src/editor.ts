import { hostLabel } from "./mask.ts";
import type { Kind, Login, VaultItem } from "./items.ts";

export type Draft = { id?: string; title: string; username: string; password: string; url: string; totp: string };

export const EMPTY_DRAFT: Draft = { title: "", username: "", password: "", url: "", totp: "" };

export type PanelSource = {
  readonly epoch: number;
  generate(): Promise<string>;
  item(id: string): VaultItem | null;
  save(kind: Kind, data: unknown, id?: string): Promise<VaultItem | null>;
};

export function draftOf(item: VaultItem): Draft | null {
  if (item.kind !== "login") return null;
  const login = item.data as Login;
  return { id: item.id, title: login.title, username: login.username, password: login.password, url: login.urls[0] ?? "", totp: login.totp ?? "" };
}

export function loginFromDraft(draft: Draft, existing: Login | null): Record<string, unknown> {
  const others = existing ? existing.urls.slice(1) : [];
  const url = draft.url.trim();
  return {
    ...(existing ?? {}),
    title: draft.title || hostLabel(url) || "Login",
    username: draft.username,
    password: draft.password,
    urls: url ? [url, ...others] : others,
    totp: draft.totp || undefined,
  };
}

export class PanelState {
  source: PanelSource;
  changed: () => void;
  query = "";
  selected: string | null = null;
  draft: Draft | null = null;
  secret = "";
  session = 0;
  epoch: number;

  constructor(source: PanelSource, changed: () => void = () => {}) {
    this.source = source;
    this.changed = changed;
    this.epoch = source.epoch;
  }

  observe(): void {
    if (this.source.epoch === this.epoch) return;
    this.epoch = this.source.epoch;
    this.wipe();
  }

  wipe(): void {
    this.session++;
    this.draft = null;
    this.query = "";
    this.selected = null;
    this.secret = "";
    this.changed();
  }

  setQuery(query: string): void {
    this.query = query;
    this.changed();
  }

  setSelected(selected: string | null): void {
    this.selected = selected;
    this.changed();
  }

  setSecret(secret: string): void {
    this.secret = secret;
    this.changed();
  }

  takeSecret(): string {
    const secret = this.secret;
    this.setSecret("");
    return secret;
  }

  open(draft: Draft): void {
    this.session++;
    this.draft = draft;
    this.changed();
  }

  edit(draft: Draft): void {
    if (!this.draft) return;
    this.draft = draft;
    this.changed();
  }

  close(): void {
    this.session++;
    this.draft = null;
    this.changed();
  }

  private current(session: number, epoch: number): boolean {
    return session === this.session && epoch === this.epoch && epoch === this.source.epoch && this.draft !== null;
  }

  async generate(): Promise<boolean> {
    const session = this.session;
    const epoch = this.source.epoch;
    const password = await this.source.generate();
    if (!this.current(session, epoch) || !this.draft) return false;
    this.draft = { ...this.draft, password };
    this.changed();
    return true;
  }

  async save(): Promise<VaultItem | null> {
    const draft = this.draft;
    if (!draft) return null;
    const session = this.session;
    const epoch = this.source.epoch;
    const existing = draft.id ? this.source.item(draft.id) : null;
    const login = existing?.kind === "login" ? (existing.data as Login) : null;
    const saved = await this.source.save("login", loginFromDraft(draft, login), draft.id);
    if (saved && this.current(session, epoch)) this.close();
    return saved;
  }
}

export type SignInSource = {
  view(): { server: string };
  configure(server: string): Promise<boolean>;
  signIn(email: string, password: string): Promise<void | null>;
  signUp(email: string, password: string): Promise<void | null>;
};

export async function submitSignIn(source: SignInSource, form: { server: string; email: string }, password: string, create: boolean): Promise<void> {
  if (form.server !== source.view().server && !(await source.configure(form.server))) return;
  await (create ? source.signUp(form.email, password) : source.signIn(form.email, password));
}
