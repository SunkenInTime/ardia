import { afterEach, describe, expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import { cmdNetwork, requestRow } from "../src/browse/capture/network.ts";
import { maskNetworkUrl } from "../src/browse/changes/urls.ts";
import { isSensitiveCommand, maskSensitiveCommand } from "../src/browse/commands/batch.ts";
import { CdpError } from "../src/browse/daemon-errors.ts";
import { renderPlain } from "../src/browse/daemon/render.ts";
import { keptHeaders } from "../src/browse/flows/flowlog.ts";
import { MASKED } from "../src/browse/snapshot/mask.ts";
import { clipHeaders, isSensitiveHeader } from "../src/browse/state/records.ts";
import { cleanup, emit, rig } from "./m3/capture-helpers.ts";

afterEach(cleanup);

describe("network security and response bodies", () => {
  test("network requests and network request strip credential headers case-insensitively", async () => {
    const { ctx, state } = rig((method) => (method === "Network.getResponseBody" ? { body: '{"ok":true}', base64Encoded: false } : undefined));
    await cmdNetwork(ctx, ["requests"]);
    const page = await state.page();
    emit(state, page, "Network.requestWillBeSent", {
      requestId: "R1",
      type: "Fetch",
      request: {
        url: "https://api.example/me",
        method: "GET",
        headers: {
          Authorization: "Bearer secret-token",
          "proxy-authorization": "Basic abc",
          Cookie: "sid=secret",
          " Cookie2 ": "old=secret",
          Accept: "application/json",
        },
      },
      wallTime: 1,
    });
    emit(state, page, "Network.responseReceived", {
      requestId: "R1",
      response: {
        status: 200,
        statusText: "OK",
        mimeType: "application/json",
        headers: {
          "Set-Cookie": "sid=new; HttpOnly",
          "SET-COOKIE2": "old=new",
          authorization: "should-not-leak",
          "Content-Type": "application/json",
        },
      },
    });
    emit(state, page, "Network.loadingFinished", { requestId: "R1", timestamp: 2, encodedDataLength: 11 });

    const listed = await cmdNetwork(ctx, ["requests"]);
    const rows = ((listed.data as Record<string, unknown>)["requests"] ?? []) as Record<string, unknown>[];
    expect(rows).toHaveLength(1);
    expect(rows[0]?.["headers"]).toEqual({ Accept: "application/json" });
    expect(rows[0]?.["responseHeaders"]).toEqual({ "Content-Type": "application/json" });

    const detail = await cmdNetwork(ctx, ["request", "R1"]);
    const detailData = detail.data as Record<string, unknown>;
    expect(detailData["headers"]).toEqual({ Accept: "application/json" });
    expect(detailData["responseHeaders"]).toEqual({ "Content-Type": "application/json" });
    expect(detail.text).not.toContain("Bearer");
    expect(detail.text).not.toContain("secret");
    expect(detail.text).not.toContain("Authorization");
    expect(detail.text).not.toContain("Set-Cookie");
    expect(detail.text).toContain('{"ok":true}');
  });

  test("requestRow and network request sanitize raw entries that were not clipped on ingest", async () => {
    const { ctx, state } = rig((method) => (method === "Network.getResponseBody" ? { body: '{"ok":true}', base64Encoded: false } : undefined));
    const page = await state.page();
    page.network.requests.set("RAW1", {
      requestId: "RAW1",
      url: "https://api.example/raw",
      method: "GET",
      status: 200,
      finished: 2,
      mimeType: "application/json",
      headers: { AUTHORIZATION: "Bearer leaked", Cookie: "a=b", "X-Keep": "1" },
      responseHeaders: { "set-cookie": "s=1", "Content-Type": "application/json" },
    });

    const row = requestRow(page.network.requests.get("RAW1") as Record<string, unknown>);
    expect(row["headers"]).toEqual({ "X-Keep": "1" });
    expect(row["responseHeaders"]).toEqual({ "Content-Type": "application/json" });

    const detail = await cmdNetwork(ctx, ["request", "RAW1"]);
    expect(detail.text).not.toContain("leaked");
    expect(detail.text).not.toContain("AUTHORIZATION");
    expect(detail.text).not.toContain("set-cookie");
    expect(detail.text).toContain("X-Keep: 1");
  });

  test("network request waits for loadingFinished and decodes base64 JSON response bodies", async () => {
    let finished = false;
    const payload = JSON.stringify({ items: [1, 2, 3], ok: true });
    const { ctx, state } = rig((method) => {
      if (method !== "Network.getResponseBody") return undefined;
      if (!finished) return new CdpError("Network.getResponseBody", "No data found for resource with given identifier", null, -32000);
      return { body: Buffer.from(payload, "utf8").toString("base64"), base64Encoded: true };
    });
    await cmdNetwork(ctx, ["requests"]);
    const page = await state.page();
    emit(state, page, "Network.requestWillBeSent", {
      requestId: "R2",
      type: "Fetch",
      request: { url: "https://api.example/items", method: "GET", headers: {} },
      wallTime: 1,
    });
    emit(state, page, "Network.responseReceived", {
      requestId: "R2",
      response: { status: 200, statusText: "OK", mimeType: "application/json; charset=utf-8", headers: {} },
    });
    setTimeout(() => {
      finished = true;
      emit(state, page, "Network.loadingFinished", { requestId: "R2", timestamp: 2, encodedDataLength: payload.length });
    }, 60);

    const detail = await cmdNetwork(ctx, ["request", "R2"]);
    const detailData = detail.data as Record<string, unknown>;
    expect(detailData["body"]).toBe(payload);
    expect(detailData["base64Encoded"]).toBe(false);
    expect(detail.text).toContain(payload);
  });

  test("network request keeps a text body base64 when its bytes aren't valid UTF-8", async () => {
    const bytes = Buffer.from([0x7b, 0x22, 0x61, 0x22, 0x3a, 0x22, 0xff, 0xfe, 0x22, 0x7d]);
    const { ctx, state } = rig((method) => (method === "Network.getResponseBody" ? { body: bytes.toString("base64"), base64Encoded: true } : undefined));
    await cmdNetwork(ctx, ["requests"]);
    const page = await state.page();
    emit(state, page, "Network.requestWillBeSent", { requestId: "R9", type: "Fetch", request: { url: "https://api.example/raw", method: "GET", headers: {} }, wallTime: 1 });
    emit(state, page, "Network.responseReceived", { requestId: "R9", response: { status: 200, statusText: "OK", mimeType: "text/plain", headers: {} } });
    emit(state, page, "Network.loadingFinished", { requestId: "R9", timestamp: 2, encodedDataLength: bytes.length });
    const detail = await cmdNetwork(ctx, ["request", "R9"]);
    const data = detail.data as Record<string, unknown>;
    expect(data["base64Encoded"]).toBe(true);
    expect(Buffer.from(String(data["body"]), "base64").equals(bytes)).toBe(true);
    expect(String(data["body"])).not.toContain("\uFFFD");
  });

  test("enableNetwork resets the 1MB watch buffer when upgrading from networkWatched", async () => {
    const { browser, ctx, state } = rig();
    const page = await state.page();
    page.networkWatched = true;
    await cmdNetwork(ctx, ["requests"]);
    const netCalls = browser.sent.filter((entry) => entry.method === "Network.disable" || entry.method === "Network.enable");
    expect(netCalls.map((entry) => entry.method)).toEqual(["Network.disable", "Network.enable"]);
    expect(netCalls[1]?.params).toEqual({ maxTotalBufferSize: 50 * 1024 * 1024, maxResourceBufferSize: 10 * 1024 * 1024 });
    expect(page.networkOn).toBe(true);
    expect(page.networkWatched).toBe(false);
  });

  test("network request reports bodyError when CDP cannot return the response body", async () => {
    const { ctx, state } = rig((method) => {
      if (method === "Network.getResponseBody") return new CdpError("Network.getResponseBody", "No resource with given identifier found", null, -32000);
      return undefined;
    });
    await cmdNetwork(ctx, ["requests"]);
    const page = await state.page();
    emit(state, page, "Network.requestWillBeSent", {
      requestId: "R3",
      type: "Fetch",
      request: { url: "https://api.example/evicted", method: "GET", headers: {} },
      wallTime: 1,
    });
    emit(state, page, "Network.responseReceived", {
      requestId: "R3",
      response: { status: 200, statusText: "OK", mimeType: "application/json", headers: {} },
    });
    emit(state, page, "Network.loadingFinished", { requestId: "R3", timestamp: 2, encodedDataLength: 50 });

    const detail = await cmdNetwork(ctx, ["request", "R3"]);
    const detailData = detail.data as Record<string, unknown>;
    expect(detailData["body"]).toBeNull();
    expect(String(detailData["bodyError"])).toContain("No resource with given identifier found");
    expect(detail.text).toContain("body: (unavailable:");
  });

  test("network request, requests, and --json strip API keys, tokens, session, secret, password, credential headers while keeping benign headers", async () => {
    const { ctx, state } = rig((method) => (method === "Network.getResponseBody" ? { body: '{"status":"ok"}', base64Encoded: false } : undefined));
    await cmdNetwork(ctx, ["requests"]);
    const page = await state.page();
    emit(state, page, "Network.requestWillBeSent", {
      requestId: "SEC1",
      type: "Fetch",
      request: {
        url: "https://alice:topsecret@api.example/v1/profile?access_token=tok_live_999&api_key=key_live_888&page=2#id_token=jwt123",
        method: "POST",
        headers: {
          Authorization: "Bearer super-secret-jwt",
          "Proxy-Authorization": "Basic cHJveHk6c2VjcmV0",
          "X-Authorization": "Bearer fwd-secret",
          Cookie: "sid=cookie-secret",
          "X-Api-Key": "sk-api-key-123",
          "Api-Key": "ak-456",
          " x-auth-token ": "auth-tok-789",
          "X-Access-Token": "acc-tok-001",
          "X-CSRF-Token": "csrf-secret",
          "x-xsrf-token": "xsrf-secret",
          "X-Session-Token": "sess-tok-222",
          "X-Session-Id": "sess-id-333",
          "X-Secret": "hdr-secret-444",
          "Private-Token": "glpat-priv-555",
          "X-Amz-Security-Token": "amz-sec-666",
          "X-Amz-Credential": "AKIA/20261212/us-east-1/s3/aws4_request",
          "X-Password": "pw-secret-777",
          "X-Hub-Signature-256": "sha256=deadbeef",
          "X-Custom-Carrier": "Bearer custom-bearer-888",
          "X-Basic-Carrier": "Basic dXNlcjpwYXNzd29yZA==",
          "Content-Type": "application/json",
          Accept: "application/json",
          "User-Agent": "ArdiaTest/1.0",
          "Cache-Control": "no-cache",
          "Content-Length": "18",
          Host: "api.example",
          ":authority": "api.example",
          Origin: "https://app.example",
          Referer: "https://app.example/reset?token=ref-secret&tab=security",
          "Sec-Fetch-Site": "same-site",
          "Sec-Fetch-Mode": "cors",
          "Sec-Fetch-Dest": "empty",
          "X-Request-Id": "req-12345",
          "X-Trace-Id": "trace-67890",
          "Idempotency-Key": "idem-abc",
          "X-Plan": "Basic tier",
        },
      },
      wallTime: 1,
    });
    emit(state, page, "Network.responseReceived", {
      requestId: "SEC1",
      response: {
        status: 200,
        statusText: "OK",
        mimeType: "application/json",
        headers: {
          "Set-Cookie": "sid=resp-secret; HttpOnly",
          "X-Auth-Token": "resp-auth-secret",
          "X-Session-Id": "resp-sess-secret",
          "X-Api-Key": "resp-api-key",
          "X-CSRF-Token": "resp-csrf",
          "X-Secret": "resp-secret",
          "Content-Type": "application/json",
          ETag: '"v1-etag"',
          "Cache-Control": "private, max-age=60",
          "Content-Length": "15",
          "Access-Control-Allow-Origin": "https://app.example",
          "Access-Control-Allow-Credentials": "true",
          "Access-Control-Allow-Headers": "Authorization, X-Api-Key, Content-Type",
          "WWW-Authenticate": 'Bearer realm="api"',
          Location: "https://app.example/callback?code=oauth-code-999&state=st-111&next=/home",
          "X-Request-Id": "req-12345",
          "X-Trace-Id": "trace-67890",
        },
      },
    });
    emit(state, page, "Network.loadingFinished", { requestId: "SEC1", timestamp: 2, encodedDataLength: 15 });

    const detail = await cmdNetwork(ctx, ["request", "SEC1"]);
    const detailData = detail.data as Record<string, unknown>;
    const reqHeaders = detailData["headers"] as Record<string, string>;
    const resHeaders = detailData["responseHeaders"] as Record<string, string>;

    expect(reqHeaders).toEqual({
      "Content-Type": "application/json",
      Accept: "application/json",
      "User-Agent": "ArdiaTest/1.0",
      "Cache-Control": "no-cache",
      "Content-Length": "18",
      Host: "api.example",
      ":authority": "api.example",
      Origin: "https://app.example",
      Referer: "https://app.example/reset?token=…&tab=security",
      "Sec-Fetch-Site": "same-site",
      "Sec-Fetch-Mode": "cors",
      "Sec-Fetch-Dest": "empty",
      "X-Request-Id": "req-12345",
      "X-Trace-Id": "trace-67890",
      "Idempotency-Key": "idem-abc",
      "X-Plan": "Basic tier",
    });
    expect(resHeaders).toEqual({
      "Content-Type": "application/json",
      ETag: '"v1-etag"',
      "Cache-Control": "private, max-age=60",
      "Content-Length": "15",
      "Access-Control-Allow-Origin": "https://app.example",
      "Access-Control-Allow-Credentials": "true",
      "Access-Control-Allow-Headers": "Authorization, X-Api-Key, Content-Type",
      "WWW-Authenticate": 'Bearer realm="api"',
      Location: "https://app.example/callback?code=…&state=…&next=/home",
      "X-Request-Id": "req-12345",
      "X-Trace-Id": "trace-67890",
    });
    expect(detailData["url"]).toBe("https://api.example/v1/profile?access_token=…&api_key=…&page=2#…");

    const [, jsonOut] = renderPlain({ json: true }, detail, null, "network");
    const [, textOut] = renderPlain({ json: false }, detail, null, "network");
    for (const rendered of [jsonOut, textOut]) {
      for (const secret of [
        "super-secret-jwt",
        "cHJveHk6c2VjcmV0",
        "fwd-secret",
        "cookie-secret",
        "sk-api-key-123",
        "ak-456",
        "auth-tok-789",
        "acc-tok-001",
        "csrf-secret",
        "xsrf-secret",
        "sess-tok-222",
        "sess-id-333",
        "hdr-secret-444",
        "glpat-priv-555",
        "amz-sec-666",
        "AKIA/20261212",
        "pw-secret-777",
        "deadbeef",
        "custom-bearer-888",
        "dXNlcjpwYXNzd29yZA==",
        "resp-secret",
        "resp-auth-secret",
        "resp-sess-secret",
        "resp-api-key",
        "resp-csrf",
        "topsecret",
        "tok_live_999",
        "key_live_888",
        "jwt123",
        "ref-secret",
        "oauth-code-999",
        "st-111",
      ]) {
        expect(rendered).not.toContain(secret);
      }
      expect(rendered).toContain("application/json");
      expect(rendered).toContain("req-12345");
      expect(rendered).toContain("trace-67890");
      expect(rendered).toContain("page=2");
    }

    const listed = await cmdNetwork(ctx, ["requests"]);
    const [, listedJson] = renderPlain({ json: true }, listed, null, "network");
    expect(listed.text).toContain("https://api.example/v1/profile?access_token=…&api_key=…&page=2#…");
    expect(listed.text).not.toContain("tok_live_999");
    expect(listed.text).not.toContain("topsecret");
    expect(listedJson).not.toContain("sk-api-key-123");
    expect(listedJson).not.toContain("super-secret-jwt");
    expect(listedJson).not.toContain("tok_live_999");
  });

  test("HAR export strips extended sensitive headers and masks request and redirect URLs", async () => {
    const { ctx, state } = rig((method) => (method === "Network.getResponseBody" ? { body: '{"ok":true}', base64Encoded: false } : undefined));
    const page = await state.page();
    page.networkOn = true;
    await cmdNetwork(ctx, ["har", "start"]);
    emit(state, page, "Network.requestWillBeSent", {
      requestId: "HAR1",
      type: "Fetch",
      request: {
        url: "https://api.example/oauth?access_token=har-tok-1&page=1",
        method: "GET",
        headers: {
          Authorization: "Bearer har-bearer",
          "X-Api-Key": "har-api-key",
          "X-Session-Id": "har-sess",
          Accept: "application/json",
        },
      },
      wallTime: 1700000000,
      timestamp: 10,
    });
    emit(state, page, "Network.responseReceived", {
      requestId: "HAR1",
      response: {
        status: 302,
        statusText: "Found",
        mimeType: "application/json",
        headers: {
          "Set-Cookie": "sid=har-cookie",
          "X-Auth-Token": "har-resp-tok",
          Location: "https://app.example/done?code=har-code-99&ok=1",
          "Content-Type": "application/json",
        },
      },
    });
    emit(state, page, "Network.loadingFinished", { requestId: "HAR1", timestamp: 10.2, encodedDataLength: 11 });
    await cmdNetwork(ctx, ["har", "stop", "sec.har"]);
    const harText = fs.readFileSync(path.join(ctx.cwd, "sec.har"), "utf8");
    for (const secret of ["har-bearer", "har-api-key", "har-sess", "har-cookie", "har-resp-tok", "har-tok-1", "har-code-99"]) {
      expect(harText).not.toContain(secret);
    }
    expect(harText).toContain("https://api.example/oauth?access_token=…&page=1");
    expect(harText).toContain('"redirectURL": "https://app.example/done?code=…&ok=1"');
    expect(harText).toContain('"name": "Accept"');
    expect(harText).toContain('"name": "Content-Type"');
  });

  test("clipHeaders, isSensitiveHeader, maskNetworkUrl, flowlog keptHeaders, and batch set headers/credentials masking share consistent rules", () => {
    expect(isSensitiveHeader("X-Api-Key")).toBe(true);
    expect(isSensitiveHeader("Private-Token")).toBe(true);
    expect(isSensitiveHeader("X-Session-Id")).toBe(true);
    expect(isSensitiveHeader("X-Custom", "Bearer eyJabc.def.ghi")).toBe(true);
    expect(isSensitiveHeader("X-Request-Id")).toBe(false);
    expect(isSensitiveHeader("X-Trace-Id")).toBe(false);
    expect(isSensitiveHeader("Sec-Fetch-Site")).toBe(false);
    expect(isSensitiveHeader("Access-Control-Allow-Credentials", "true")).toBe(false);
    expect(isSensitiveHeader(":authority", "api.example")).toBe(false);

    expect(clipHeaders({ "x-api-key": "k", "Private-Token": "p", "Content-Type": "text/plain" })).toEqual({ "Content-Type": "text/plain" });

    expect(maskNetworkUrl("/callback?code=oauth1&tab=2")).toBe("/callback?code=…&tab=2");
    expect(maskNetworkUrl("/n")).toBe("/n");
    expect(maskNetworkUrl("wss://live.example/ws?token=ws-secret&room=1")).toBe("wss://live.example/ws?token=…&room=1");
    expect(maskNetworkUrl("//cdn.example/a?api_key=k1&v=2")).toBe("//cdn.example/a?api_key=…&v=2");
    expect(maskNetworkUrl("https://example.com/reset/8f3k2D9xQ1zRmN4v")).toBe("https://example.com/reset/…");
    expect(maskNetworkUrl("https://example.com/invite/abc123def456")).toBe("https://example.com/invite/…");
    expect(maskNetworkUrl("https://example.com/magic/eyJhbGciOiJIUzI1NiJ9abc123")).toBe("https://example.com/magic/…");
    expect(maskNetworkUrl("https://example.com/reset/email")).toBe("https://example.com/reset/email");
    expect(maskNetworkUrl("https://example.com/api/v1/items/12345")).toBe("https://example.com/api/v1/items/12345");

    expect(
      clipHeaders({
        Link: '<https://api.example/items?pageToken=eyJhbGciOi123&limit=20>; rel="next", </reset/8f3k2D9xQ1zRmN4v>; rel="canonical"',
        Refresh: '0; url=https://example.com/callback?token=ref-tok-99&ok=1',
        "Content-Location": "https://example.com/reset/8f3k2D9xQ1zRmN4v?code=c1",
        "X-Next-Page": "https://api.example/next?api_key=leak-99&page=3",
      }),
    ).toEqual({
      Link: '<https://api.example/items?pageToken=…&limit=20>; rel="next", </reset/…>; rel="canonical"',
      Refresh: "0; url=https://example.com/callback?token=…&ok=1",
      "Content-Location": "https://example.com/reset/…?code=…",
      "X-Next-Page": "https://api.example/next?api_key=…&page=3",
    });

    expect(keptHeaders({ Accept: "application/json", "X-Api-Key": "k", "X-Password": "pw" })).toEqual([{ accept: "application/json" }, true]);
    expect(keptHeaders({ Accept: "application/json", "X-Trace-Id": "t1" })).toEqual([{ accept: "application/json" }, false]);

    const setHeadersCmd = ["set", "headers", '{"Authorization":"Bearer sk-1","X-Api-Key":"k-2","Accept":"application/json"}'];
    expect(isSensitiveCommand(setHeadersCmd)).toBe(true);
    expect(maskSensitiveCommand(setHeadersCmd)).toEqual(["set", "headers", '{"Authorization":"<redacted>","X-Api-Key":"<redacted>","Accept":"application/json"}']);
    expect(isSensitiveCommand(["set", "headers", '{"Accept":"application/json"}'])).toBe(false);
    expect(isSensitiveCommand(["set", "credentials", "alice", "s3cr3t"])).toBe(true);
    expect(maskSensitiveCommand(["set", "credentials", "alice", "s3cr3t"])).toEqual(["set", "credentials", "alice", MASKED]);
    expect(maskSensitiveCommand(["set", "auth", "alice", "s3cr3t"])).toEqual(["set", "auth", "alice", MASKED]);
  });
});
