#!/usr/bin/env python3
"""Bounded GitHub rate-limit and transient-read retries for Engine CI shell scripts.

  gh_retry.py release-json <owner/repo> <tag>
  gh_retry.py read -- <command...>
  gh_retry.py write -- <command...>
  gh_retry.py curl-read --output <file> -- <curl args...>

Reads retry HTTP 403/429 rate-limit refusals (honoring Retry-After and X-RateLimit-Reset up to a shared
per-job budget) and transient 5xx/network errors. Writes retry ONLY explicit GitHub rate-limit refusals so a
publish, release upload, issue create, or pull request create never runs twice on an ambiguous error.
Real permission 403 and 404 responses fail immediately with GitHub's message logged.
"""

import argparse
import datetime
import email.utils
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import time

RATE_LIMIT_CAP = 600.0
RATE_LIMIT_BUDGET = 600.0
RATE_LIMIT_RESET_MARGIN = 1.0
RATE_LIMIT_ATTEMPTS = 7
RATE_LIMIT_FALLBACK_DELAYS = (15.0, 30.0, 60.0, 120.0, 240.0, 300.0, 300.0)
TRANSIENT_ATTEMPTS = 4
TRANSIENT_DELAYS = (10.0, 20.0, 40.0)
RETRYABLE_HTTP_CODES = {500, 502, 503, 504}
RETRYABLE_CURL_CODES = {6, 7, 18, 28, 35, 52, 55, 56}
SLEEP = time.sleep
MAX_ITERATIONS = RATE_LIMIT_ATTEMPTS + TRANSIENT_ATTEMPTS

STATUS_LINE_RE = re.compile(r"^HTTP/\S+\s+(\d{3})\b")
RATE_LIMIT_RE = re.compile(
    r"rate limit (?:already )?exceeded|secondary rate limit|abuse detection|too many requests|HTTP 429\b",
    re.IGNORECASE,
)
GRAPHQL_RE = re.compile(r"\bGraphQL:|api\.github\.com/graphql\b", re.IGNORECASE)
TRANSIENT_RE = re.compile(
    r"HTTP 50[0234]\b|50[0234]\s+(?:Internal Server Error|Bad Gateway|Service Unavailable|Gateway Timeout)|"
    r"internal server error|bad gateway|service unavailable|gateway timeout|connection reset|connection refused|"
    r"timed out|i/o timeout|unexpected eof|\beof\b|tls handshake timeout|could not resolve host|no such host|"
    r"dial tcp|temporary failure|server closed idle connection|client connection lost|broken pipe",
    re.IGNORECASE,
)


class EnvClock:
    def __init__(self):
        raw = os.environ.get("GH_RETRY_NOW")
        self.fixed = float(raw) if raw else None
        self.no_sleep = os.environ.get("GH_RETRY_NO_SLEEP") == "1"

    def now(self):
        return self.fixed if self.fixed is not None else time.time()

    def sleep(self, seconds):
        if self.fixed is not None:
            self.fixed += seconds
        if not self.no_sleep:
            SLEEP(seconds)


