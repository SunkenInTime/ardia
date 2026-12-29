import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import test from "node:test";
import { simulateReadableStream } from "ai";
import { MockLanguageModelV4 } from "ai/test";
import { SupportAssistant } from "./assistant.js";
import { CodexAuthManager, parseCodexAuthPayload } from "./codexAuth.js";
import { loadConfig } from "./config.js";
import { splitDiscordMessage, stripBotMention } from "./discord.js";
import { createGitHubTools } from "./github.js";
import { lookup } from "./lookup.js";
import { createCodexFetch } from "./model.js";
import { RepositoryCache } from "./repository.js";
import { getBotTracer, recordAnswerAnalytics, shutdownTelemetry, startTelemetry } from "./telemetry.js";

function makeFakeJwt(payload: Record<string, unknown>): string {
  const header = Buffer.from(JSON.stringify({ alg: "RS256", typ: "JWT" })).toString("base64url");
  const body = Buffer.from(JSON.stringify(payload)).toString("base64url");
  return `${header}.${body}.signature`;
}

test("loadConfig defaults to vibeproxy in dev and codex in production", () => {
  const dev = loadConfig({ NODE_ENV: "development" });
  assert.equal(dev.inferenceMode, "vibeproxy");
  assert.equal(dev.modelId, "gpt-6-luna");
  assert.equal(dev.vibeproxyBaseUrl, "http://localhost:8317/v1");

  const prod = loadConfig({
    NODE_ENV: "production",
    ARDIA_INGEST_KEY: "ingest-secret",
    OTEL_EXPORTER_OTLP_HEADERS: "x-team=ardia",
  });
  assert.equal(prod.inferenceMode, "codex");
  assert.equal(prod.codexBaseUrl, "https://chatgpt.com/backend-api/codex");
  assert.deepEqual(prod.otelHeaders, {
    "x-team": "ardia",
    "x-ardia-ingest": "ingest-secret",
  });
});

test("parseCodexAuthPayload parses VibeProxy, Codex CLI, and base64 formats", () => {
  const jwt = makeFakeJwt({
    exp: Math.floor(Date.now() / 1000) + 3600,
    "https://api.openai.com/auth": { chatgpt_account_id: "acct_jwt_123" },
  });

  const vibe = parseCodexAuthPayload(
    JSON.stringify({
      access_token: jwt,
      refresh_token: "rt_vibe",
      account_id: "acct_explicit",
    }),
  );
  assert.equal(vibe.accessToken, jwt);
  assert.equal(vibe.refreshToken, "rt_vibe");
  assert.equal(vibe.accountId, "acct_explicit");

  const cli = parseCodexAuthPayload(
    Buffer.from(
      JSON.stringify({
        tokens: {
          access_token: jwt,
          refresh_token: "rt_cli",
        },
      }),
    ).toString("base64"),
  );
  assert.equal(cli.accessToken, jwt);
  assert.equal(cli.refreshToken, "rt_cli");
  assert.equal(cli.accountId, "acct_jwt_123");
});

test("createCodexFetch injects codex headers, enforces store=false, and refreshes on 401", async () => {
  const initialJwt = makeFakeJwt({
    exp: Math.floor(Date.now() / 1000) + 3600,
    "https://api.openai.com/auth": { chatgpt_account_id: "acct_1" },
  });
  const refreshedJwt = makeFakeJwt({
    exp: Math.floor(Date.now() / 1000) + 7200,
    "https://api.openai.com/auth": { chatgpt_account_id: "acct_1" },
  });

  const config = loadConfig({
    NODE_ENV: "production",
    CODEX_TOKEN: initialJwt,
    CODEX_REFRESH_TOKEN: "rt_1",
  });

  let refreshCalls = 0;
  const auth = new CodexAuthManager(config, async () => {
    refreshCalls += 1;
    return new Response(
      JSON.stringify({
        access_token: refreshedJwt,
        refresh_token: "rt_2",
        expires_in: 3600,
      }),
      { status: 200, headers: { "Content-Type": "application/json" } },
    );
  });

  const seenRequests: Array<{ auth: string | null; account: string | null; body: Record<string, unknown> }> = [];
  const codexFetch = createCodexFetch(auth, "fallback instructions", async (_input, init) => {
    const headers = new Headers(init?.headers);
    seenRequests.push({
      auth: headers.get("Authorization"),
      account: headers.get("chatgpt-account-id"),
      body: JSON.parse(String(init?.body)) as Record<string, unknown>,
    });
    if (seenRequests.length === 1) {
      return new Response("unauthorized", { status: 401 });
    }
    return new Response("ok", { status: 200 });
  });

  const res = await codexFetch("https://chatgpt.com/backend-api/codex/responses", {
    method: "POST",
    body: JSON.stringify({ model: "gpt-6-luna", input: [] }),
  });

  assert.equal(res.status, 200);
  assert.equal(refreshCalls, 1);
  assert.equal(seenRequests.length, 2);
  assert.equal(seenRequests[0]?.auth, `Bearer ${initialJwt}`);
  assert.equal(seenRequests[1]?.auth, `Bearer ${refreshedJwt}`);
  assert.equal(seenRequests[0]?.account, "acct_1");
  assert.equal(seenRequests[0]?.body.store, false);
  assert.equal(seenRequests[0]?.body.instructions, "fallback instructions");
});

