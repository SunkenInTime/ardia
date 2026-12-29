import { ApiError, ConflictError, VaultApi } from "./api.ts";
import type { Device, Http } from "./api.ts";
import { AuthClient, normalizeEmail } from "./auth.ts";
import type { SecretStore, Signed } from "./auth.ts";
import { AutofillBroker } from "./autofill.ts";
import type { CryptoBackend } from "./backend.ts";
import { wipe } from "./bytes.ts";
import { generatePassword } from "./generator.ts";
import type { GeneratorOptions } from "./generator.ts";
import { search } from "./items.ts";
import type { Card, Kind, Login, Summary, VaultItem } from "./items.ts";
import { parseOrigin } from "./matching.ts";
import { syncNow } from "./sync.ts";
import { parseTotp, totpAt } from "./totp.ts";
import { LockedError, RollbackError, STATE_KEY, Vault } from "./vault.ts";
import type { Storage } from "./vault.ts";

export const SETTINGS_KEY = "settings";
export const DEFAULT_SERVER = "https://vault.ardia.dev";
export const CLIPBOARD_CLEAR_MS = 30_000;
export const DEFAULT_IDLE_MINUTES = 15;
export const SYNC_EVERY_MS = 60_000;
export const VERIFY_EMAIL = "verify your email address with the link in your inbox, then sign in again to finish setting up your vault";
export const VERIFICATION_SENT = "A new verification link is on its way. Open it, then sign in again.";

export type Phase = "signedOut" | "locked" | "unlocked";
export type Settings = { server: string; idleMinutes: number; email: string };
export type CopyField = "username" | "password" | "totp" | "number" | "code";

export type View = {
  phase: Phase;
  server: string;
  email: string;
  busy: string | null;
  error: string | null;
  notice: string | null;
  lastSyncAt: number | null;
  sessionExpired: boolean;
  pending: number;
  damaged: number;
  captures: { origin: string; username: string; updates: string | null }[];
};

export type ControllerDeps = {
  http: Http;
  backend: CryptoBackend;
  secrets: SecretStore;
  storage: Storage;
  clipboard: { readText(): Promise<string | null>; writeText(text: string): Promise<void> };
  activeUrl(): string | null;
  now(): number;
};

function settingsOf(value: unknown): Settings {
  const fields = (value ?? {}) as Partial<Settings>;
  const idle = typeof fields.idleMinutes === "number" && fields.idleMinutes >= 1 && fields.idleMinutes <= 720 ? fields.idleMinutes : DEFAULT_IDLE_MINUTES;
  return { server: typeof fields.server === "string" && fields.server ? fields.server : DEFAULT_SERVER, idleMinutes: idle, email: typeof fields.email === "string" ? fields.email : "" };
}

export class Controller {
  deps: ControllerDeps;
  settings: Settings = settingsOf(null);
  api: VaultApi;
  auth: AuthClient;
  vault: Vault | null = null;
  broker: AutofillBroker;
  busy: string | null = null;
  error: string | null = null;
  notice: string | null = null;
  lastActivity = 0;
  lastSyncAt: number | null = null;
  sessionExpired = false;
  epoch = 0;
  clip: { text: string; at: number } | null = null;
  listeners = new Set<() => void>();
  private transitions: Promise<unknown> = Promise.resolve();
  private syncing: Promise<void> | null = null;
  private syncAgain = false;

  constructor(deps: ControllerDeps) {
    this.deps = deps;
    this.api = new VaultApi(DEFAULT_SERVER, deps.http);
    this.auth = new AuthClient(this.api, deps.backend, deps.secrets);
    this.broker = new AutofillBroker({
      unlocked: () => this.unlockedNow(),
      activeUrl: () => deps.activeUrl(),
      logins: () => (this.unlockedNow() ? (this.vault?.list() ?? []) : []),
      totp: (item) => this.totpFor(item),
      markUsed: (id) => this.markUsed(id),
      epoch: () => this.epoch,
      now: () => deps.now(),
    });
  }

