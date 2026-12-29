# CI's GitHub API budget

Every workflow here calls the API with the repo's `GITHUB_TOKEN`, an installation token of the GitHub Actions app.
Every workflow in the repo shares its budget of 1,000 REST requests an hour, plus a separate GraphQL points budget.
No workflow uses a GitHub App token of its own. When the budget runs out, every bot fails with
"API rate limit exceeded for installation": `cla`, `identity`, the gates, vouch.

## What one pull request run costs

| Check | Event | REST | GraphQL |
| - | - | - | - |
| `cla` (`.github/cla/cla.cjs`) | opened, synchronize, reopened | 0, or 1 when its comment must change | 1 (more only past 100 commits or comments) |
| `cla` | a signing comment | 4: the comment, the signature, the run lookup, the re-run | 1 |
| `cla` | `recheck` | 1, plus 1 when it re-runs a failed check | 1 |
| `cla` | merged | 1 (lock) | 0 |
| `gate` (every `pull_request` workflow, forks only) | pull_request | 0 for a trusted or denounced author; 1 for an unvouched one, whose `run-ci` label is read live; 1–2 on a re-run | 0 |
| `vouch` | synchronize, ready_for_review, converted_to_draft by the team or a bot (their edits start no runner) | 0 | 0 |
| `vouch` | the same by anyone else | 1 per 100 open issues and pull requests of that author (0 for a vouched one), plus writes that change something | 1, plus up to 3 while `mergeable` is unknown |
| `vouch` sweep (`rulesPass` in `.github/vouch/vouch.cjs`) | daily, a push to `VOUCHED.td`, a vouch command | writes that change something | 1 per 25 open PRs since the rules began, then at most 3 per 100 linked issues and unresolved threads of the PRs the rules apply to, plus 2 per PR it changes and 1 per read of an unknown `mergeable`. Nesting both in the list cost 41 per 25 PRs on 2026-12-26 |
| `stale` | anything on a pull request not labelled `stale` | 0 | 0 |
| `GPUI test scope` (`scripts/ci/gpui-reuse.mjs`) | `land` or `full-ci` added | 0. `GPUI crates` reads the earlier run's test reports only when the Mac or the Linux tests run again without the other, or that run never compared them: 1 per download step with a run ID plus 1 per report (up to 11 when both steps read the same run) | 2: the earlier runs' checks, and the job scopes each scope job recorded in a notice |
| Kani `which proofs run`, `Linux engine fixture scope` (`scripts/ci/matrix-reuse.mjs`) | `land` or `full-ci` added, when the run has jobs to start | 0 | 2 each: the same query as `GPUI test scope` |
| `Land gate` (`.github/land/gate.cjs`) | the event that started its run (a PR event, schedule, or dispatch) | 0, or 1 when its verdict changes | 2: the PRs on the head, then the PR with its checks and closing issues (more past 100 checks or with several PRs on the head, plus 1 for a stacked PR's `Closes` references, plus 1 per extra 100 changed files while no UI file has turned up and the description shows no proof), and the same again after it writes a green, to confirm nothing changed meanwhile |
| `Land gate` pass | at most once a minute while a PR labelled `land` waits, across the whole repository | 1 per changed verdict | 1 per 20 PRs labelled `land`, 1 per 20 PRs updated since the last pass (from 20 minutes before its event on a run's first pass, 3 days on a scheduled or manual run), plus 1 or more per PR with over 100 checks. Measured on 2026-12-22: 2 points and 8 s for a minute pass, 7 for a 15-minute look back, 18 for 30 minutes, 119 and 212 s for 3 days |
| PR shepherd (`.github/land/shepherd.cjs`) | every 5 minutes | 4 for the board, 1 for the Actions cache usage, 1 to dispatch `caches.yml` (at most every 30 minutes below 8.5 GB), 1 for the age of the Windows app cache, 1 for its last manual run when that cache looks old, 1 to dispatch `windows.yml` (at most every 45 minutes), plus writes that change something, up to 10 flake log reads, and 1–2 calls to wake `land.yml` only when a PR's verdict drifted or waits with no active `Land` sweep | 1 per 100 PRs updated in the last 3 days, 1 for stalled PRs, 1 for landed bases, 1 per 35 green heads, then 1 per 10 PRs it reads in full (see below) |
| Caches (`scripts/ci/prune-caches.mjs`) | every 15 minutes, or a shepherd dispatch | 1 per 100 caches, 1 per deleted cache, and 1 per pull request (up to 20, then 1 per 100 open ones) whose caches no prefix rule already deletes | 0 |
| Windows `identity` (`scripts/ci/windows-reuse.mjs`) | `land` or `full-ci` added | 0 | 2: the earlier runs' checks and the job scopes each one recorded in a notice |
| Linux `identity` (`scripts/ci/linux-reuse.mjs`) | `full-ci` added | 0 | 2: the same query as Windows `identity` |
| `Rust check scope` (`scripts/ci/rust-reuse.mjs`) | `land` or `full-ci` added | 0 | 2: the same query as Windows `identity` |
| Windows x64 or Arm64 build, `GPUI Windows (x64)` (`windows-cache.sh fetch`) | no Cargo cache matched | 3: `main`'s copies of the cache, the run that made the newest one, and one download. Each copy that didn't come from a push or dispatch run of the same workflow (`windows.yml` or `gpui.yml`) costs 1 more lookup, 5 at most | 0 |
| The same three builds (`windows-cache.sh copy-is-fresh`) | a push to `main` saves the Cargo cache after matching one | 3 at most when the newest copy came from the same workflow: `main`'s copies of the cache, the run that made the newest one, and its `Cargo.lock`. Each copy that didn't costs 1 more lookup, with 5 runs looked up at most. A manual run, or one that matched no cache, costs 0 | 0 |
| Mac release `build`, `intel-build` (`macos-cargo-copy.sh fetch`, `copy-is-fresh`) | `fetch`: no Cargo cache matched. `copy-is-fresh`: a run on `main` that builds its own commit matched one | 3 each at most when the newest copy came from `release.yml`, plus 1 per copy that didn't, with 5 runs looked up at most | 0 |
| Land nudge (`.github/land/nudge.cjs`) | `pull_request_target` | 0 while the board is under 5 minutes old (it reads `generatedAt` from an anonymous `git fetch` of `pr-board`); when it's older, at most 1 list of recent shepherd runs and 1 shepherd dispatch per nudge, with no retries | 0 |

A `Land gate` pass no longer reads every PR in full, so these figures replace the ones in its row. It spends 1 point per
25 PRs labelled `land` and 1 per 100 open PRs back to the last pass (all of them on a scheduled or manual run's first
pass), then 1 per 10 PRs that changed since they were last judged, 1 per PR whose unresolved threads need an author, and
1 or more per PR with over 200 checks. A queued PR nothing changed on is read again after 10 minutes. Measured on
2026-12-26 with 22 queued PRs: 5 points for a minute pass, 11 for a run's first one.

The shepherd reads in full every PR labelled `land`, since its actions depend on them, and any other PR only when its
header changed (head, base, `updatedAt`, review threads, check counts), its last verdict wasn't settled, or the rules in
`gate.cjs`, `ui-surface.cjs` or `shepherd.cjs` did. The rest keep their `board.json` entry, with the header's hash and
read time in `state.reads`. Entries over an hour old are read again, the oldest 20 per run, so a change the header
can't show (two checks swapping results, an edited comment) lasts a few hours at most on a PR that isn't queued.
`mergeable` always comes from the header and is left out of the hash, because every merge to `main` resets it. A PR
read in full costs 1 more per unresolved thread lookup, per distinct set of `Closes` references on a stacked PR, and
per 100 checks past 200. Measured on 2026-12-26 with 650 PRs, 23 of them queued: 20 points for a run, 24 with 20 hourly
rereads due, and 175 for the first run after those rules change.

The schedules are best-effort: GitHub drops scheduled runs on this repository, and in one 48-hour stretch the
shepherd's 5-minute cron and the sweep's 15-minute cron ran twice each (#6553). The Land nudge backs up the shepherd
only. Its cost is bounded by the rate of pull request events, and its `land-nudge` concurrency group collapses a
burst to one running nudge and one pending; a dispatch happens only when no shepherd run started in the last 5 minutes.
With no pull request events the board can still age.

Land starts no run when a check finishes; when each one did, 55 runs queued 2 to 12 minutes each for 8 seconds of work
on 2026-12-22. A pull request event runs `evaluate` in that PR's own concurrency group, so a burst on one PR keeps only
the newest run and PRs never wait for each other (#16252). Schedules and dispatches share `land-gate-sweep`: at most one
sweep runs and one waits.

## Keeping it low
- Read what the event already holds (`github.event.pull_request`: labels, author, association) before calling the API.
  Read live on a re-run (`GITHUB_RUN_ATTEMPT` > 1), where labels may have changed since the event, and before
  anything a label decides, such as `run-ci` on an unvouched author's pull request, which a maintainer may have added
  or taken off while the run waited in the queue.
- Decide who the author is (`TEAM.td`, a bot) before any read, and stop there when the rules don't apply to them.
- Count a query's points before nesting a list in a list. GitHub charges one request per parent of each connection and
  divides by 100, so `comments(first: 1)` inside `reviewThreads(first: 100)` inside 20 PRs is 2,000 requests: it took
  a sweep page from 2 points to 22 and used up the whole budget every half hour (#16552). `gate.FACT_FIELDS` is also the
  shepherd's, for every PR on its board. `rateLimit(dryRun: true) { cost }` prices a query for free, and
  `.github/land/gate.test.cjs` holds each of the gate's queries to 1 point.
- Stop before the budget is gone: a sweep that sees fewer than 500 points left waits for the reset and leaves them to
  the checks a PR event starts. The shepherd stops there too: it leaves the board as it was, still prunes the Actions
  cache and keeps the Windows app cache (REST only), and the first run after the reset acts on what it missed. It checks
  before every GraphQL read, each further page of one PR's files, threads or checks included.
- A sweep the API refuses waits for the reset inside its 50 minutes, then judges the head it was dispatched for again. If
  the reset is later than that, the run ends red when it never finished a pass, still owes that head a verdict or met
  another error no finished pass has cleared. Otherwise it ends green with a warning, since the next scheduled sweep
  reads the last 3 days again.
- Ask GraphQL for everything at once: `cla` reads the commits, the comments, the head and the signature file
  (`object(expression: "cla-signatures:signatures/cla-v1.json")`) in one query.
- Write only what changes: compare the bot's comment, labels and statuses before writing them.
- When the GraphQL budget is used up, wait for it instead of failing the pull request: `waitForTheLimit` in
  `.github/quota/quota.cjs` waits up to 20 minutes per check for the reset GitHub names, and the job's `timeout-minutes`
  has to leave room for that. `cla` (its REST calls too), `Land / evaluate` and the tracked parity gaps use it. A reset
  further away fails at once and says when to re-run. Moving a read to REST is no way out, since that budget is smaller.
- Never skip a required check's job to save calls: a skipped job counts as passed. Return early inside the step.
- Every script runs from the default branch (`sparse-checkout: .github`, `persist-credentials: false`), never
  from the pull request, so a pull request can't change its own checks or the lists they trust.
- Each script's tests (`.github/*/*.test.cjs`) pin its calls with a stub that
  records every request.