test("Codex transport rechecks Discord permissions before attempts and credential resends", async () => {
  let maySendContext = true;
  let networkCalls = 0;
  const auth = new CodexAuthManager(loadConfig({
    NODE_ENV: "production",
    CODEX_TOKEN: makeFakeJwt({ exp: Math.floor(Date.now() / 1000) + 3600 }),
    CODEX_REFRESH_TOKEN: "local-fixture",
  }), async () => {
    maySendContext = false;
    return Response.json({
      access_token: makeFakeJwt({ exp: Math.floor(Date.now() / 1000) + 7200 }),
      expires_in: 3600,
    });
  });
  const codexFetch = createCodexFetch(auth, "instructions", async (_input, init) => {
    assert.equal(init?.redirect, "error");
    networkCalls += 1;
    return new Response("unauthorized", { status: 401 });
  }, async () => maySendContext);
  const endpoint = "https://chatgpt.com/backend-api/codex/responses";
  assert.equal((await codexFetch(endpoint)).status, 401);
  await assert.rejects(codexFetch(endpoint), /Discord context permissions changed/);
  assert.equal(networkCalls, 1);
});

test("stripBotMention and splitDiscordMessage handle mentions and long replies", () => {
  assert.equal(stripBotMention("<@12345> is there spell checking?", "12345"), "is there spell checking?");
  assert.equal(stripBotMention("<@!12345>   help", "12345"), "help");

  const longText = Array.from({ length: 40 }, (_, i) => `Line ${i}: Ardia browser tip.`).join("\n");
  const chunks = splitDiscordMessage(longText, 200);
  assert.ok(chunks.length > 1);
  for (const chunk of chunks) {
    assert.ok(chunk.length <= 200);
  }
});

test("startTelemetry exports traces, metrics, and analytics logs to OTLP HTTP", async () => {
  const received: Array<{ url: string; ingestHeader: string | string[] | undefined; body: string }> = [];
  const server = createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on("data", (chunk: Buffer) => chunks.push(chunk));
    req.on("end", () => {
      received.push({
        url: req.url || "",
        ingestHeader: req.headers["x-ardia-ingest"],
        body: Buffer.concat(chunks).toString("utf8"),
      });
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end("{}");
    });
  });

  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;

  try {
    const config = loadConfig({
      NODE_ENV: "development",
      OTEL_EXPORTER_OTLP_ENDPOINT: `http://127.0.0.1:${port}`,
      ARDIA_INGEST_KEY: "test-ingest-key",
    });

    startTelemetry(config);
    const span = getBotTracer(config.otelServiceName).startSpan("test.span");
    span.end();

    recordAnswerAnalytics({
      status: "ok",
      inferenceMode: "vibeproxy",
      modelId: "gpt-6-luna",
      guildId: "g1",
      channelId: "c1",
      channelType: "guild_text",
      userId: "u1",
      messageId: "m1",
      questionChars: 25,
      replyChars: 80,
      inputTokens: 120,
      outputTokens: 40,
      totalTokens: 160,
      toolCalls: 1,
      toolNames: ["ask_wiki_question"],
      stepCount: 2,
      durationMs: 420,
    });

    await shutdownTelemetry();

    const urls = new Set(received.map((entry) => entry.url));
    assert.ok(urls.has("/v1/traces"));
    assert.ok(urls.has("/v1/metrics"));
    assert.ok(urls.has("/v1/logs"));
    for (const entry of received) {
      assert.equal(entry.ingestHeader, "test-ingest-key");
    }
    const logPayload = received.find((entry) => entry.url === "/v1/logs")?.body || "";
    assert.ok(logPayload.includes("bot_question_answered"));
  } finally {
    await new Promise<void>((resolve) => server.close(() => resolve()));
  }
});

test("private questions omit GitHub keyword search before the first model request", async () => {
  const model = new MockLanguageModelV4({
    doStream: async () => ({
      stream: simulateReadableStream({
        chunks: [
          { type: "text-start", id: "reply" },
          { type: "text-delta", id: "reply", delta: "Answer" },
          { type: "text-end", id: "reply" },
          {
            type: "finish",
            finishReason: { unified: "stop", raw: undefined },
            usage: {
              inputTokens: { total: 1, noCache: 1, cacheRead: 0, cacheWrite: 0 },
              outputTokens: { total: 1, text: 1, reasoning: 0 },
            },
          },
        ],
      }),
    }),
  });
  const assistant = new SupportAssistant(loadConfig({}), () => model, new RepositoryCache());
  const request = {
    channelId: "channel",
    channelType: "guild_text",
    userId: "member",
    messageId: "message",
    question: "How do I open a new tab?",
  };
  await assistant.answer(request);
  await assistant.answer({ ...request, canSearchGitHub: async () => true });
  const [privateTools, publicTools] = model.doStreamCalls.map(({ tools }) => tools?.map(({ name }) => name));
  assert.ok(privateTools?.includes("read_github"));
  assert.ok(!privateTools?.includes("search_github"));
  assert.ok(publicTools?.includes("search_github"));
});


test("GitHub keyword lookup honors the current audience decision", async () => {
  const { search_github } = createGitHubTools(async () => false);
  const result = await search_github!.execute!({ query: "split view" }, { toolCallId: "test", messages: [] });
  assert.deepEqual(result, { error: "GitHub keyword search is unavailable for this conversation." });
});

test("a failed lookup logs its name and error type, never the message", async (t) => {
  const logged = t.mock.method(console, "error", () => {});
  const result = await lookup("search_source", async () => {
    throw new TypeError("private query text");
  });
  assert.ok("error" in result);
  assert.deepEqual(logged.mock.calls.map((call) => call.arguments), [["Bot lookup failed", "search_source", "TypeError"]]);
});

test("a source cache that can't refresh says so", async (t) => {
  const logged = t.mock.method(console, "error", () => {});
  const path = process.env.PATH;
  const cache = new RepositoryCache();
  process.env.PATH = "/nonexistent";
  try {
    await cache.warm();
  } finally {
    process.env.PATH = path;
    await cache.close();
  }
  assert.deepEqual(logged.mock.calls.map((call) => call.arguments), [["Failed to refresh the source cache", "Error"]]);
});
