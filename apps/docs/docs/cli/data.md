---
title: "History, bookmarks and notes"
description: "Read your history, pinned tabs, bookmarks, downloads and recently closed tabs from the terminal, and keep notes per site."
date: "2026-12-01"
---

These commands read what's in your Ardia profiles: what you visited, what you pinned, what you saved and downloaded.

All of them need Ardia running with control on: the **Command Line** plugin's switch, or **Settings › Advanced › Let programs control Ardia** where Command Line isn't installed (see [The control switch](./index.md#the-control-switch)). Private, guest and system profiles are always skipped, and none of them ever print cookies or saved passwords.

## History

```bash
ardia history                                   # today's history, newest first
ardia history --days 7                          # the last week
ardia history --days 7 --domains --limit 20     # the 20 most visited sites this week
ardia history --profile Work --json             # one profile, as JSON
ardia history --days 30 --limit 0               # everything from the last 30 days
```

Each row is one URL with its `url`, `title`, `visits` (in the window you asked for), `total_visits`, `last_visit` (ISO 8601, local time) and `profile`. With `--domains`, each row is one site: `domain`, `visits`, `pages`, `last_visit`, `top_title` and `profile`, most visited first.

| Option | What it does |
| --- | --- |
| `--days N` | How far back to look (default `1`) |
| `--limit N` | At most this many rows (default `200`, `0` for all) |
| `--profile P` | A profile name, or its folder (default: all profiles) |
| `--domains` | One row per domain instead of per URL |
| `--json` | Print JSON |

Only `http` and `https` pages are listed. Pages loaded inside frames and hidden addresses are left out.

## Pinned tabs and favorites

```bash
ardia pinned
ardia pinned --json
```

Lists your favorites (the Top Apps tiles) and pinned tabs, in profile order. Each row has `title`, `url`, `pinned_url` (the address it returns to), `kind` (`favorite` or `pinned`), `folder`, `profile` and `parked` (a profile no window shows right now).

To change pins, use [`ardia tabs pin` and `unpin`](./tabs.md#move-pin-and-arrange).

## Bookmarks, downloads and more

Everything else in your profiles is reachable through [`ardia call`](./call.md). Run `ardia methods` to see what your Ardia offers, and `ardia methods <name>` for one method's parameters. Some you'll use often:

| Data | Read | Change |
| --- | --- | --- |
| Bookmarks | `bookmarks.tree`, `bookmarks.search`, `bookmarks.get` | `bookmarks.add`, `bookmarks.addFolder`, `bookmarks.update`, `bookmarks.move`, `bookmarks.remove` |
| History | `history.search` | `history.remove`, `history.clear` |
| Downloads | `downloads.list`, `downloads.settings` | `downloads.pause`, `resume`, `cancel`, `keep`, `open`, `reveal`, `remove`, `clear`, `setSettings` |
| Recently closed | `closed.list` | `closed.restore`, `closed.clear` |
| Profiles | `profiles.list` | `profiles.create`, `profiles.update`, `profiles.reorder`, `profiles.setDefault` |
| Spaces and groups | `spaces.list`, `tabGroups.list` | (use `ardia tabs` and `ardia groups`) |
| Saved passwords | `passwords.list` (sites and usernames, never passwords) | `passwords.remove` |
| Autofill | `autofill.list` (never card numbers) | |
| Media | `media.list` | `media.control` |

```bash
ardia call bookmarks.search -p query=recipes --json
ardia call bookmarks.tree -p depth:=2 --json
ardia call history.search -p query=invoice -p limit:=20 --json
ardia call downloads.list -p limit:=20 --json
ardia call closed.list --json
```

Check each method's parameters with `ardia methods <name>` before you rely on them. Methods marked as changing something, like `history.clear` or `bookmarks.remove`, act at once.

## Site notes

Site notes are short plain-text notes per site, for scripts and tools that work with pages. When `ardia browse snapshot` runs on a site that has notes, they print first, so you can record where things are, formats and pitfalls once and see them every time.

```bash
ardia notes list                                    # sites that have notes
ardia notes get github.com
ardia notes set github.com "Settings are under the avatar menu."
ardia notes append github.com "Dates are YYYY-MM-DD."
echo "Export is under Reports › CSV" | ardia notes append billing.example.com -
ardia notes rm github.com
```

- A site is a host, optionally with a port (`localhost:3000`).
- Without a site, `notes` works on the site of the `ardia browse` session's tab. Add `--tab <id>` for another tab's.
- `-` reads the text from stdin.
- Notes are kept in Ardia's data folder, one file per site, readable only by you, at most 8 KB each.
- `ardia notes` is the same as `ardia browse notes`.

:::note{notitle}
New notes for a site become trusted after three clean visits. `ardia browse notes approve <site>` trusts them sooner. It's meant to be run by you, at a terminal.
:::

Don't put passwords or other secrets in notes: they're plain text.

## Saved flows

A saved flow turns a lookup you did once on a site into one call that returns just the data. See [Flows](./browse.md#flows-repeat-a-task-in-one-call).