class Budget:
    def __init__(self, get_now, wait, err_stream, budget_file=None, max_budget=None):
        self.get_now = get_now
        self.wait = wait
        self.err_stream = err_stream
        env_file = os.environ.get("GH_RETRY_BUDGET_FILE")
        self.budget_file = pathlib.Path(budget_file or env_file) if (budget_file or env_file) else None
        if max_budget is not None:
            initial = float(max_budget)
        else:
            raw_sec = os.environ.get("GH_RETRY_BUDGET_SECONDS")
            initial = float(raw_sec) if raw_sec else RATE_LIMIT_BUDGET
        self.remaining = initial
        self.rate_attempts = 0
        self.transient_attempts = 0

    def read_remaining(self):
        if self.budget_file and self.budget_file.exists():
            try:
                return max(0.0, float(self.budget_file.read_text().strip()))
            except (OSError, ValueError):
                return 0.0
        return self.remaining

    def consume(self, delay):
        current = self.read_remaining()
        cap = min(current, RATE_LIMIT_CAP)
        if delay > cap:
            return False, f" wait={delay:.0f}s exceeds remaining job budget={cap:.0f}s"
        left = max(0.0, current - delay)
        self.remaining = left
        if self.budget_file:
            tmp = self.budget_file.with_name(f"{self.budget_file.name}.{os.getpid()}.tmp")
            tmp.write_text(f"{left:.3f}\n")
            os.replace(tmp, self.budget_file)
        return True, ""

    def try_rate_limit(self, label, headers):
        delay = retry_after_seconds(headers, self.get_now())
        source = "Retry-After"
        if delay is None and headers.get("x-ratelimit-remaining") == "0":
            try:
                delay = max(0.0, float(headers["x-ratelimit-reset"]) - self.get_now()) + RATE_LIMIT_RESET_MARGIN
                source = "X-RateLimit-Reset"
            except (KeyError, ValueError):
                delay = None
        if delay is None:
            delay = RATE_LIMIT_FALLBACK_DELAYS[min(self.rate_attempts, len(RATE_LIMIT_FALLBACK_DELAYS) - 1)]
            source = "backoff"
        if self.rate_attempts >= RATE_LIMIT_ATTEMPTS - 1:
            return False, ""
        ok, detail = self.consume(delay)
        if not ok:
            return False, detail
        self.rate_attempts += 1
        log_stderr(self.err_stream, f"{label} ({source}); sleeping {delay:.0f}s (retry {self.rate_attempts}/{RATE_LIMIT_ATTEMPTS - 1})")
        self.wait(delay)
        return True, ""

    def try_transient(self, label):
        if self.transient_attempts >= TRANSIENT_ATTEMPTS - 1:
            return False
        delay = TRANSIENT_DELAYS[self.transient_attempts]
        ok, _ = self.consume(delay)
        if not ok:
            return False
        self.transient_attempts += 1
        log_stderr(self.err_stream, f"{label}; sleeping {delay:.0f}s (retry {self.transient_attempts}/{TRANSIENT_ATTEMPTS - 1})")
        self.wait(delay)
        return True


def redact(text):
    for var in ("GH_TOKEN", "ENGINES_TOKEN"):
        secret = os.environ.get(var)
        if secret:
            text = text.replace(secret, "[redacted]")
    return text


def write_bytes(stream, data):
    if not data:
        return
    if isinstance(stream, bytearray):
        stream.extend(data)
    else:
        stream.write(data)
        stream.flush()


def log_stderr(stderr, message):
    write_bytes(stderr, (redact(message) + "\n").encode("utf-8"))


def parse_header_blocks(raw_headers):
    chosen = None
    for block in re.split(r"\r?\n\r?\n", raw_headers.decode("utf-8", errors="replace").strip()):
        lines = block.splitlines()
        if lines and STATUS_LINE_RE.match(lines[0]):
            chosen = lines
    if not chosen:
        return None, {}
    status = int(STATUS_LINE_RE.match(chosen[0]).group(1))
    return status, {k.strip().lower(): v.strip() for line in chosen[1:] if ":" in line for k, v in [line.split(":", 1)]}


def parse_http_output(raw):
    pos, status, headers, body = 0, None, {}, raw
    while raw[pos:].startswith(b"HTTP/"):
        chunk = raw[pos:]
        match = re.search(rb"\r?\n\r?\n", chunk)
        hdr_status, hdr_map = parse_header_blocks(chunk[:match.start()] if match else chunk)
        if hdr_status is None:
            break
        status, headers = hdr_status, hdr_map
        if not match:
            return status, headers, b""
        pos += match.end()
        body = raw[pos:]
    return status, headers, body


def retry_after_seconds(headers, now):
    raw = headers.get("retry-after")
    if not raw:
        return None
    try:
        return max(0.0, float(raw))
    except ValueError:
        pass
    try:
        parsed = email.utils.parsedate_to_datetime(raw)
        if parsed.tzinfo is None:
            parsed = parsed.replace(tzinfo=datetime.timezone.utc)
        return max(0.0, parsed.timestamp() - now)
    except (TypeError, ValueError, OverflowError):
        return None


def is_rate_limit(status, headers, text):
    if status == 429:
        return True
    if status in (403, None):
        return headers.get("x-ratelimit-remaining") == "0" or bool(headers.get("retry-after")) or bool(RATE_LIMIT_RE.search(text))
    return False


