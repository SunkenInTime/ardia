# OpenCode Side Chat

A manifest 3 Ardia plugin that keeps an OpenCode chat in the right dock while you switch tabs.

- Streams answers from `opencode run --format json`, with no local HTTP server.
- Shows the active tab in a pill that follows tab switches and title changes as they happen.
- Liquid Glass composer, full-width Markdown answers and a work log of tool calls.
- Turning the plugin off ends every process it started.

## Commands

| Command | Keys |
| --- | --- |
| New OpenCode Chat | Cmd/Ctrl+Alt+N |
| Stop OpenCode | Cmd/Ctrl+Alt+K |

## Using another command

The plugin runs the `command` list from its storage, or `opencode run --format json` when there is
none, and adds your prompt (with the active tab's address) as the last argument. Ardia's tests point
it at `mock/opencode-mock.sh` (or `mock/opencode-mock.cmd` on Windows), which streams a fixed answer.

## Install

Copy this folder to `~/.config/ardia/plugins/opencode-sidechat`, then turn it on in
Settings › Plugins › Plugin Access after reviewing what it asks for.
