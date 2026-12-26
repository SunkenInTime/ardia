const PATIENCE_MS = 20 * 60_000;
const NO_HINT_MS = 60_000;
const SHORTEST_MS = 5_000;
const SPREAD_MS = 20_000;
const LIMIT_TYPES = new Set(["RATE_LIMIT", "RATE_LIMITED"]);

function header(headers, name) {
  const value = typeof headers?.get === "function" ? headers.get(name) : headers?.[name];
  return value === undefined || value === null || value === "" ? NaN : Number(value);
}

function msUntilAllowed(problem, now) {
  const headers = problem.response?.headers ?? problem.headers;
  const errors = problem.errors ?? problem.response?.errors ?? [];
  const refused = [403, 429].includes(problem.status) && (/rate limit|abuse detection/i.test(problem.message) || header(headers, "retry-after") >= 0 || header(headers, "x-ratelimit-remaining") === 0);
  if (!refused && !errors.some((error) => LIMIT_TYPES.has(error.type))) return null;
  const retryAfter = header(headers, "retry-after");
  if (retryAfter >= 0) return retryAfter * 1000;
  const reset = header(headers, "x-ratelimit-reset");
  const usedUp = header(headers, "x-ratelimit-remaining") === 0 || !refused;
  return usedUp && reset > 0 ? Math.max(0, reset * 1000 - now) : NO_HINT_MS;
}

function waitForTheLimit({ now = Date.now, sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms)), random = Math.random, log = console.log, patienceMs = PATIENCE_MS } = {}) {
  const giveUpAt = now() + patienceMs;
  let shortest = SHORTEST_MS;
  return async (ask) => {
    for (;;) {
      try {
        return await ask();
      } catch (problem) {
        const allowedIn = msUntilAllowed(problem, now());
        if (allowedIn === null) throw problem;
        const allowedAt = now() + allowedIn;
        const wait = Math.max(allowedIn, shortest) + random() * SPREAD_MS;
        shortest *= 2;
        const clock = new Date(allowedAt).toISOString().slice(11, 16);
        if (now() + wait > giveUpAt) {
          throw new Error(`GitHub's API limit for this repository's workflows is used up until ${clock} UTC, longer than this check waits. Nothing is wrong with the pull request: re-run the check after that.`, { cause: problem });
        }
        log(`GitHub's API limit for this repository's workflows is used up until ${clock} UTC; trying again in ${Math.ceil(wait / 1000)} s`);
        await sleep(wait);
      }
    }
  };
}

module.exports = { PATIENCE_MS, SPREAD_MS, msUntilAllowed, waitForTheLimit };
