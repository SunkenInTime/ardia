# Command Line

The `ardia` command as an Ardia plugin: drive Ardia from your terminal or an agent.
Its manual is [docs/cli.md](docs/cli.md).

Ardia ships this plugin built in as one of its official plugins. Install it in one click from **Settings › Plugins**
(or the onboarding step that offers it); once installed it stays, with no switch to turn it off. Installing copies it
into `~/Library/Application Support/Ardia/Programs/cli/`, checks the copy against the digest the release signed, and
links `~/.local/bin/ardia` to it. An `ardia` installed the old way is adopted on update with no click: its link moves
to the new copy, and `~/Library/Application Support/Ardia/CLI/current` points at it, so paths saved through the old
home keep working. Installing turns on "Let the ardia command control Ardia", as the sheet says; after that the setting
is yours. The program runs as you, outside Ardia's sandbox, like anything you install.

It declares:

- `official` and `alwaysOn`, which only a plugin built into Ardia may declare, and the `terminal.fill` icon (`official` lists it among
  Ardia's official plugins; `alwaysOn` means once installed, it stays);
- `programs`: `ardia` (`bin/ardia`), with `afterUpdate` run once per new version, as `install.sh` did after an upgrade:
  `skills install --auto`, `skills refresh`, `computer refresh`;
- the `control` permission.

It has no helper, page or tools.

## Build

```sh
plugins/cli/build.sh <out dir>
```

This writes `<out dir>/cli`, the plugin folder Ardia bundles, packed as `cli-plugin-<version>-<platform>.tar.gz`,
plus the command's tarball `ardia-cli-<version>-<platform>.tar.gz` for Linux and hand installs, each with its
`.sha256`. `bin/ardia` is the TypeScript command as one Bun executable, with its Node-API addon `bin/ardia-libc.so`
beside it and esbuild in `libexec/`; there is no Python and no Rust in it. The version is `plugin.json`'s
(`ARDIA_PLUGIN_VERSION` overrides it for a local build). It needs Bun 1.4.5 and a C compiler; `scripts/build.sh --help`
lists the rest.

## Windows

Build on Windows in Git Bash, with Bun 1.4.5, Node.js and npm; no C compiler is needed. The platform must be the host's:

```sh
ARDIA_PLUGIN_VERSION=<version> ARDIA_CLI_PLATFORM=windows-x64 plugins/cli/build.sh <out dir>
ARDIA_PLUGIN_VERSION=<version> ARDIA_CLI_PLATFORM=windows-arm64 plugins/cli/build.sh <out dir>
```

Each writes `cli-plugin-<version>-<platform>.tar.gz` and `ardia-cli-<version>-<platform>.tar.gz` with their `.sha256`, and
checks the PE headers of `bin/ardia.exe` and `libexec/esbuild.exe` against the platform. `bin/ardia.exe` is the Bun
executable alone: there's no launcher and no addon, and `ts/src/windows.ts` calls Win32 through `bun:ffi` instead. Set
`ARDIA_CLI_PLATFORM` on ARM64, where Git Bash can report x64.

To run a build by hand, keep `bin` and `libexec` together and put `bin` on your user PATH. The command keeps its state in
`%LOCALAPPDATA%\Ardia\CLI`. A data folder given with `--data-dir` must be private to your account. For agents without a
conversation ID of their own, set a distinct `ARDIA_AGENT_ID` per conversation.

What differs from macOS and Linux:

- The control socket is a named pipe, `\\.\pipe\ardia-control-<SID>-<data dir key>`, plus the slots in `ardia.pipes`. A
  busy pipe is retried for two seconds, only before anything but `hello` was sent, and wins over a missing one in errors.
- `spawnGroup` starts a program through `ts/src/windows-main.ts`, which joins a Job Object first and reports over IPC
  whether the program started. Listeners are attached when that report arrives, and the helper stays until then, so no
  output is lost. Its start counts toward the caller's timeout.
- `ardia mcp install` saves the full path of `ardia.exe`, because some MCP clients look for a bare name in the opened
  project first. It prefers the launcher in the data folder's `bin`, which stays valid after updates
  (`ts/src/mcp/command.ts`).
- Site notes escape `:` and reserved names (`aux.example`) in file names (`ts/src/notes-files.ts`).
- Scripts run without an OS sandbox, `ardia computer` isn't available (`computer refresh` does nothing), and hooks run only
  while `ardia hooks run` is open.

## Release

The command has its own version and releases, apart from Ardia's. Bump `version` in `plugin.json`, merge, and push
`cli-v<version>`: `.github/workflows/release-plugins.yml` builds macOS and Linux with Bun, signs and notarizes the macOS
build, and publishes the release in this repo with every artifact, `plugins/cli/install.sh` and a `.sha256` for each.
Then pin it with `scripts/release/official-plugins.py pin --write-installer packaging/cli/install.sh cli <version>`, and
the next Ardia release takes it (`docs/cli.md` › Build and release).

## Test

```sh
cd plugins/cli/ts
bun install --frozen-lockfile --ignore-scripts
sh scripts/build.sh
bun run test
bun run test:replay
ARDIA_M3_CHROME=<chrome> bun run test:old-calls
bun run test:parity
```

`bun run test` runs every file under `ts/tests` except `ts/tests/parity` and the m3 replay corpus, in parallel, each
file in its own `bun test` process (`ts/scripts/test-runner.ts`; `--jobs`/`ARDIA_TEST_JOBS` sets how many at once,
`--file-timeout`/`ARDIA_TEST_FILE_TIMEOUT_MS` how long one file may take before its process group is killed, 5 minutes
by default). Never `bun test --parallel` on Bun 1.3: it reuses a process across files with `--isolate`, and a garbage
collection that finalizes an earlier file's stdio inside `spawnSync` can spin that call forever (oven-sh/bun#44581).
Extra arguments go to each `bun test`, except paths, which pick the files.
`bun run test:old-calls` compares calls that worked in 0.11.0 with the answers that version gave (`ts/tests/old-calls`,
see docs/cli.md); without `ARDIA_M3_CHROME` it skips, except on CI.

`bun run test:replay` replays the m3 recordings (`ts/tests/m3/replay-corpus.test.ts`, macOS only) by themselves,
since the replay diverges when other test files take its CPU (#192). `bun run test:parity` runs the
parity cases: each `ardia` call in `ts/tests/parity/cases` checked against its captured result (`docs/cli.md` › Test).
Both need the built `ts/dist/ardia-ts`. No test needs Python. `ts/assets/plugin.schema.json` is ardia's published
`docs/plugin.schema.json`; CI compares it with ardia main and fails when they differ, so copy it over.

A test that feeds a child a fixed input passes it as `stdin: Buffer.from(...)` to `Bun.spawn` (or `input` to
`spawnSync`), never `proc.stdin.write(...)` then `proc.stdin.end()`. Bun 1.3's FileSink keeps small writes in a
userspace buffer, reports them as written, and `end()` can close the pipe before they reach it, so the child reads an
empty stdin and EOF. A test that writes to a child over time spawns it with `Bun.spawn` and awaits
`proc.stdin.flush()` after each write and before `end()`. The stdin of `node:child_process` in Bun wraps the same
FileSink in a stream that has no `flush()` method, so it can't be fed safely this way.

Nothing passes `"pipe"` past stdio 2 to `node:child_process` (`stdio: [.., .., .., "pipe"]`, `child.stdio[3]`). Bun 1.3
wraps that descriptor in a socket that closes it, and its subprocess closes the same number again when it's garbage
collected, by which time the number belongs to something else: a folder, a socket, Bun's own kqueue.
`tests/no-extra-child-pipes.test.ts` parses every file under `ts/src` and `ts/tests` with the TypeScript compiler and
fails on a `stdio` option whose array has `"pipe"` past index 2, or on `stdio[3]` and later read as `.stdio[n]`,
`.stdio?.[n]` or `["stdio"][n]`. To hand a child a descriptor past 2, redirect it from one of 0-2 in a shell, with the
program as the shell's `$0`: `sh -c 'exec "$0" daemon 3>&1 1>&2' /path/to/ardia-core`.

On macOS a program can finish before Bun starts watching it. Bun then reports its end, and throws away output nobody
listens to yet, before the promise callbacks after `spawn()` run. So `spawnGroup` (`ts/src/proc/group.ts`) takes its
listeners as an argument and attaches them in the same step as `spawn()` (on Windows, see above): never add an output listener after awaiting
it. Under `bun test`, Bun 1.4.5 reports such an end inside `spawn()` itself for the first program a file starts
(oven-sh/bun#45483), so `ts/bunfig.toml` preloads `ts/tests/event-loop-turn.ts`, which waits one event-loop turn before
the hooks and tests; run `bun test` from `ts`, where Bun reads that file. `ts/tests/early-exit.test.ts` holds every
`spawn` until the program has ended and checks both.

The command and Ardia talk over the control socket, whose protocol both sides check at `hello`
(`ts/src/protocol.ts` `PROTOCOL`, `MIN_APP_PROTOCOL`; ardia's `automationMethods.ts` `PROTOCOL`,
`MIN_CLIENT_PROTOCOL`): raise your minimum when you need the other side's newer behaviour, and the mismatch says which
one to update.
