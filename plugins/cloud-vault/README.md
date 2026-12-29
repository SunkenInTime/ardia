# Cloud Vault

A manifest 3 Ardia plugin: an end-to-end encrypted password manager that syncs through the
[Cloud Vault service](../../apps/vault/README.md). The design, threat model and protocol are in
[`spec/cloud-vault.md`](../../spec/cloud-vault.md).

- **Zero knowledge.** Your master password stretches (PBKDF2-SHA256, 600,000 rounds) into a master key on this
  Mac. HKDF splits it into an auth key, sent to the server as your Better Auth password, and a wrapping key that
  never leaves the device. A random 256-bit vault key, wrapped with AES-256-GCM, encrypts every item with its own
  random IV and associated data binding the user, item, version, kind and schema, so the server can't read,
  swap, replay or roll back an item without the client noticing.
- **Logins, verification codes, cards, addresses, notes and passkey records.** TOTP codes follow RFC 6238
  (SHA-1, SHA-256 or SHA-512, 6 to 8 digits) from `otpauth://totp` links or bare setup keys.
- **Fills only the page you're looking at.** The companion extension stamps each request with the browser's own
  view of the tab (its URL, frame and focus). The plugin answers only the companion's background, only for the
  top frame of the focused, active tab, and only with logins saved for that exact site (its `www.` twin, an
  http-to-https upgrade, or, when you choose, its registrable domain under the full Public Suffix List). A fill
  is bound to the page document that asked for it and dropped if the vault locks or the page moves meanwhile.
- **Sync.** Delta pulls from a validated revision cursor, optimistic concurrency on every write, sealed
  tombstones for deletes, an offline queue that stays encrypted on disk and drains in batches the server
  accepts, and newest-edit-wins conflict handling. Server replies, deletions included, are authenticated with
  the vault key before they touch local state, so a bad reply can't erase a local edit or a saved item. Every
  local change is written to plugin storage (4 MiB host limit) before it shows up in memory. An expired session asks you to sign in again and keeps every queued edit.
- **Locks itself.** After 15 idle minutes, from the Lock command or the panel. Locking wipes the vault key and
  every decrypted item from memory; copied passwords and codes leave the clipboard after 30 seconds.

## Pieces

| Path | What it does |
| --- | --- |
| `src/crypto.ts`, `src/backend.ts` | Key hierarchy and item envelopes, over a WebCrypto backend |
| `src/totp.ts`, `src/matching.ts`, `src/psl.ts`, `src/generator.ts`, `src/items.ts` | Codes, site matching on the generated Public Suffix List (`scripts/psl.mjs`), passwords, item model |
| `src/api.ts`, `src/auth.ts`, `src/vault.ts`, `src/sync.ts`, `src/pages.ts` | Server client, Better Auth sessions in `ardia/secrets`, local vault, sync, page checks |
| `src/autofill.ts`, `src/bridge.ts`, `src/rpc.ts` | Fill and save policy, companion messages, the crypto job queue |
| `src/controller.ts`, `src/runtime.ts`, `src/main.ts`, `src/panel.tsx`, `src/editor.ts` | App state, host wiring, commands, the dock panel and its editor state |
| `ext/` | The companion MV3 extension: WebCrypto engine, sender-stamping relay and the page script |

The plugin VM has no WebCrypto, so the companion's background service worker runs every crypto operation. It
holds no keys: each job carries what it needs and the answer goes straight back over Ardia's private loopback
bridge, as a reply to the companion's own request, never as a broadcast.

## Commands

| Command | What it does |
| --- | --- |
| Cloud Vault: Fill Login | Fills the best login for the active tab |
| Cloud Vault: Copy Verification Code | Copies the active tab's current code |
| Cloud Vault: Generate Password | Copies a new 20-character password |
| Cloud Vault: Sync Now | Pulls and pushes changes |
| Cloud Vault: Lock | Wipes the vault key from memory |

Unlocking needs the master password, so it happens in the panel.

## Install

Copy this folder to `~/.config/ardia/plugins/cloud-vault`, then turn it on in
Settings › Plugins › Plugin Access after reviewing what it asks for. To use your own server, run
[`apps/vault`](../../apps/vault/README.md) and enter its address on the sign-in screen.

## Test

```sh
node --test plugins/cloud-vault/test/*.test.ts
```
