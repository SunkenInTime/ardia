import json
import os
import pathlib
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

CI = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(CI))


def write(path, text, mode=0o644):
    path = pathlib.Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    os.chmod(path, mode)
    return path


class GhRetryUnitTest(unittest.TestCase):
    def setUp(self):
        import gh_retry

        self.mod = gh_retry

    def fake_run(self, outcomes):
        queue = list(outcomes)
        calls = []

        def runner(cmd, **kwargs):
            calls.append(list(cmd))
            if not queue:
                raise AssertionError(f"unexpected call {cmd}")
            item = queue.pop(0)
            if callable(item):
                return item(cmd, kwargs)
            rc, out, err = item
            return subprocess.CompletedProcess(cmd, rc, out, err)

        return runner, calls

    def test_release_json_returns_body_on_200_and_exits_1_on_404_without_retry(self):
        runner, calls = self.fake_run([(0, b"HTTP/2.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"id\":1}", b"")])
        sleeps = []
        out = bytearray()
        err = bytearray()
        rc = self.mod.run_release_json("o/r", "engine-abc", runner=runner, sleep=sleeps.append, now=lambda: 1000.0,
                                       stdout=out, stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(bytes(out), b'{"id":1}')
        self.assertEqual(sleeps, [])
        self.assertEqual(len(calls), 1)

        runner, calls = self.fake_run([(1, b"HTTP/2.0 404 Not Found\r\n\r\n{\"message\":\"Not Found\"}", b"gh: Not Found (HTTP 404)")])
        sleeps = []
        out = bytearray()
        err = bytearray()
        rc = self.mod.run_release_json("o/r", "engine-abc", runner=runner, sleep=sleeps.append, now=lambda: 1000.0,
                                       stdout=out, stderr=err)
        self.assertEqual(rc, 1)
        self.assertEqual(sleeps, [])
        self.assertEqual(len(calls), 1)

    def test_release_json_waits_for_rate_limit_reset_and_succeeds(self):
        limited = (
            1,
            b"HTTP/2.0 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: 1500\r\n\r\n"
            b'{"message":"API rate limit exceeded for installation"}',
            b"gh: API rate limit exceeded (HTTP 403)\n",
        )
        ok = (0, b"HTTP/2.0 200 OK\r\n\r\n{\"prerelease\":true}", b"")
        runner, calls = self.fake_run([limited, ok])
        clock = [1000.0]
        sleeps = []

        def fake_sleep(seconds):
            sleeps.append(seconds)
            clock[0] += seconds

        out = bytearray()
        err = bytearray()
        rc = self.mod.run_release_json("o/r", "engine-abc", runner=runner, sleep=fake_sleep, now=lambda: clock[0],
                                       stdout=out, stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(bytes(out), b'{"prerelease":true}')
        self.assertEqual(sleeps, [501.0])
        self.assertEqual(len(calls), 2)

    def test_release_json_respects_http_date_retry_after_and_429(self):
        limited = (
            1,
            b"HTTP/2.0 429 Too Many Requests\r\nRetry-After: Thu, 24 Dec 2026 14:40:00 GMT\r\n\r\n"
            b'{"message":"secondary rate limit"}',
            b"",
        )
        ok = (0, b"HTTP/2.0 200 OK\r\n\r\n{\"ok\":true}", b"")
        runner, calls = self.fake_run([limited, ok])
        clock = [1798123100.0]
        sleeps = []

        def fake_sleep(seconds):
            sleeps.append(seconds)
            clock[0] += seconds

        out = bytearray()
        err = bytearray()
        rc = self.mod.run_release_json("o/r", "engine-abc", runner=runner, sleep=fake_sleep, now=lambda: clock[0],
                                       stdout=out, stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(sleeps, [100.0])
        self.assertEqual(len(calls), 2)

    def test_release_json_fails_fast_when_rate_limit_exceeds_budget(self):
        limited = (
            1,
            b"HTTP/2.0 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: 3000\r\n\r\n"
            b'{"message":"API rate limit exceeded"}',
            b"",
        )
        runner, calls = self.fake_run([limited])
        sleeps = []
        out = bytearray()
        err = bytearray()
        rc = self.mod.run_release_json("o/r", "engine-abc", runner=runner, sleep=sleeps.append, now=lambda: 1000.0,
                                       stdout=out, stderr=err)
        self.assertEqual(rc, 2)
        self.assertEqual(sleeps, [])
        self.assertEqual(len(calls), 1)
        self.assertIn("exceeds remaining job budget", err.decode())
        self.assertIn("API rate limit exceeded", err.decode())

    def test_release_json_fails_immediately_on_permission_403_with_message_and_redacts_token(self):
        denied = (
            1,
            b"HTTP/2.0 403 Forbidden\r\nX-RateLimit-Remaining: 4999\r\n\r\n"
            b'{"message":"Resource not accessible by integration s3cr3t-tok"}',
            b"gh: Resource not accessible by integration (HTTP 403)\n",
        )
        runner, calls = self.fake_run([denied])
        sleeps = []
        out = bytearray()
        err = bytearray()
        with mock.patch.dict(os.environ, {"GH_TOKEN": "s3cr3t-tok"}):
            rc = self.mod.run_release_json("o/r", "engine-abc", runner=runner, sleep=sleeps.append, now=lambda: 1000.0,
                                           stdout=out, stderr=err)
        self.assertEqual(rc, 2)
        self.assertEqual(sleeps, [])
        self.assertEqual(len(calls), 1)
        text = err.decode()
        self.assertIn("HTTP 403", text)
        self.assertIn("Resource not accessible by integration", text)
        self.assertNotIn("s3cr3t-tok", text)
        self.assertIn("[redacted]", text)

    def test_read_retries_5xx_and_rate_limit_but_not_permission_403_or_404(self):
        runner, calls = self.fake_run([
            (1, b"", b"gh: 502 Bad Gateway (HTTP 502)\n"),
            (1, b"", b"gh: API rate limit exceeded for installation (HTTP 403)\n"),
            (1, b"", b"probe unavailable\n"),
            (0, b"ok\n", b""),
        ])
        sleeps = []
        out = bytearray()
        err = bytearray()
        rc = self.mod.run_command(["gh", "api", "repos/o/r/pulls/1"], mode="read", runner=runner,
                                  sleep=sleeps.append, now=lambda: 1000.0, stdout=out, stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(bytes(out), b"ok\n")
        self.assertEqual(len(calls), 4)
        self.assertEqual(len(sleeps), 2)

        for label, stderr_msg in (
            ("permission 403", b"gh: Resource not accessible by integration (HTTP 403)\n"),
            ("missing release", b"release not found\n"),
        ):
            runner, calls = self.fake_run([(1, b"", stderr_msg)])
            sleeps = []
            out = bytearray()
            err = bytearray()
            rc = self.mod.run_command(["gh", "release", "view", "t"], mode="read", runner=runner,
                                      sleep=sleeps.append, now=lambda: 1000.0, stdout=out, stderr=err)
            self.assertEqual(rc, 1, label)
            self.assertEqual(len(calls), 1, label)
            self.assertEqual(sleeps, [], label)

    def test_write_retries_only_rate_limit_refusals_and_never_5xx_or_network_errors(self):
        runner, calls = self.fake_run([
            (1, b"", b"gh: API rate limit exceeded for installation (HTTP 403)\n"),
            (1, b"", b"probe unavailable\n"),
            (1, b"", b"gh: HTTP 429: Too Many Requests\n"),
            (1, b"", b"probe unavailable\n"),
            (0, b"https://github.com/o/r/issues/1\n", b""),
        ])
        sleeps = []
        out = bytearray()
        err = bytearray()
        rc = self.mod.run_command(["gh", "issue", "create"], mode="write", runner=runner,
                                  sleep=sleeps.append, now=lambda: 1000.0, stdout=out, stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(len(calls), 5)
        self.assertEqual(len(sleeps), 2)

        for label, stderr_msg in (
            ("502", b"gh: 502 Bad Gateway (HTTP 502)\n"),
            ("504", b"HTTP 504: Gateway Timeout\n"),
            ("network", b"Post https://api.github.com/...: EOF\n"),
            ("timeout", b"dial tcp: i/o timeout\n"),
            ("already exists", b"HTTP 422: already_exists\n"),
            ("permission 403", b"gh: Resource not accessible by integration (HTTP 403)\n"),
            ("org pr block", b"GitHub Actions is not permitted to create or approve pull requests.\n"),
        ):
            runner, calls = self.fake_run([(1, b"", stderr_msg)])
            sleeps = []
            out = bytearray()
            err = bytearray()
            rc = self.mod.run_command(["gh", "release", "upload"], mode="write", runner=runner,
                                      sleep=sleeps.append, now=lambda: 1000.0, stdout=out, stderr=err)
            self.assertEqual(rc, 1, label)
            self.assertEqual(len(calls), 1, label)
            self.assertEqual(sleeps, [], label)
            self.assertIn(stderr_msg.decode().strip(), err.decode(), label)

    def test_curl_read_retries_rate_limit_and_5xx_and_fails_fast_on_permission_403_and_max_size(self):
        tmp = pathlib.Path(tempfile.mkdtemp(prefix="gh-retry-curl-"))
        self.addCleanup(shutil.rmtree, tmp, True)
        dest = tmp / "artifact.zip"

        def write_curl(status_blocks, body, rc=0):
            def fn(cmd, kwargs):
                hdr_path = pathlib.Path(cmd[cmd.index("-D") + 1])
                out_path = pathlib.Path(cmd[cmd.index("-o") + 1])
                hdr_path.write_bytes(status_blocks)
                if body is not None:
                    out_path.write_bytes(body)
                return subprocess.CompletedProcess(cmd, rc, b"", b"")
            return fn

        clock = [1000.0]
        sleeps = []

        def fake_sleep(seconds):
            sleeps.append(seconds)
            clock[0] += seconds

        runner, calls = self.fake_run([
            write_curl(b"HTTP/2 403 \r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: 1120\r\n\r\n",
                       b'{"message":"API rate limit exceeded"}', rc=0),
            write_curl(b"HTTP/2 302 \r\nLocation: https://blob.example/a\r\n\r\nHTTP/1.1 200 OK\r\n\r\n",
                       b"ZIPBYTES", rc=0),
        ])
        err = bytearray()
        rc = self.mod.run_curl_read(str(dest), ["--proto", "=https", "https://api.github.com/x"],
                                    runner=runner, sleep=fake_sleep, now=lambda: clock[0], stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(dest.read_bytes(), b"ZIPBYTES")
        self.assertEqual(sleeps, [121.0])
        self.assertEqual(len(calls), 2)

        dest.unlink()
        runner, calls = self.fake_run([
            write_curl(b"HTTP/2 403 \r\nX-RateLimit-Remaining: 4990\r\n\r\n",
                       b'{"message":"Must have admin rights"}', rc=0),
        ])
        sleeps = []
        err = bytearray()
        rc = self.mod.run_curl_read(str(dest), ["https://api.github.com/x"],
                                    runner=runner, sleep=sleeps.append, now=lambda: 1000.0, stderr=err)
        self.assertNotEqual(rc, 0)
        self.assertEqual(len(calls), 1)
        self.assertEqual(sleeps, [])
        self.assertFalse(dest.exists())
        self.assertIn("Must have admin rights", err.decode())

        runner, calls = self.fake_run([
            write_curl(b"", None, rc=63),
        ])
        sleeps = []
        err = bytearray()
        rc = self.mod.run_curl_read(str(dest), ["https://api.github.com/x"],
                                    runner=runner, sleep=sleeps.append, now=lambda: 1000.0, stderr=err)
        self.assertEqual(rc, 63)
        self.assertEqual(len(calls), 1)
        self.assertEqual(sleeps, [])

        runner, calls = self.fake_run([
            write_curl(b"HTTP/1.1 200 OK\r\n\r\n", b"PARTIAL", rc=18),
            write_curl(b"HTTP/1.1 200 OK\r\n\r\n", b"COMPLETE", rc=0),
        ])
        sleeps = []
        err = bytearray()
        rc = self.mod.run_curl_read(str(dest), ["https://api.github.com/x"],
                                    runner=runner, sleep=sleeps.append, now=lambda: 1000.0, stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(dest.read_bytes(), b"COMPLETE")
        self.assertEqual(len(calls), 2)
        self.assertEqual(sleeps, [10.0])

        runner, calls = self.fake_run([
            write_curl(b"HTTP/2 302 \r\nLocation: https://blob.example/a\r\n\r\n", None, rc=56),
            write_curl(b"HTTP/2 302 \r\nLocation: https://blob.example/a\r\n\r\nHTTP/1.1 200 OK\r\n\r\n", b"AFTER302", rc=0),
        ])
        sleeps = []
        err = bytearray()
        rc = self.mod.run_curl_read(str(dest), ["https://api.github.com/x"],
                                    runner=runner, sleep=sleeps.append, now=lambda: 1000.0, stderr=err)
        self.assertEqual(rc, 0)
        self.assertEqual(dest.read_bytes(), b"AFTER302")
        self.assertEqual(len(calls), 2)
        self.assertEqual(sleeps, [10.0])

    def test_shared_job_budget_caps_several_refused_commands_in_a_row_and_probes_rate_limit(self):
        tmp = pathlib.Path(tempfile.mkdtemp(prefix="gh-retry-budget-"))
        self.addCleanup(shutil.rmtree, tmp, True)
        budget_file = tmp / "budget"
        budget_file.write_text("300\n")
        clock = [1000.0]
        sleeps = []

        def fake_sleep(seconds):
            sleeps.append(seconds)
            clock[0] += seconds

        def probe_json(reset):
            return json.dumps({"resources": {"core": {"remaining": 0, "reset": reset}}}).encode()

        runner1, _ = self.fake_run([
            (1, b"", b"gh: API rate limit exceeded for installation (HTTP 403)\n"),
            (0, probe_json(1120), b""),
            (0, b"first\n", b""),
        ])
        out1, err1 = bytearray(), bytearray()
        rc1 = self.mod.run_command(["gh", "api", "repos/o/r/releases/tags/t"], mode="read", runner=runner1,
                                   sleep=fake_sleep, now=lambda: clock[0], stdout=out1, stderr=err1, budget_file=budget_file)
        self.assertEqual(rc1, 0)
        self.assertEqual(sleeps, [121.0])

        runner2, _ = self.fake_run([
            (1, b"", b"gh: API rate limit exceeded for installation (HTTP 403)\n"),
            (0, probe_json(1271), b""),
            (0, b"second\n", b""),
        ])
        out2, err2 = bytearray(), bytearray()
        rc2 = self.mod.run_command(["gh", "api", "repos/o/r/commits/refs/tags/t"], mode="read", runner=runner2,
                                   sleep=fake_sleep, now=lambda: clock[0], stdout=out2, stderr=err2, budget_file=budget_file)
        self.assertEqual(rc2, 0)
        self.assertEqual(sleeps, [121.0, 151.0])

        runner3, calls3 = self.fake_run([
            (1, b"", b"gh: API rate limit exceeded for installation (HTTP 403)\n"),
            (0, probe_json(1332), b""),
        ])
        out3, err3 = bytearray(), bytearray()
        rc3 = self.mod.run_command(["gh", "issue", "create"], mode="write", runner=runner3,
                                   sleep=fake_sleep, now=lambda: clock[0], stdout=out3, stderr=err3, budget_file=budget_file)
        self.assertEqual(rc3, 1)
        self.assertEqual(len(calls3), 2)
        self.assertEqual(sleeps, [121.0, 151.0])
        self.assertLessEqual(sum(sleeps), 300.0)
        self.assertIn("exceeds remaining job budget=28s", err3.decode())
        self.assertIn("API rate limit exceeded for installation", err3.decode())

    def run_limited_once(self, cmd, mode, message, resources, max_budget=300):
        runner, calls = self.fake_run([
            (1, b"", message),
            (0, json.dumps({"resources": resources}).encode(), b""),
            (0, b"ok\n", b""),
        ])
        clock = [1000.0]
        sleeps = []

        def fake_sleep(seconds):
            sleeps.append(seconds)
            clock[0] += seconds

        out, err = bytearray(), bytearray()
        rc = self.mod.run_command(cmd, mode=mode, runner=runner, sleep=fake_sleep, now=lambda: clock[0],
                                  stdout=out, stderr=err, max_budget=max_budget)
        self.assertEqual(rc, 0, err.decode())
        self.assertEqual(bytes(out), b"ok\n")
        self.assertEqual(calls, [cmd, ["gh", "api", "rate_limit"], cmd])
        return sleeps, err.decode()

    def test_graphql_rate_limit_waits_for_the_graphql_reset_while_core_has_quota(self):
        resources = {"core": {"remaining": 4200, "reset": 1030}, "graphql": {"remaining": 0, "reset": 1280}}
        for cmd, mode, message in (
            (["gh", "issue", "list"], "read", b"GraphQL: API rate limit exceeded for installation ID 1.\n"),
            (["gh", "issue", "create"], "write", b"GraphQL: API rate limit already exceeded for installation ID 1.\n"),
            (["gh", "pr", "list"], "read", b"HTTP 403: API rate limit exceeded (https://api.github.com/graphql)\n"),
            (["gh", "pr", "create"], "write", b"pull request create failed: GraphQL: API rate limit exceeded for installation ID 1.\n"),
        ):
            with self.subTest(cmd=cmd):
                sleeps, err = self.run_limited_once(cmd, mode, message, resources)
                self.assertEqual(sleeps, [281.0])
                self.assertIn("X-RateLimit-Reset", err)

    def test_each_api_ignores_the_other_apis_exhausted_quota(self):
        rest = b"gh: API rate limit exceeded for installation (HTTP 403)\n"
        graphql = b"GraphQL: You have exceeded a secondary rate limit.\n"
        spent, left = {"remaining": 0, "reset": 1280}, {"remaining": 4200, "reset": 1030}
        for message, resources, expected in (
            (rest, {"core": {"remaining": 0, "reset": 1120}, "graphql": spent}, [121.0]),
            (rest, {"core": left, "graphql": spent}, [15.0]),
            (graphql, {"core": spent, "graphql": left}, [15.0]),
            (graphql, {"core": spent}, [15.0]),
        ):
            with self.subTest(message=message, resources=resources):
                sleeps, _ = self.run_limited_once(["gh", "api", "x"], "read", message, resources)
                self.assertEqual(sleeps, expected)


class EngineShellRetryIntegrationTest(unittest.TestCase):
    def setUp(self):
        self.tmp = pathlib.Path(tempfile.mkdtemp(prefix="engine-shell-retry-"))

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_publish_sh_release_json_retries_rate_limit_and_fails_immediately_on_permission_403(self):
        source = (CI / "publish.sh").read_text()
        self.assertIn("gh_retry.py", source)
        self.assertNotIn("2>/dev/null", source[source.index("release_json() {"):source.index("uploaded() {")])
        functions = source[source.index("release_json() {"):source.index("\ncase \"$platform\" in")]
        counter = self.tmp / "count"
        counter.write_text("0")
        write(self.tmp / "bin/gh", f"""#!/bin/bash
n=$(($(cat "{counter}") + 1))
echo "$n" >"{counter}"
if [ "$1 $2" = "api -i" ]; then
  if [ "$n" = 1 ]; then
    printf 'HTTP/2.0 403 Forbidden\\r\\nX-RateLimit-Remaining: 0\\r\\nX-RateLimit-Reset: 1005\\r\\n\\r\\n{{"message":"API rate limit exceeded"}}'
    exit 1
  fi
  printf 'HTTP/2.0 200 OK\\r\\n\\r\\n{{"prerelease":true,"draft":false,"assets":[]}}'
  exit 0
fi
exit 9
""", 0o755)
        script = f"set -euo pipefail\nci_dir={CI}\n" + functions + "release_json engine-x\n"
        env = dict(os.environ, PATH=f"{self.tmp / 'bin'}:{os.environ['PATH']}", gh_repo="o/r",
                   GH_RETRY_NO_SLEEP="1", GH_RETRY_NOW="1000")
        r = subprocess.run(["bash", "-c", script], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn('"prerelease":true', r.stdout)
        self.assertEqual(counter.read_text().strip(), "2")

        counter.write_text("0")
        write(self.tmp / "bin/gh", f"""#!/bin/bash
n=$(($(cat "{counter}") + 1))
echo "$n" >"{counter}"
printf 'HTTP/2.0 403 Forbidden\\r\\nX-RateLimit-Remaining: 4999\\r\\n\\r\\n{{"message":"Bad credentials"}}'
exit 1
""", 0o755)
        r = subprocess.run(["bash", "-c", script], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 2)
        self.assertEqual(counter.read_text().strip(), "1")
        self.assertIn("Bad credentials", r.stderr)

    def test_publish_sh_mark_published_retries_rate_limit_but_never_502_on_upload(self):
        source = (CI / "publish.sh").read_text()
        functions = source[source.index("release_json() {"):source.index("\ncase \"$platform\" in")]
        digest = "b" * 64
        release = json.dumps({"prerelease": True, "draft": False, "assets": [
            {"name": "a.zip", "size": 10, "state": "uploaded", "digest": f"sha256:{digest}"},
            {"name": "a.zip.sha256", "size": 10, "state": "uploaded"},
        ]})
        uploads = self.tmp / "uploads"
        uploads.write_text("0")
        write(self.tmp / "bin/gh", f"""#!/bin/bash
case "$1 $2" in
  'api -i')
    printf 'HTTP/2.0 200 OK\\r\\n\\r\\n%s' '{release}'
    ;;
  'release upload')
    n=$(($(cat "{uploads}") + 1))
    echo "$n" >"{uploads}"
    if [ "$n" = 1 ]; then
      echo 'gh: API rate limit exceeded for installation (HTTP 403)' >&2
      exit 1
    fi
    echo uploaded >&2
    ;;
  *) exit 9 ;;
esac
""", 0o755)
        script = f"set -euo pipefail\nci_dir={CI}\nkey=K\n" + functions + f"mark_published t a.zip {digest} a.zip.sha256\n"
        env = dict(os.environ, PATH=f"{self.tmp / 'bin'}:{os.environ['PATH']}", gh_repo="o/r", dest=str(self.tmp),
                   GH_RETRY_NO_SLEEP="1", GH_RETRY_NOW="1000")
        r = subprocess.run(["bash", "-c", script], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(uploads.read_text().strip(), "2")

        uploads.write_text("0")
        write(self.tmp / "bin/gh", f"""#!/bin/bash
case "$1 $2" in
  'api -i')
    printf 'HTTP/2.0 200 OK\\r\\n\\r\\n%s' '{release}'
    ;;
  'release upload')
    n=$(($(cat "{uploads}") + 1))
    echo "$n" >"{uploads}"
    echo 'gh: 502 Bad Gateway (HTTP 502)' >&2
    exit 1
    ;;
  *) exit 9 ;;
esac
""", 0o755)
        r = subprocess.run(["bash", "-c", script], capture_output=True, text=True, env=env)
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(uploads.read_text().strip(), "1")

    def test_uploaded_but_answer_lost_never_retries_or_overwrites(self):
        source = (CI / "publish.sh").read_text()
        self.assertNotIn("--clobber", source)
        functions = source[source.index("release_json() {"):source.index("\ncase \"$platform\" in")]
        digest = "b" * 64
        release = json.dumps({"prerelease": True, "draft": False, "assets": [
            {"name": "a.zip", "size": 10, "state": "uploaded", "digest": f"sha256:{digest}"},
            {"name": "a.zip.sha256", "size": 10, "state": "uploaded"},
        ]})
        server_asset = self.tmp / "server-published.json"
        uploads = self.tmp / "uploads-lost"
        uploads.write_text("0")
        write(self.tmp / "bin/gh", f"""#!/bin/bash
case "$1 $2" in
  'api -i')
    printf 'HTTP/2.0 200 OK\\r\\n\\r\\n%s' '{release}'
    ;;
  'release upload')
    n=$(($(cat "{uploads}") + 1))
    echo "$n" >"{uploads}"
    if [ "$n" = 1 ]; then
      cp "$6" "{server_asset}"
      echo 'Post https://uploads.github.com/...: unexpected EOF' >&2
      exit 1
    fi
    echo 'OVERWROTE' >"{server_asset}"
    exit 0
    ;;
  *) exit 9 ;;
esac
""", 0o755)
        script = f"set -euo pipefail\nci_dir={CI}\nkey=K\n" + functions + f"mark_published t a.zip {digest} a.zip.sha256\n"
        env = dict(os.environ, PATH=f"{self.tmp / 'bin'}:{os.environ['PATH']}", gh_repo="o/r", dest=str(self.tmp),
                   GH_RETRY_NO_SLEEP="1", GH_RETRY_NOW="1000")
        r = subprocess.run(["bash", "-c", script], capture_output=True, text=True, env=env)
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(uploads.read_text().strip(), "1")
        self.assertTrue(server_asset.exists())
        self.assertNotEqual(server_asset.read_text().strip(), "OVERWROTE")

    def test_commit_tables_and_store_pr_engines_use_retry_wrapper(self):
        commit_tables = (CI / "commit-tables.sh").read_text()
        store_pr = (CI / "store-pr-engines.sh").read_text()
        self.assertIn("gh_retry.py", commit_tables)
        self.assertIn("gh_retry.py", store_pr)
        self.assertIn("gh_retry_write", commit_tables)
        self.assertIn("gh_retry_write", store_pr)
        self.assertIn("curl-read", store_pr)


if __name__ == "__main__":
    unittest.main()