def probe_rate_limit_headers(cmd, headers, text, run_cmd):
    if headers.get("retry-after") or (headers.get("x-ratelimit-remaining") == "0" and headers.get("x-ratelimit-reset")):
        return headers
    if not cmd or pathlib.Path(cmd[0]).name != "gh":
        return headers
    try:
        probe = run_cmd([cmd[0], "api", "rate_limit"])
    except OSError:
        return headers
    if probe.returncode != 0:
        return headers
    try:
        payload = json.loads((probe.stdout or b"").decode("utf-8", errors="replace"))
        resource = "graphql" if GRAPHQL_RE.search(text) else "core"
        limit = payload.get("resources", {}).get(resource, {})
        if limit.get("remaining") == 0 and isinstance(limit.get("reset"), (int, float)):
            return {**headers, "x-ratelimit-remaining": "0", "x-ratelimit-reset": str(limit["reset"])}
    except (ValueError, AttributeError):
        pass
    return headers


def extract_message(body_bytes, stderr_bytes):
    text = body_bytes.decode("utf-8", errors="replace").strip()
    if text:
        try:
            payload = json.loads(text)
            if isinstance(payload, dict) and isinstance(payload.get("message"), str):
                return redact(" ".join(payload["message"].split()))[:240]
        except (ValueError, RecursionError):
            pass
    return redact(" ".join((stderr_bytes.decode("utf-8", errors="replace").strip() or text).split()))[:240]


def format_headers(headers):
    pairs = (("x-ratelimit-remaining", "X-RateLimit-Remaining"), ("x-ratelimit-reset", "X-RateLimit-Reset"), ("retry-after", "Retry-After"))
    return " ".join(f"{name}={headers.get(key, '-')}" for key, name in pairs)


def is_transient_read_error(status, text, curl_rc=None):
    if curl_rc is not None and curl_rc in RETRYABLE_CURL_CODES:
        return status is None or status in RETRYABLE_HTTP_CODES or 200 <= status < 400
    if status is not None:
        return status in RETRYABLE_HTTP_CODES
    return bool(TRANSIENT_RE.search(text))


def resolve_io(runner, sleep, now, stdout, stderr):
    clock = EnvClock()
    default_run = lambda cmd, **kw: subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, **kw)
    return (default_run if runner is None else runner, clock.sleep if sleep is None else sleep,
            clock.now if now is None else now, sys.stdout.buffer if stdout is None else stdout,
            sys.stderr.buffer if stderr is None else stderr)


def run_release_json(gh_repo, tag, runner=None, sleep=None, now=None, stdout=None, stderr=None, budget_file=None, max_budget=None):
    run_cmd, wait, get_now, out_stream, err_stream = resolve_io(runner, sleep, now, stdout, stderr)
    budget = Budget(get_now, wait, err_stream, budget_file=budget_file, max_budget=max_budget)
    path = f"repos/{gh_repo}/releases/tags/{tag}"
    for _ in range(MAX_ITERATIONS):
        result = run_cmd(["gh", "api", "-i", path])
        status, headers, body = parse_http_output(result.stdout or b"")
        if status == 200:
            write_bytes(out_stream, body)
            return 0
        if status == 404:
            return 1
        raw_err = result.stderr or b""
        combined = body.decode("utf-8", errors="replace") + "\n" + raw_err.decode("utf-8", errors="replace")
        message = extract_message(body, raw_err)
        if is_rate_limit(status, headers, combined):
            ok, detail = budget.try_rate_limit(f"publish: rate limited on {path} (HTTP {status or 'no-answer'})", headers)
            if ok:
                continue
            log_stderr(err_stream, f"publish: HTTP {status or 'no-answer'} for {path} {format_headers(headers)}{detail} message={json.dumps(message)}")
            return 2
        if (status is None or status in RETRYABLE_HTTP_CODES) and budget.try_transient(f"publish: transient failure on {path} (HTTP {status or 'no-answer'})"):
            continue
        log_stderr(err_stream, f"publish: HTTP {status or 'no-answer'} for {path} {format_headers(headers)} message={json.dumps(message)}")
        return 2
    return 2


