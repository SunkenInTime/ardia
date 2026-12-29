import { Elysia } from "elysia";
import type { ServerRequest } from "srvx";
import { VERIFICATION_HOURS, parseKdf } from "./auth.ts";
import type { Auth } from "./auth.ts";
import type { VaultRepository } from "./repository.ts";
import { vaultRoutes } from "./routes.ts";
import { BodyBudget, RateLimiter, bounded, clientIp, corsHeaders, forwardedHeaders, json, secured } from "./security.ts";

const HEALTH_PATH = "/healthz";
const AUTH_PREFIX = "/api/auth/";
const RESEND_PATH = "/api/auth/send-verification-email";
const SIGN_UP_PATH = "/api/auth/sign-up/email";
export const RESENDS_PER_WINDOW = 3;
export const RESEND_WINDOW_MS = 10 * 60_000;
export const SIGN_UPS_PER_WINDOW = 5;
export const SIGN_UP_WINDOW_MS = 60 * 60_000;
export const UNVERIFIED_RECLAIM_MS = VERIFICATION_HOURS * 60 * 60 * 1000;

export const AUTH_ROUTES = new Set([
  `POST ${SIGN_UP_PATH}`,
  "POST /api/auth/sign-in/email",
  "POST /api/auth/sign-out",
  "GET /api/auth/verify-email",
  `POST ${RESEND_PATH}`,
]);

export function authRouteAllowed(method: string, pathname: string): boolean {
  return AUTH_ROUTES.has(`${method.toUpperCase()} ${pathname}`);
}

async function validSignUpEmail(request: Request): Promise<string | null> {
  try {
    const body = (await request.clone().json()) as Record<string, unknown>;
    if (typeof body.email !== "string") return null;
    const email = body.email.trim().toLowerCase();
    if (email.length < 3 || email.length > 320 || !email.includes("@")) return null;
    if (typeof body.name !== "string" || !body.name.trim()) return null;
    if (typeof body.password !== "string" || body.password.length !== 43) return null;
    if (!parseKdf(body.kdf)) return null;
    return email;
  } catch {
    return null;
  }
}

export type AppOptions = {
  auth: Auth;
  repo: VaultRepository;
  secret: string;
  baseURL: string;
  allowedOrigins: string[];
  clientIpHeader?: string;
  perUserPerMinute?: number;
  perIpPerMinute?: number;
  maxInflightBodyBytes?: number;
  maxInflightClientBytes?: number;
  maxInflightBodies?: number;
  maxInflightPerClient?: number;
  bodyReadTimeoutMs?: number;
  requireEmailVerification?: boolean;
  now?: () => number;
};

export function createApp(options: AppOptions) {
  const now = options.now ?? Date.now;
  const perUser = new RateLimiter(options.perUserPerMinute ?? 300, 60_000, now);
  const perIp = new RateLimiter(options.perIpPerMinute ?? 600, 60_000, now);
  const resends = new RateLimiter(RESENDS_PER_WINDOW, RESEND_WINDOW_MS, now);
  const signUps = new RateLimiter(SIGN_UPS_PER_WINDOW, SIGN_UP_WINDOW_MS, now);
  const bodyBudget = new BodyBudget({
    maxBytes: options.maxInflightBodyBytes,
    maxClientBytes: options.maxInflightClientBytes,
    maxActive: options.maxInflightBodies,
    maxPerClient: options.maxInflightPerClient,
  });
  const allowed = new Set(options.allowedOrigins);
  const https = options.baseURL.startsWith("https://");
  const reclaim = options.requireEmailVerification ?? false;
  const app = new Elysia({ normalize: false })
    .onError(({ code }) => {
      if (code === "VALIDATION" || code === "PARSE") return json(400, { error: "the request isn't valid" });
      if (code === "NOT_FOUND") return json(404, { error: "not found" });
      return json(500, { error: "the vault server hit a problem" });
    })
    .get(HEALTH_PATH, () => ({ ok: true }))
    .use(vaultRoutes({ auth: options.auth, repo: options.repo, secret: options.secret, perUser, requireEmailVerification: options.requireEmailVerification ?? false }));

  const fetch = async (request: ServerRequest): Promise<Response> => {
    const cors = corsHeaders(request.headers.get("origin"), allowed);
    if (request.method === "OPTIONS") return secured(new Response(null, { status: cors ? 204 : 403 }), cors, https);
    const ip = clientIp(request, options.clientIpHeader);
    const pathname = new URL(request.url).pathname;
    const limited = pathname === HEALTH_PATH ? null : perIp.take(ip ?? "unknown");
    if (limited && !limited.ok) return secured(json(429, { error: "too many requests" }, { "retry-after": String(limited.retryAfter) }), cors, https);
    const isAuth = pathname.startsWith(AUTH_PREFIX);
    if (isAuth && !authRouteAllowed(request.method, pathname)) return secured(json(404, { error: "not found" }), cors, https);
    const resend = isAuth && pathname === RESEND_PATH ? resends.take(ip ?? "unknown") : null;
    if (resend && !resend.ok) return secured(json(429, { error: "too many requests" }, { "retry-after": String(resend.retryAfter) }), cors, https);
    let checked: Awaited<ReturnType<typeof bounded>>;
    try {
      checked = await bounded(request, forwardedHeaders(request.headers, ip), {
        budget: bodyBudget,
        client: ip ?? "unknown",
        timeoutMs: options.bodyReadTimeoutMs,
      });
    } catch {
      return secured(json(400, { error: "the request body was interrupted" }), cors, https);
    }
    if (!checked.ok) {
      const errorResponse =
        checked.status === 413
          ? json(413, { error: "the request is too large" })
          : checked.status === 408
            ? json(408, { error: "the request took too long" })
            : checked.status === 429
              ? json(429, { error: "too many concurrent requests" }, { "retry-after": "1" })
              : json(503, { error: "the vault server is busy" }, { "retry-after": "1" });
      return secured(errorResponse, cors, https);
    }
    let response: Response;
    try {
      const email = reclaim && pathname === SIGN_UP_PATH ? await validSignUpEmail(checked.request) : null;
      if (email) {
        const signUpLimit = signUps.take(ip ?? "unknown");
        if (!signUpLimit.ok) return secured(json(429, { error: "too many requests" }, { "retry-after": String(signUpLimit.retryAfter) }), cors, https);
        await options.repo.reclaimUnverified(email, new Date(now() - UNVERIFIED_RECLAIM_MS));
      }
      response = isAuth ? await options.auth.handler(checked.request) : await app.handle(checked.request);
    } catch {
      response = json(500, { error: "the vault server hit a problem" });
    } finally {
      checked.release();
    }
    return secured(response, cors, https);
  };

  return { fetch, app };
}
