# Landing pull requests

The Land gate decides on GitHub's servers whether a PR can go in, and the PR's agent merges it by hand once the gate
is green. Auto-merge stays off for this repository (owner's decision, 2026-12-04, #6510). Nobody runs a merge queue on
a Mac, keeps a hold list, or polls GitHub to see whether a PR can go in. The original design is in #5613.

## How a PR lands

1. Open the PR (it closes an issue, as always). Once it's truly done (CI green, threads resolved, its review round and
   any real-input check finished, no owner decision pending), run `scripts/dev/agent/land <pr>`. It adds the `land`
   label, the author's opt-in to the merge queue, then tries GitHub's auto-merge with a squash (two GraphQL calls).
   Here auto-merge is off, so it says the repository merges by hand and queues nothing. It never merges on the spot.
   Once `scripts/dev/agent/land --watch <pr>` or `--status` says "it's green: merge it by hand", merge it with
   the command it prints: `gh pr merge <pr> --squash --match-head-commit <head>`. GitHub then refuses if someone pushed
   after the checks ran.
2. The **Land gate** check (`.github/workflows/pr-gate.yml`, `.github/land/gate.cjs`) is green only when all of these hold:
   - the latest run of every other check and status on the head passed or was skipped, and none is running. A manual run
     that skips a job never replaces what that job said on the PR;
   - `Conventions` ran on the head (it runs on every PR, so its run proves the PR's workflows started; its fork-only
     vouch `gate` job never counts, so an unvouched PR's held-back run doesn't either);
   - only the newest run of each workflow counts, and every workflow run on the head has finished. A run that never
     started fails the gate and names its run ID: look there for a workflow file error or an Actions policy that
     blocks its event;
   - it closes an issue in this repository; one in another repository doesn't count. The gate reads GitHub's
     closing references each time it runs, so editing the description re-checks it. For a PR stacked on another
     branch, where GitHub links none, it reads up to 100 `Closes`, `Fixes` or `Resolves` references from the
     description and counts those that name an issue here. Dependabot's PRs are exempt;
   - the gate could read the head's PRs. When a read fails, the head goes pending and the run fails, so an earlier
     green never stands in for it; the next pass or event reads it again. The PR board shows a head
     green only once the gate wrote success on it;
   - a PR that changes UI files shows it: its description embeds or links a before/after video, or before and after
     screenshots. No label waives it. See [Visual proof](#visual-proof) below;
   - a PR that adds or moves visible desktop UI chrome (`div`/`svg`/`img`, `Icon::`, pill/border/shadow shapes) or
     Settings controls/rows in `crates/ui/src/` or `crates/theme/src/` (`.github/land/ui-surface.cjs`)
     has the `ui-approved` label or a listed reviewer's approval on the current head regardless of `bug` labels or
     external PR scope. Pure bug fixes, color/layout tweaks, cross-file helper refactors with net zero additions,
     and pure removals/reverts pass without UI sign-off.
     That never exempts a change under golden rules 3 to 5, which the gate doesn't check: see `ui-approved` under
     [Opt-in, holds and waivers](#opt-in-holds-and-waivers);
   - Vouch labelled the author `vouch:trusted`;
   - CodeRabbit (`coderabbitai`) reviewed the head cleanly (`SUCCESS`, `NEUTRAL`, or `SKIPPED` with `No files to review`)
     with zero unresolved CodeRabbit review threads (an already-completed clean Codex review on the head, or `ai-review-waived`
     / `codex-waived`, also satisfies the AI review). `gate.serve()` polls checks and threads on waiting `land` PRs every
     minute, and the PR shepherd wakes `Land` if a quiet PR's verdict changes later. If CodeRabbit is paused, skipped by
     config/labels, cancelled, failed, or left unresolved threads, comment `@coderabbitai review` or resolve its threads;
     Greptile checks are advisory and never block the gate;
   - the PR carries `land`, has no `hold` label and isn't a draft;
   - its author isn't unvouched or denounced. An unvouched author's PR lands only by a maintainer's hand, even after
     `run-ci`.
   - When several open PRs share a head, they share the strictest verdict.
   - The gate never asks for an up-to-date branch (#16252): a green PR merges without another run on today's `main`.
     Two green PRs can still break `main` together; whoever merges fixes that forward. The `Merge check` workflow is now
     manual, for a PR you suspect clashes: `scripts/dev/agent/start-workflow merge-check.yml -f sha=<full head SHA>` merges that commit
     into the current `main` and runs the repository-wide rule tests either side changed. It runs the commit's code, so
     read it first. The gate ignores the runs it left on older PRs, whatever they say.
   - `Land` has two jobs that write verdicts. `evaluate` runs on each `pull_request_target` event and judges only that
     PR's head. Its concurrency group is per PR, so PRs never wait for each other, and a newer event on a PR replaces
     the one still running. When GitHub's API limit is used up it waits up to 20 minutes for the reset and judges the
     head then, holding up no other PR. `sweep` runs on the 15-minute schedule and on `workflow_dispatch` (the PR shepherd
     dispatches it when a PR's verdict drifted or still waits and no sweep is active). It alone notices a check or a
     Codex review that finished: once a minute while a PR waits, for up to 50 minutes, `gate.serve()` lists every PR
     labelled `land` and every PR updated since its last pass, and reads in full only those whose checks, comments,
     threads, head or base changed, or that it last read 10 minutes ago. It pauses while the GraphQL budget is low.
     `Land` does not subscribe to `workflow_run`, `check_run` or `issue_comment`, which avoids a run for every finished
     check.
     The two jobs can judge one head at once, so after writing a green the gate reads the head again and replaces the
     green if a `hold`, a failure or anything else arrived meanwhile.
     A sweep that gets no answer from GitHub for 2 minutes ends, and the next one starts over. A cancelled
     `Land / evaluate` on a head means only that a newer event replaced it: read the `Land gate` check instead.
3. Nothing merges by itself: auto-merge and the "land on green" ruleset are off. Once the gate is green, the PR's agent
   merges it with `gh pr merge <pr> --squash --match-head-commit <head>`, naming the head the gate checked.
4. `scripts/dev/agent/land --watch <pr> --deadline 3600`, run with `run_in_background`, reads the PR board and exits:
   - 0 when the PR landed;
   - 3 when it needs you, printing why (it's green and waits for your hand merge, a failed check, a workflow that
     didn't start, no closing issue, a conflict, an open thread, a base that isn't `main`);
   - 4 when it was closed without landing;
   - 124 at the deadline.

   It costs no API quota until the PR leaves the board.

## The events these workflows need

Land, CLA, Vouch and Stale run on `pull_request_target`, which GitHub blocks by default in public repositories
since 2026-12-02. They need it allowed in the repository's Actions policy (Settings, Actions, Policies). The event
is dangerous only when a workflow runs the pull request's code with the repository's token. None of ours does:
each checks out the default branch and reads the PR through the API. `.github/land/gate.test.cjs` fails CI when a
workflow on this or another privileged event checks out anything but the default branch, sets
`allow-unsafe-pr-checkout`, uses an action that isn't on its reviewed pin, runs a shell step that wasn't reviewed,
or calls a script other than its reviewed entry point.

## Opt-in, holds and waivers

- `land`: the author's opt-in. Without it the Land gate fails and the shepherd leaves the PR alone (no stall note,
  no JSON merge, no flake re-run). `scripts/dev/agent/land <pr>` adds it. A verified engine tables PR gets it from CI:
  see [Engine tables PRs](#engine-tables-prs).
- `hold`: overrides `land`. The Land gate fails while it's on. Take it off and the PR lands as soon as it's green.
- `ai-review-waived` (or legacy `codex-waived`): land without a passing AI review of the head. Use it in one of two cases:
  - CodeRabbit skipped the head, failed to run or is down, and no maintainer chose another review;
  - a maintainer asks for another review instead.
    The label comes last, once all three hold: a reviewer who didn't write the change (another agent or a person) read
    this head, its real findings are fixed, and the PR's description or a comment on it says who reviewed which commit
    and what they found. Before merging, whoever merges checks that this note names the exact head they merge. The
    gate can't: the label stays on after any push, the shepherd's included, and a new head needs its own review and
    note. For this case, an agent adds the label only
    when a maintainer tells it to in chat.

  A leftover `greptile-waived` label does nothing.
- `ui-approved` records human sign-off on new or moved desktop UI chrome or Settings controls. A GitHub approval
  on the current head from someone in `.github/UI_APPROVERS.td` (@mantrakp04, @shivamhwp, @araeyn) also counts.
  Review the before/after visual proof first. A human contributor or maintainer driving the session
  can add `ui-approved` or explicitly ask their agent in chat to add it. Agents must never add it on their own. If
  neither has label access, ask a maintainer who does.
  **Exception:** a change under rule 3, 4 or 5 of [The Owner's Golden Rules](../../AGENTS.md#the-owners-golden-rules)
  needs the owner's own approval. Another contributor's approval, or an agent reporting that the owner agreed, is not
  enough. This holds even when the gate doesn't ask for `ui-approved`.
  Run `node .github/land/ui-surface.cjs --diff origin/main...HEAD` locally to check a branch.
- Visual proof has no waiver. A PR that changes UI files lands only with before/after media in its description, even
  when the change shows nothing new on screen: then the before/after proves the affected surface looks the same. A
  stale `visual-proof-waived` label does nothing.
- The gate is a floor, not the bar. It passes two screenshots, but any behavior change the user can notice needs a
  real before/after video wherever its files sit, and static screenshots or proof cards alone prove only purely
  internal changes ([PR media](git-and-prs.md#issues-vouching-pr-media-and-landing)).
- A draft never lands. Mark it ready for review.
- A run that started while the PR was a draft doesn't count once it's ready: GPUI, Linux, Windows and Mobile core skip their
  heavy jobs on a draft, so their green says little. Such a run has its own concurrency group, so it can't cancel the ready
  one, and its first job's name ends in ` (draft)`. The gate ignores it when a ready run exists and otherwise waits with `Ran
  only as a draft`. A workflow that skips work on a draft needs both, which `scripts/ci/workflow-paths.test.mjs` checks (#13411).

## Engine tables PRs

`.github/workflows/pr-gate.yml` (`.github/land/engine-tables.cjs`) checks every head of a PR from an
`engine-tables/<run>` branch of this repository and adds `land` once all of this holds:

- the diff changes only the four `engine/prebuilt/*.tsv` tables and
  `engine/windows/prebuilt.json`, and GitHub listed as many files as the PR says it changes;
- a table only gains rows, each for a key it doesn't have yet. The Windows pin moves to a new key whose source commit
  comes after the old one, with the Chromium version that commit builds;
- each row's release is a prerelease that Engine CI published from a commit on `main`, and its archive has the name and
  URL a build downloads;
- the row's SHA-256 equals the one in the archive's `<asset>.published.json` and GitHub's own digest of the archive, and
  that file names the row's key and asset.

The branch is one `github-actions[bot]` commit on `main`, which passes the CLA check. Don't rebase, re-author or push to
it: the PR may be someone else's, and the branch cleanup only recognizes the bot's own commit.

Anything else fails the `Land tables / verify` check, which turns the Land gate red, and adds no label. That includes
rows carried over from another key (the fourth field) and a pin that rolls back, which a person moves to a branch
with another name and lands as usual. If GitHub couldn't be read, re-run the job.

The label waives nothing: the Land gate still needs every other check, the AI review and a closing issue, and the merge
stays by hand while auto-merge is off. To stop a verified PR, add `hold`: a later push adds `land` again.
The workflow's name doesn't start with `engine` because `scripts/ci/engine-trust.test.mjs` bans `pull_request_target`
there; it runs only the default branch's code and reads the PR through the API.

## Visual proof

The gate reads the PR's changed files (100 per page, paged further only while no UI file has turned up, the
description shows no proof, and the PR is vouched and queued with `land`, up to 1,000 files; larger PRs wait for
visual proof in the description) and GitHub's rendered HTML description (`bodyHTML`) on every run, so editing the
description re-checks it. A file list GitHub can't page to the end (no cursor, a cursor that doesn't move, or a
changed total count) waits instead of passing.

- **UI files.** `crates/ui/src/**` and `crates/theme/src/**` Rust;
  `apps/ios` and `apps/android` source, layouts and images; `apps/site/src/**` pages, components,
  styles, scripts and assets; `apps/site/src/scripts/meadow` `src` (except generated native types), `assets` and `windows`
  source, pages and images. Android XML counts only under UI resource directories (`res/layout*`, `drawable*`,
  `values*`, `color*`, `anim*`, `menu*`, `navigation*`, `mipmap*`, `font*`). Tests and snapshots never
  count (`tests/`, `test/`, `__tests__/`, `__snapshots__/`, `androidTest/`, `tests.rs`, `*_test.rs`, `*.test.*`,
  `*.spec.*`, `*Tests.swift`, `*Test.kt`), and neither do JSON data, docs, phone scripts and config (`res/xml/` backup
  rules, the manifest), the site's release notes and `data/*.json`, or its `.txt`/`.xml` endpoints. Every other directory
  (`crates/state`, `engine/`, `scripts/`, `.github/`) needs no proof.
- **What counts.** The gate scans GitHub's rendered `bodyHTML`, ignoring `<pre>`, `<code>`, and HTML comments, so
  unused link reference definitions and code blocks never count while reference-style images and `alt` text do. Only
  HTTPS links on GitHub's user-attachment hosts (`github.com/user-attachments/assets/...`,
  `user-images.githubusercontent.com`, `private-user-images.githubusercontent.com`) or this repository's `/assets/...`
  or `media/` branch (`raw.githubusercontent.com`, `github.com/.../(raw|blob)/media/...`, `media.githubusercontent.com`)
  count. The description passes with any of: a video (`<video>`/`<source>` or link to `.mp4`, `.mov`, `.webm`, `.m4v`,
  `.gif`, or a GitHub upload link); two or more screenshots (`.png`, `.jpg`, `.jpeg`, `.webp`, `.avif`, `.heic`, or
  embedded GitHub upload `<img>`); or one screenshot with "before" and "after" in visible prose or the image's `alt`
  text (a side-by-side image). An empty `<video>` tag, external hosts, and status badges never count.
- **What fails.** No media: `Missing before/after visual proof for UI changes`. One screenshot with no before and
  after: `Only one screenshot for UI changes`. Both name the first UI files the PR changes.
- Dependabot's PRs are exempt. When the files or the description can't be read, the gate waits instead of passing.

## The PR shepherd

`.github/workflows/maintenance.yml` runs every 5 minutes on the Actions token, from the default branch. GitHub drops
scheduled runs on this repository (in one 48-hour stretch it ran twice, and the board went 1,167 minutes stale, #6553),
so Land nudges it. On each `pull_request_target` event, Land's `nudge` job fetches `pr-board` anonymously with `git`
and reads `board.json`'s `generatedAt`, the time `scripts/dev/agent/land` measures. When the board is over 5 minutes old
(or unreadable, or dated more than 5 minutes ahead) and no shepherd run started in the last 5 minutes, it dispatches
the shepherd (`.github/land/nudge.cjs`). The job holds only `actions: write` and `contents: read`, checks out only the
default branch and reads no pull request data. It nudges only the shepherd; the shepherd in turn dispatches `land.yml`
for a head if any PR's live verdict disagrees with its written `Land gate` check or stays pending with no active `Land`
sweep (a per-PR `evaluate` run doesn't count as one). The nudge needs pull
request activity, so during a quiet stretch with no PR events the board can still age until the schedule fires.

- **Landed bases.** A PR whose base branch already landed in `main` is retargeted to `main`.
- **Known flakes.** A failed run is re-run once when every failed job's log matches an entry in
  `.github/land/flaky.json`. An entry names the issue that tracks the flake, its workflow and job, a pattern, and an
  `expires` date at most 14 days after `added`. A flake is a bug: the entry buys time to fix it, not a way around it.

  ```json
  [{ "issue": 5384, "workflow": "GPUI", "job": "GPUI crates", "pattern": "FSEvents watcher timed out",
     "added": "2026-11-30", "expires": "2026-12-14" }]
  ```
- **JSON-only conflicts.** A trusted, same-repository branch whose only conflicts are in
  `crates/ui/src/settings/whats_sent.json` or `tools/checks/security/boundaries.json` gets `main` merged in by `.github/land/json-merge.cjs`. That three-way merge
  takes keys and list items both sides added, and stops on a key both sides changed. The push uses the ardia-agents
  App token so CI runs on it, and leaves a note: pull before your next push (`git pull --no-rebase`).
- **Stalled PRs.** A team PR that has been quiet for 30 minutes and isn't landing gets the `stalled` label and one
  note naming every reason. Both go away once nothing holds it.
- **Cache prunes.** When GitHub's Actions cache passes 7.5 GB it dispatches `caches.yml`, then waits 30 minutes before
  the next dispatch, since a prune stops just under the same 7.5 GB. Past 8.5 GB it dispatches on every run. The time of the
  last dispatch is `state.cachePruneAt` in `board.json`, so the wait costs no API call.
- **Windows app cache.** When `main` hasn't saved the x64 app cache for 45 minutes it dispatches `windows.yml` with
  `build=x64-app` (`.agents/guides/ci-runners.md`). Its last dispatch is `state.windowsAppBuildAt` in `board.json`,
  and it also reads the workflow's own run history first, in case that write failed.
- **The PR board.** It writes `board.json` to the `pr-board` branch: each PR updated in the last 3 days, with its
  head, Land gate verdict and reasons, open threads, conflicts, auto-merge and stalled reasons.
  A PR that isn't queued and hasn't changed keeps its entry without being read again, and a low GraphQL budget leaves
  the whole board, `generatedAt` included, as it was (`.agents/guides/ci-api-budget.md`).
  `scripts/dev/agent/land --board` lists what's stuck. Run the workflow with `dry_run` to see what it would do.

## API budget

The gate and the shepherd run on the repository's Actions token, not the owner's (`.agents/guides/ci-api-budget.md`). Agents
read the board with `git fetch`, which counts against no API limit. `scripts/dev/agent/gh-app-token` gives agents the
ardia-agents App's own token once the owner has created the App (#5613), so they stop sharing the owner's 5,000 calls
an hour.

## Migration

Auto-merge stays off (#6510), so the Land gate, the stalled notes and the board only report: they block nothing,
and agents merge a green PR by hand. If the owner ever turns on auto-merge and the "land on green" ruleset (#5613):

- delete the local merge-queue and stalled-PR scripts;
- replace hold lists with the `hold` label;
- agents use `scripts/dev/agent/land` instead of `gh pr merge` or a merge loop.