def run_command(cmd, mode="read", runner=None, sleep=None, now=None, stdout=None, stderr=None, budget_file=None, max_budget=None):
    run_cmd, wait, get_now, out_stream, err_stream = resolve_io(runner, sleep, now, stdout, stderr)
    budget = Budget(get_now, wait, err_stream, budget_file=budget_file, max_budget=max_budget)
    for _ in range(MAX_ITERATIONS):
        result = run_cmd(cmd)
        raw_out, raw_err = result.stdout or b"", result.stderr or b""
        if result.returncode == 0:
            write_bytes(out_stream, raw_out)
            write_bytes(err_stream, raw_err)
            return 0
        status, headers, _ = parse_http_output(raw_out)
        combined = raw_out.decode("utf-8", errors="replace") + "\n" + raw_err.decode("utf-8", errors="replace")
        if is_rate_limit(status, headers, combined):
            headers = probe_rate_limit_headers(cmd, headers, combined, run_cmd)
            ok, detail = budget.try_rate_limit(f"gh_retry: rate limited on {cmd[0]} {mode}", headers)
            if ok:
                continue
            message = extract_message(raw_out, raw_err)
            log_stderr(err_stream, f"gh_retry: rate limit exhausted for {cmd[0]} {mode}{detail} {format_headers(headers)} message={json.dumps(message)}")
        elif mode == "read" and is_transient_read_error(status, combined) and budget.try_transient(f"gh_retry: transient read error on {cmd[0]}"):
            continue
        write_bytes(out_stream, raw_out)
        write_bytes(err_stream, raw_err)
        return result.returncode
    return 1


def run_curl_read(output_path, curl_args, runner=None, sleep=None, now=None, stderr=None, budget_file=None, max_budget=None):
    run_cmd, wait, get_now, _, err_stream = resolve_io(runner, sleep, now, None, stderr)
    budget = Budget(get_now, wait, err_stream, budget_file=budget_file, max_budget=max_budget)
    out_file = pathlib.Path(output_path)
    filtered_args = [arg for arg in curl_args if arg not in ("-f", "--fail")]
    for _ in range(MAX_ITERATIONS):
        fd, hdr_name = tempfile.mkstemp(prefix="gh-retry-hdr-")
        os.close(fd)
        hdr_path = pathlib.Path(hdr_name)
        try:
            result = run_cmd(["curl", "-sS", "-D", str(hdr_path), "-o", str(out_file), *filtered_args])
            raw_hdr = hdr_path.read_bytes() if hdr_path.exists() else b""
        finally:
            hdr_path.unlink(missing_ok=True)
        status, headers = parse_header_blocks(raw_hdr)
        if result.returncode == 0 and status is not None and 200 <= status < 300:
            return 0
        body = b""
        if out_file.exists():
            try:
                with out_file.open("rb") as fh:
                    body = fh.read(4096)
            except OSError:
                body = b""
            out_file.unlink(missing_ok=True)
        raw_err = result.stderr or b""
        combined = body.decode("utf-8", errors="replace") + "\n" + raw_err.decode("utf-8", errors="replace")
        message = extract_message(body, raw_err)
        if is_rate_limit(status, headers, combined):
            ok, detail = budget.try_rate_limit(f"gh_retry: curl rate limited (HTTP {status or 'no-answer'})", headers)
            if ok:
                continue
            log_stderr(err_stream, f"gh_retry: curl HTTP {status or 'no-answer'}{detail} {format_headers(headers)} message={json.dumps(message)}")
            return result.returncode or 22
        if is_transient_read_error(status, combined, curl_rc=result.returncode or None) and budget.try_transient(f"gh_retry: curl transient error (rc={result.returncode}, HTTP {status or 'no-answer'})"):
            continue
        log_stderr(err_stream, f"gh_retry: curl failed (rc={result.returncode}, HTTP {status or 'no-answer'}) {format_headers(headers)} message={json.dumps(message)}")
        return result.returncode or 22
    return 22


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="subcommand", required=True)
    p_rel = sub.add_parser("release-json")
    p_rel.add_argument("repo")
    p_rel.add_argument("tag")
    for name in ("read", "write"):
        sub.add_parser(name).add_argument("cmd", nargs=argparse.REMAINDER)
    p_curl = sub.add_parser("curl-read")
    p_curl.add_argument("--output", required=True)
    p_curl.add_argument("args", nargs=argparse.REMAINDER)
    parsed = parser.parse_args(argv)
    if parsed.subcommand == "release-json":
        return run_release_json(parsed.repo, parsed.tag)
    if parsed.subcommand in ("read", "write"):
        cmd = parsed.cmd[1:] if parsed.cmd and parsed.cmd[0] == "--" else parsed.cmd
        return run_command(cmd, mode=parsed.subcommand) if cmd else parser.error(f"{parsed.subcommand} requires a command")
    args = parsed.args[1:] if parsed.args and parsed.args[0] == "--" else parsed.args
    return run_curl_read(parsed.output, args) if args else parser.error("curl-read requires curl arguments")


if __name__ == "__main__":
    sys.exit(main())
