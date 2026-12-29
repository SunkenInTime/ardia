import { execFileSync } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { decorateFailure } from "../src/browse/answer-codes.ts";
import { safeCode } from "../src/browse/codes.ts";
import { BrowseError } from "../src/browse/daemon-errors.ts";
import { answerOf } from "../src/browse/local-answer.ts";
import { ACCEPT, fetchErrorCode, fetchUrl, run as fetchRun } from "../src/browse/read/fetch.ts";
import { type HopGuard, TransportError } from "../src/browse/read/netguard.ts";
import { TELEMETRY_ERROR_CODES } from "../src/telemetry-schema.ts";

let certDir = "";
let selfSigned: { cert: string; key: string } = { cert: "", key: "" };

beforeAll(() => {
  certDir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-http-codes-"));
  const keyPath = path.join(certDir, "key.pem");
  const certPath = path.join(certDir, "cert.pem");
  execFileSync("openssl", [
    "req", "-x509", "-newkey", "rsa:2048", "-keyout", keyPath, "-out", certPath,
    "-days", "1", "-nodes", "-subj", "/CN=127.0.0.1",
  ], { stdio: "ignore", timeout: 30_000 });
  selfSigned = { cert: fs.readFileSync(certPath, "utf8"), key: fs.readFileSync(keyPath, "utf8") };
});

afterAll(() => {
  if (certDir) fs.rmSync(certDir, { recursive: true, force: true });
});

async function caught(work: Promise<unknown>): Promise<BrowseError> {
  try {
    await work;
  } catch (error) {
    expect(error).toBeInstanceOf(BrowseError);
    return error as BrowseError;
  }
  throw new Error("expected BrowseError");
}

function rejectingGuard(error: Error): HopGuard {
  return {
    check: async (url) => ({ url, address: "127.0.0.1" }),
    request: async () => {
      throw error;
    },
  };
}

describe("read --http fetch failure error codes (#113)", () => {
  test("every fetch failure code is registered in browse codes and telemetry schema", () => {
    for (const code of ["cert", "tls", "dns", "refused", "reset", "timeout", "http"]) {
      expect(safeCode(code)).toBe(code);
      expect(TELEMETRY_ERROR_CODES.has(code)).toBe(true);
    }
  });

  test("classifies real local cert, refused, reset, timeout, and http failures while keeping message text", async () => {
    const tlsServer = Bun.serve({
      hostname: "127.0.0.1",
      port: 0,
      tls: selfSigned,
      fetch: () => new Response("ok"),
    });
    const resetServer = net.createServer((socket) => {
      socket.resetAndDestroy();
    });
    const httpServer = Bun.serve({
      hostname: "127.0.0.1",
      port: 0,
      fetch(req) {
        const url = new URL(req.url);
        if (url.pathname === "/slow") return new Promise((resolve) => setTimeout(() => resolve(new Response("late")), 3000));
        return new Response("missing", { status: 404 });
      },
    });
    await new Promise<void>((resolve) => resetServer.listen(0, "127.0.0.1", resolve));
    const resetPort = (resetServer.address() as net.AddressInfo).port;
    try {
      const certErr = await caught(fetchUrl(`https://127.0.0.1:${tlsServer.port}/secret?token=1`, 5));
      expect(certErr.code).toBe("cert");
      expect(certErr.text).toContain("[SSL: CERTIFICATE_VERIFY_FAILED]");

      const refusedErr = await caught(fetchUrl("http://127.0.0.1:9/", 2));
      expect(refusedErr.code).toBe("refused");
      expect(refusedErr.text).toBe("Couldn't fetch http://127.0.0.1:9/: [Errno 61] Connection refused");

      const resetErr = await caught(fetchUrl(`http://127.0.0.1:${resetPort}/`, 5));
      expect(resetErr.code).toBe("reset");
      expect(resetErr.text).toStartWith(`Couldn't fetch http://127.0.0.1:${resetPort}/: `);

      const timeoutErr = await caught(fetchUrl(`http://127.0.0.1:${httpServer.port}/slow`, 0.25));
      expect(timeoutErr.code).toBe("timeout");
      expect(timeoutErr.text).toBe(`Couldn't fetch http://127.0.0.1:${httpServer.port}/slow: timed out`);

      const httpErr = await caught(fetchRun(`http://127.0.0.1:${httpServer.port}/missing`, {}, {}));
      expect(httpErr.code).toBe("http");
      expect(httpErr.text).toBe(`http://127.0.0.1:${httpServer.port}/missing answered HTTP 404`);

      const answer = answerOf({}, null, certErr);
      expect(answer.get("code")).toBe("cert");
      const httpAnswer = answerOf({}, null, httpErr);
      expect(httpAnswer.get("code")).toBe("http");
      decorateFailure(httpAnswer, "read");
      expect(httpAnswer.get("err")).toBe(`✗ http://127.0.0.1:${httpServer.port}/missing answered HTTP 404\n`);
    } finally {
      tlsServer.stop(true);
      httpServer.stop(true);
      resetServer.close();
    }
  });

  test("classifies TLS handshake, DNS, cert, timeout, and wrapped cause errors through fetchUrl without host-name false positives", async () => {
    const withCode = (code: string, message: string) => Object.assign(new Error(message), { code });

    const tlsErr = await caught(fetchUrl("https://example.test/", 5, ACCEPT, "refuse", rejectingGuard(withCode("ERR_SSL_WRONG_VERSION_NUMBER", "wrong version number"))));
    expect(tlsErr.code).toBe("tls");
    expect(tlsErr.text).toBe("Couldn't fetch https://example.test/: ERR_SSL_WRONG_VERSION_NUMBER: wrong version number");

    const dnsErr = await caught(fetchUrl("https://cert.invalid/", 5, ACCEPT, "refuse", rejectingGuard(withCode("ENOTFOUND", "getaddrinfo ENOTFOUND cert.invalid"))));
    expect(dnsErr.code).toBe("dns");
    expect(dnsErr.text).toBe("Couldn't fetch https://cert.invalid/: [Errno 8] nodename nor servname provided, or not known");

    expect(fetchErrorCode(withCode("EAI_AGAIN", "getaddrinfo EAI_AGAIN tls.invalid"))).toBe("dns");
    expect(fetchErrorCode(withCode("CERT_HAS_EXPIRED", "certificate has expired"))).toBe("cert");
    expect(fetchErrorCode(withCode("ERR_TLS_CERT_ALTNAME_INVALID", "Hostname/IP does not match certificate"))).toBe("cert");
    expect(fetchErrorCode(withCode("EPROTO", "EPROTO: The TLS handshake failed"))).toBe("tls");
    expect(fetchErrorCode(withCode("ECONNREFUSED", "connect ECONNREFUSED"))).toBe("refused");
    expect(fetchErrorCode(withCode("ECONNRESET", "read ECONNRESET"))).toBe("reset");
    expect(fetchErrorCode(withCode("ETIMEDOUT", "connect ETIMEDOUT"))).toBe("timeout");
    expect(fetchErrorCode(new TransportError("timed out waiting for the response headers"))).toBe("timeout");
    expect(fetchErrorCode(new TypeError("fetch failed", { cause: withCode("UNABLE_TO_VERIFY_LEAF_SIGNATURE", "unable to verify") }))).toBe("cert");
    expect(fetchErrorCode(new Error("something unrelated"))).toBeNull();
  });
});