  private transition<T>(work: () => Promise<T>): Promise<T> {
    const next = this.transitions.then(work);
    this.transitions = next.catch(() => {});
    return next;
  }

  private still(epoch: number): void {
    if (epoch !== this.epoch) throw new LockedError("Cloud Vault locked or switched accounts before that finished");
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  changed(): void {
    for (const listener of this.listeners) {
      try {
        listener();
      } catch {}
    }
  }

  get phase(): Phase {
    if (!this.vault) return "signedOut";
    return this.vault.unlocked ? "unlocked" : "locked";
  }

  view(): View {
    this.unlockedNow();
    return {
      phase: this.phase,
      server: this.settings.server,
      email: this.settings.email,
      busy: this.busy,
      error: this.error,
      notice: this.notice,
      lastSyncAt: this.lastSyncAt,
      sessionExpired: this.sessionExpired,
      pending: this.vault ? Object.keys(this.vault.state.pending).length : 0,
      damaged: this.vault?.damaged.size ?? 0,
      captures: this.broker.captures.map(({ origin, username, updates }) => ({ origin, username, updates })),
    };
  }

  async run<T>(label: string, work: () => Promise<T>): Promise<T | null> {
    this.busy = label;
    this.error = null;
    this.touch();
    this.changed();
    try {
      return await work();
    } catch (error) {
      this.report(error);
      return null;
    } finally {
      this.busy = null;
      this.changed();
    }
  }

  private report(error: unknown): void {
    if (error instanceof LockedError && !this.vault?.unlocked) return;
    if (error instanceof ApiError && error.status === 401 && this.vault) {
      this.sessionExpired = true;
      this.error = null;
      return;
    }
    if (error instanceof RollbackError) this.error = "the server sent an older copy of your vault; Cloud Vault kept this device's copy";
    else this.error = error instanceof Error ? error.message : String(error);
  }

  private idle(): boolean {
    return this.deps.now() - this.lastActivity > this.settings.idleMinutes * 60_000;
  }

  unlockedNow(): boolean {
    if (this.clip && this.deps.now() - this.clip.at >= CLIPBOARD_CLEAR_MS) void this.clearClipboard();
    if (this.vault?.unlocked && this.idle()) this.lock();
    return this.vault?.unlocked ?? false;
  }

  touch(): void {
    this.lastActivity = this.deps.now();
  }

  private useServer(server: string): void {
    this.api = new VaultApi(server, this.deps.http);
    this.auth = new AuthClient(this.api, this.deps.backend, this.deps.secrets);
    this.settings.server = this.api.server;
  }

  async start(): Promise<void> {
    this.settings = settingsOf(await this.deps.storage.get(SETTINGS_KEY));
    this.useServer(this.settings.server);
    const session = await this.auth.restore();
    if (session) {
      this.settings.email = session.email;
      this.vault = await Vault.load(this.deps.backend, this.deps.storage, session.server, session.userId, this.deps.now);
      if (!this.vault.state.key) await this.endSession();
    }
    this.changed();
  }

  async configure(server: string, idleMinutes = this.settings.idleMinutes): Promise<boolean> {
    const done = await this.run("Saving", () =>
      this.transition(async () => {
        if (this.vault) throw new Error("sign out before changing the server");
        this.useServer(server);
        this.settings.idleMinutes = settingsOf({ idleMinutes }).idleMinutes;
        await this.deps.storage.set(SETTINGS_KEY, this.settings);
        return true;
      }),
    );
    return done === true;
  }

  private async retire(): Promise<void> {
    this.vault?.lock();
    this.broker.clear();
    void this.clearClipboard(true);
    while (this.syncing) await this.syncing.catch(() => {});
  }

  private async open(auth: AuthClient, signed: Signed, create: boolean, started: number): Promise<void> {
    let vault: Vault | null = null;
    let epoch = started;
    try {
      this.still(started);
      epoch = ++this.epoch;
      await this.retire();
      this.still(epoch);
      vault = await Vault.load(this.deps.backend, this.deps.storage, signed.session.server, signed.session.userId, this.deps.now);
      this.still(epoch);
      await this.establish(auth.api, vault, signed, create, epoch);
      this.still(epoch);
      this.settings.email = signed.session.email;
      await this.deps.storage.set(SETTINGS_KEY, this.settings);
      this.still(epoch);
      await auth.adopt(signed.session);
      this.still(epoch);
    } catch (error) {
      wipe(signed.keys.authKey, signed.keys.wrapKey);
      vault?.lock();
      if (auth.api.token === signed.session.token) await auth.signOut();
      else await auth.discard(signed.session.token);
      if (error instanceof ApiError && error.status === 403) throw new Error(VERIFY_EMAIL);
      throw error;
    }
    this.sessionExpired = false;
    this.vault = vault;
    await this.syncQuietly();
  }

  private async establish(origin: VaultApi, vault: Vault, signed: Signed, create: boolean, epoch: number): Promise<void> {
    const api = origin.as(signed.session.token);
    const spare = { authKey: signed.keys.authKey.slice(), wrapKey: signed.keys.wrapKey.slice() };
    const bound = <T>(value: T): T => {
      this.still(epoch);
      if (vault.state.userId !== signed.session.userId) throw new LockedError("another sign-in replaced this one before it finished");
      return value;
    };
    try {
      const record = create ? null : bound(await api.getKey());
      if (record) return await vault.adoptKey(record, signed.keys, signed.kdf);
      try {
        await vault.create(signed.keys, signed.kdf, async (wrappedKey) => bound(await api.putKey(0, bound(wrappedKey))));
      } catch (error) {
        if (!(error instanceof ConflictError)) throw error;
        const taken = bound(await api.getKey());
        if (!taken) throw error;
        await vault.adoptKey(taken, spare, signed.kdf);
      }
    } finally {
      wipe(signed.keys.authKey, signed.keys.wrapKey, spare.authKey, spare.wrapKey);
    }
  }

  signUp(email: string, password: string): Promise<void | null> {
    return this.run("Creating your vault", () =>
      this.transition(async () => {
        const epoch = this.epoch;
        const auth = this.auth;
        await this.open(auth, await auth.signUp(email, password, () => this.still(epoch)), true, epoch);
      }),
    );
  }

  signIn(email: string, password: string): Promise<void | null> {
    return this.run("Signing in", () =>
      this.transition(async () => {
        const epoch = this.epoch;
        const auth = this.auth;
        await this.open(auth, await auth.signIn(email, password, { still: () => this.still(epoch) }), false, epoch);
      }),
    );
  }

  resendVerification(email: string): Promise<void | null> {
    return this.run("Sending a new link", async () => {
      await this.api.resendVerification(normalizeEmail(email));
      this.notice = VERIFICATION_SENT;
    });
  }

  unlock(password: string): Promise<void | null> {
    return this.run("Unlocking", () =>
      this.transition(async () => {
        const vault = this.vault;
        if (!vault) throw new Error("sign in first");
        const epoch = this.epoch;
        await vault.unlock(password);
        if (epoch !== this.epoch || vault !== this.vault) {
          vault.lock();
          throw new LockedError();
        }
        await this.syncQuietly();
      }),
    );
  }

  reauthenticate(password: string): Promise<void | null> {
    return this.run("Signing in again", () =>
      this.transition(async () => {
        const vault = this.vault;
        if (!vault) throw new Error("sign in first");
        const epoch = this.epoch;
        const auth = this.auth;
        const current = () => {
          this.still(epoch);
          if (vault !== this.vault) throw new LockedError();
        };
        const signed = await auth.signIn(this.settings.email, password, { expectedUserId: vault.state.userId, still: current });
        try {
          if (vault.unlocked) wipe(signed.keys.authKey, signed.keys.wrapKey);
          else await vault.unlockWith(signed.keys);
          current();
          await auth.adopt(signed.session);
          current();
        } catch (error) {
          wipe(signed.keys.authKey, signed.keys.wrapKey);
          if (epoch !== this.epoch || vault !== this.vault) vault.lock();
          await auth.discard(signed.session.token);
          throw error;
        }
        this.sessionExpired = false;
        await this.syncQuietly();
      }),
    );
  }

  lock(): void {
    this.epoch++;
    this.vault?.lock();
    this.broker.clear();
    this.notice = null;
    this.error = null;
    void this.clearClipboard(true);
    this.changed();
  }

  private async endSession(): Promise<void> {
    this.epoch++;
    this.sessionExpired = false;
    const auth = this.auth;
    this.vault?.lock();
    this.broker.clear();
    await this.deps.storage.set(STATE_KEY, null);
    this.vault = null;
    await auth.signOut();
  }

  signOut(): Promise<void | null> {
    return this.run("Signing out", () => this.transition(() => this.endSession()));
  }

  syncQuietly(): Promise<void> {
    if (this.syncing) {
      this.syncAgain = true;
      return this.syncing;
    }
    const running = (async () => {
      try {
        do {
          this.syncAgain = false;
          await this.syncOnce();
        } while (this.syncAgain && this.vault?.unlocked);
      } finally {
        this.syncing = null;
      }
    })();
    this.syncing = running;
    return running;
  }

  private bind(vault: Vault): { api: VaultApi; live(): boolean } {
    const snapshot = Object.freeze({ server: this.api.server, token: this.api.token, userId: vault.state.userId, epoch: this.epoch });
    const live = () =>
      snapshot.epoch === this.epoch && vault === this.vault && snapshot.server === this.api.server && snapshot.token === this.api.token && snapshot.userId === vault.state.userId;
    const guard = () => {
      if (!live()) throw new LockedError("Cloud Vault locked or switched accounts before the sync finished");
    };
    const http: Http = async (url, init) => {
      guard();
      const response = await this.deps.http(url, init);
      guard();
      return response;
    };
    return { api: new VaultApi(snapshot.server, http, snapshot.token), live };
  }

  private async syncOnce(): Promise<void> {
    const vault = this.vault;
    if (!vault?.unlocked) return;
    const session = this.bind(vault);
    try {
      const report = await syncNow(vault, session.api);
      if (!session.live()) return;
      this.lastSyncAt = this.deps.now();
      this.sessionExpired = false;
      const remoteWins = report.resolutions.filter((resolution) => resolution.kept === "remote").length;
      if (remoteWins > 0) this.notice = `${remoteWins} newer edit${remoteWins === 1 ? "" : "s"} from another device replaced changes made here`;
      if (report.rejected > 0) this.notice = `${report.rejected} item${report.rejected === 1 ? "" : "s"} from the server failed their integrity check; this device kept its own copy`;
    } catch (error) {
      if (session.live()) this.report(error);
    }
  }

  sync(): Promise<void | null> {
    return this.run("Syncing", () => this.syncQuietly());
  }

  list(query: string): Summary[] {
    return this.unlockedNow() && this.vault ? search(this.vault.list(), query) : [];
  }

  item(id: string): VaultItem | null {
    return this.unlockedNow() ? (this.vault?.items.get(id) ?? null) : null;
  }

  save(kind: Kind, data: unknown, id?: string): Promise<VaultItem | null> {
    return this.run("Saving", async () => {
      if (!this.vault) throw new Error("sign in first");
      const saved = await this.vault.save(kind, data, id);
      await this.syncQuietly();
      return saved;
    });
  }

  remove(id: string): Promise<void | null> {
    return this.run("Deleting", async () => {
      if (!this.vault) throw new Error("sign in first");
      await this.vault.remove(id);
      await this.syncQuietly();
    });
  }

  async markUsed(id: string): Promise<void> {
    if (!this.vault) return;
    await this.vault.touchLastUsed(id, this.deps.now());
  }

  async totpFor(item: VaultItem): Promise<string | null> {
    const setup = item.kind === "login" ? (item.data as Login).totp : undefined;
    if (!setup) return null;
    return (await totpAt(this.deps.backend, parseTotp(setup), this.deps.now())).code;
  }

  async copy(id: string, field: CopyField): Promise<boolean> {
    const epoch = this.epoch;
    const item = this.unlockedNow() ? this.item(id) : null;
    if (!item) return false;
    let text: string | null = null;
    if (field === "totp") text = await this.totpFor(item);
    else if (item.kind === "login" && (field === "username" || field === "password")) text = (item.data as Login)[field];
    else if (item.kind === "card" && (field === "number" || field === "code")) text = (item.data as Card)[field];
    if (!text || epoch !== this.epoch || !this.vault?.unlocked) return false;
    await this.deps.clipboard.writeText(text);
    if (epoch !== this.epoch || !this.vault?.unlocked) {
      try {
        if ((await this.deps.clipboard.readText()) === text) await this.deps.clipboard.writeText("");
      } catch {}
      return false;
    }
    this.touch();
    if (field !== "username") {
      this.clip = { text, at: this.deps.now() };
      this.notice = `Copied. The clipboard clears in ${CLIPBOARD_CLEAR_MS / 1000} seconds.`;
    }
    this.changed();
    return true;
  }

  async clearClipboard(force = false): Promise<void> {
    const clip = this.clip;
    if (!clip || (!force && this.deps.now() - clip.at < CLIPBOARD_CLEAR_MS)) return;
    this.clip = null;
    try {
      if ((await this.deps.clipboard.readText()) === clip.text) await this.deps.clipboard.writeText("");
    } catch {}
    if (this.notice?.startsWith("Copied")) this.notice = null;
    this.changed();
  }

  generate(options: GeneratorOptions = {}): Promise<string> {
    return generatePassword((count) => this.deps.backend.random(count), options);
  }

  bestFor(url: string | null): VaultItem | null {
    if (!url || !this.unlockedNow()) return null;
    return this.broker.matches(url)[0]?.item ?? null;
  }

  saveCapture(origin: string, username: string): Promise<VaultItem | null> {
    return this.run("Saving login", async () => {
      const capture = this.broker.takeCapture(origin, username);
      if (!capture) throw new Error("that login is no longer waiting to be saved");
      const host = parseOrigin(capture.url)?.host ?? origin;
      const existing = capture.updates ? this.item(capture.updates) : null;
      const base = existing?.kind === "login" ? (existing.data as Login) : { title: host, urls: [capture.origin] };
      const saved = await (this.vault as Vault).save("login", { ...base, username: capture.username, password: capture.password }, existing?.id);
      capture.password = "";
      await this.syncQuietly();
      return saved;
    });
  }

  dismissCapture(origin: string, username: string): void {
    const capture = this.broker.takeCapture(origin, username);
    if (capture) capture.password = "";
    this.changed();
  }

  devices(): Promise<Device[] | null> {
    return this.run("Loading devices", () => this.api.devices());
  }

  revokeDevice(id: string): Promise<void | null> {
    return this.run("Signing the device out", () => this.api.revokeDevice(id));
  }

  async tick(): Promise<void> {
    const now = this.deps.now();
    await this.clearClipboard();
    if (!this.unlockedNow()) return;
    if (!this.busy && !this.sessionExpired && (this.lastSyncAt === null || now - this.lastSyncAt >= SYNC_EVERY_MS)) {
      await this.syncQuietly();
      this.changed();
    }
  }
}
