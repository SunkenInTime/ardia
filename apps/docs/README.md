# Ardia Docs

The user documentation for Ardia, built with [Bloody](https://bloodydocs.com). You write Markdown in `docs/`, and Bloody makes the site from it. `bloody` is a single program: there is nothing to install with npm and nothing to compile.

Only the sources are committed. The built site (`out/`) is made from them every time and is ignored by Git.

## What's in here

| Path              | What it is                                                        |
| ----------------- | ----------------------------------------------------------------- |
| `docs/`           | The pages, one `.md` file each. `docs/cli/` is the Command Line section. |
| `docs/meta.json`  | The sidebar: its categories, their icons and the order of the pages. |
| `bloody.json`     | Site name, description, public URL, header links, icons, share image and font. `"cards"` off keeps the one share image for every page. |
| `style.css`       | Colors, matched to ardia.dev.                                     |
| `logo.svg`        | The mark beside the site's name, for light and dark.              |
| `head.html`       | The web manifest and the browser's theme color.                   |
| `public/`         | Icons, font, share image and web manifest, copied into the site.  |
| `scripts/`        | Tests that hold the pages to the Command Line release and the Windows installer. |

## Run it locally

On a Mac with Apple Silicon and macOS 15 or later, on Linux, and on Windows inside WSL, install `bloody` once. It is one file and goes to `~/.local/bin`.

```bash
curl -fsSL https://bloodydocs.com/install.sh | sh -s -- --version 0.3.2
cd apps/docs
bloody dev
```

On an older Mac, run it in Docker, from the repository root. The second command alone is enough from then on.

```bash
docker build --platform linux/amd64 --target bloody --tag ardia-docs --file infra/docs/Dockerfile apps/docs
docker run --rm -it --platform linux/amd64 -p 3000:3000 -v "$PWD/apps/docs:/src" ardia-docs bloody dev --host
```

Open http://localhost:3000/docs. The site shows what you save, and says on the page when something in a file is wrong.

`bloody check` looks for broken links, missing pictures and unknown components in all pages. The deploy runs it too and stops when it finds something.

## Write a page

Add an `.md` file to `docs/` with frontmatter:

```yaml
---
title: "Page title"
description: "One line for search results and link previews."
date: "2026-12-01"
---
```

The title is the page's heading, so the text starts right away. Its first paragraph is shown large under the title. Then name the file in `docs/meta.json`, without `.md`, where it belongs in the sidebar. A page in `docs/cli/` goes into `docs/cli/meta.json`. A category is a line such as `---[panel-left]Browsing---`, with one of [these icons](https://bloodydocs.com/docs/ui/components/icon).

Link to other pages by their file, such as `[Sync](./sync.md#turn-on-sync-on-your-first-computer)`. Editors and GitHub can follow such a link, and `bloody check` can tell when it leads nowhere.

Notes, steps, tabs, cards and lists that open work without imports:

```md
:::info{notitle}
A box. Others are `note`, `tip`, `success`, `warning` and `danger`.
:::

:::steps
### First step [!toc]

What to do.
:::

:::tabs
::tab[macOS]{icon=apple}
Text for one system.

::tab[Linux]{icon=terminal}
Text for another.
:::
```

The [Bloody docs](https://bloodydocs.com/docs/ui/components) show each one. `[!toc]` keeps a step out of the list of headings beside the text.

## Deploy on Hexclave

The docs app deploys as a private Hexclave service (`ardia-docs` in `infra/docs/`) and is served at `https://ardia.dev/docs` through `infra/site/nginx.conf`.

`.github/workflows/deploy.yml` builds and deploys it on pushes to `main` touching `apps/docs/**` or `infra/docs/**`. To build the image contents locally (this needs Docker) and check what Hexclave would receive, run these commands from the repository root.

```bash
npm ci --prefix infra/hexclave-cli --ignore-scripts --no-audit --no-fund
infra/docs/deploy.sh build
node infra/hexclave-cli/check-uploads.mjs
```

`deploy.sh build` runs the Dockerfile's build stage and writes its output to `infra/docs/app.tar`. Hexclave gets only that file and the Dockerfile, and unpacks it into the runtime image. `.gitignore` leaves `app.tar` out and `.dockerignore` puts it back, so keep both entries.

- `infra/docs/Dockerfile` downloads `bloody`, compares it with its checksum, checks the pages and builds the site. The runtime image gets the program and `out/`, and runs `bloody serve`, which answers with the pages, their Markdown, search and the MCP server.
- `bloody.json` keeps `"origin": "https://ardia.dev"` and `"root": "/docs"` so the sitemap, `robots.txt`, `llms.txt`, and `.well-known/mcp.json` point at `/docs`.
- To update Bloody, change `BLOODY_VERSION` and `BLOODY_SHA256` in the Dockerfile and the version above. Each [release](https://github.com/madster456/bloody/releases) has the checksum in a file beside the program.
- Building and checking the archive locally requires no secrets. CI gives the Hexclave key only to the deploy step.
