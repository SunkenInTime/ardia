import { createHmac } from "node:crypto";
import { betterAuth } from "better-auth";
import type { BetterAuthOptions } from "better-auth";
import { APIError, createAuthMiddleware, getIP } from "better-auth/api";
import { bearer } from "better-auth/plugins";
import { signInWaitSeconds } from "./repository.ts";
import type { SignInLedger } from "./repository.ts";

export const KDF_ALGORITHM = "pbkdf2-sha256";
export const MIN_KDF_ITERATIONS = 600_000;
export const MAX_KDF_ITERATIONS = 10_000_000;
export const DEFAULT_KDF_ITERATIONS = 600_000;
export const SESSION_DAYS = 30;
const ACCOUNT_PAUSED = "too many sign-in attempts for this account; try again later";

const SIGN_IN_ENDPOINT = "/sign-in/email";
const SIGN_UP_ENDPOINT = "/sign-up/email";

export type Kdf = { algorithm: typeof KDF_ALGORITHM; iterations: number; salt: string };

export const VERIFICATION_HOURS = 24;

export type VerificationMessage = { email: string; url: string };

export type VerificationSender = (message: VerificationMessage) => Promise<void>;

export type AuthOptions = {
  database: BetterAuthOptions["database"];
  secret: string;
  baseURL: string;
  trustedOrigins: string[];
  rateLimit: boolean;
  rateLimitStorage: "memory" | "database";
  signIns: SignInLedger;
  now?: () => number;
  sendVerificationEmail?: VerificationSender;
};

export function verificationConfig(send: VerificationSender | undefined) {
  if (!send) return {};
  return {
    emailVerification: {
      sendOnSignUp: true,
      autoSignInAfterVerification: false,
      expiresIn: 60 * 60 * VERIFICATION_HOURS,
      sendVerificationEmail: async ({ user, url }: { user: { email: string }; url: string }) => {
        await send({ email: user.email, url });
      },
    },
  };
}

export function parseKdf(raw: unknown): Kdf | null {
  if (typeof raw !== "string" || raw.length > 512) return null;
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  const kdf = (value ?? {}) as Record<string, unknown>;
  if (kdf.algorithm !== KDF_ALGORITHM || !Number.isInteger(kdf.iterations)) return null;
  const iterations = kdf.iterations as number;
  if (iterations < MIN_KDF_ITERATIONS || iterations > MAX_KDF_ITERATIONS) return null;
  if (typeof kdf.salt !== "string" || !/^[A-Za-z0-9_-]{22,86}$/.test(kdf.salt)) return null;
  return { algorithm: KDF_ALGORITHM, iterations, salt: kdf.salt };
}

export function decoyKdf(secret: string, email: string): Kdf {
  const salt = createHmac("sha256", secret).update(`prelogin|${email}`).digest().subarray(0, 16).toString("base64url");
  return { algorithm: KDF_ALGORITHM, iterations: DEFAULT_KDF_ITERATIONS, salt };
}

function accountLimit(options: AuthOptions) {
  const now = options.now ?? Date.now;
  const accountHash = (email: string) => createHmac("sha256", options.secret).update(`sign-in|${email}`).digest("base64url");
  return {
    before: createAuthMiddleware(async (ctx) => {
      if (ctx.path !== SIGN_IN_ENDPOINT || typeof ctx.body?.email !== "string") return;
      const email = ctx.body.email.toLowerCase();
      const at = now();
      const wait = signInWaitSeconds(await options.signIns.countSignIn(accountHash(email), at), at);
      if (!wait) return;
      const address = ctx.headers ? getIP(ctx.headers, ctx.context.options) : null;
      if (address && (await options.signIns.knowsAddress(email, address))) return;
      throw new APIError("TOO_MANY_REQUESTS", { message: ACCOUNT_PAUSED }, { "retry-after": String(wait) });
    }),
    after: createAuthMiddleware(async (ctx) => {
      if (ctx.path !== SIGN_IN_ENDPOINT && ctx.path !== SIGN_UP_ENDPOINT) return;
      const signed = ctx.context.newSession;
      if (!signed) return;
      const address = ctx.headers ? getIP(ctx.headers, ctx.context.options) : null;
      await options.signIns.rememberSignIn(signed.user.id, accountHash(signed.user.email.toLowerCase()), address, now());
    }),
  };
}

export function authConfig(options: AuthOptions) {
  return {
    appName: "Ardia Cloud Vault",
    database: options.database,
    secret: options.secret,
    baseURL: options.baseURL,
    basePath: "/api/auth",
    trustedOrigins: options.trustedOrigins,
    emailAndPassword: {
      enabled: true,
      minPasswordLength: 43,
      maxPasswordLength: 43,
      autoSignIn: true,
      requireEmailVerification: false,
    },
    ...verificationConfig(options.sendVerificationEmail),
    user: {
      additionalFields: {
        kdf: { type: "string" as const, required: true, input: true, returned: false },
      },
    },
    session: {
      expiresIn: 60 * 60 * 24 * SESSION_DAYS,
      updateAge: 60 * 60 * 24,
      cookieCache: { enabled: false },
    },
    advanced: {
      useSecureCookies: options.baseURL.startsWith("https://"),
      defaultCookieAttributes: { sameSite: "strict" as const, httpOnly: true },
      ipAddress: { ipAddressHeaders: ["x-forwarded-for"] },
    },
    rateLimit: {
      enabled: options.rateLimit,
      window: 60,
      max: 60,
      storage: options.rateLimitStorage,
      customRules: {
        "/sign-in/email": { window: 60, max: 5 },
        "/sign-up/email": { window: 3600, max: 5 },
        "/send-verification-email": { window: 600, max: 3 },
      },
    },
    hooks: accountLimit(options),
    databaseHooks: {
      user: {
        create: {
          before: async (user: Record<string, unknown>) => {
            const kdf = parseKdf(user.kdf);
            if (!kdf) throw new APIError("BAD_REQUEST", { message: "kdf must be pbkdf2-sha256 with at least 600000 iterations and a 16 to 64 byte salt" });
            return { data: { ...user, kdf: JSON.stringify(kdf), email: String(user.email).toLowerCase() } };
          },
        },
      },
    },
    plugins: [bearer({ requireSignature: false })],
    telemetry: { enabled: false },
    logger: { disabled: true },
  };
}

export function createAuth(options: AuthOptions) {
  return betterAuth(authConfig(options));
}

export type Auth = ReturnType<typeof createAuth>;
