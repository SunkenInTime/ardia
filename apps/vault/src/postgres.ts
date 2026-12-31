import { transaction } from "./db.ts";
import type { Row, SqlClient, SqlPool } from "./db.ts";
import { ACCOUNT_SIGN_IN_WINDOW_MS, ENVELOPE_OVERHEAD_BYTES, MAX_AUDIT_EVENTS, MAX_KNOWN_ADDRESSES, MAX_RESPONSE_BYTES, checkChanges, conflicted, iso, judge, overQuota, storedKind } from "./repository.ts";
import type { Applied, AuditEvent, Change, Envelope, KeyRecord, KeyWrite, Kind, Page, SignInCount, VaultRepository } from "./repository.ts";

const ITEM_COLUMNS = "item_id, kind, version, revision, deleted, data, updated_at";

const BUDGETED_PAGE = `WITH ranked AS (
  SELECT revision, row_number() OVER ordered AS position, sum(coalesce(octet_length(data), 0) + $4) OVER ordered AS running
  FROM vault_items WHERE user_id = $1 AND revision > $2
  WINDOW ordered AS (ORDER BY revision ROWS UNBOUNDED PRECEDING)
  ORDER BY revision ASC LIMIT $3
)
SELECT items.item_id, items.kind, items.version, items.revision, items.deleted, items.data, items.updated_at
FROM ranked LEFT JOIN vault_items items
  ON items.user_id = $1 AND items.revision = ranked.revision AND ranked.position <= $5 AND (ranked.position = 1 OR ranked.running <= $6)
ORDER BY ranked.revision ASC`;

const WRITE_ITEMS = `INSERT INTO vault_items (user_id, item_id, kind, version, revision, deleted, data, updated_at)
  SELECT $1, item_id, kind, version, revision, deleted, data, now()
  FROM unnest($2::text[], $3::text[], $4::integer[], $5::bigint[], $6::boolean[], $7::text[])
    AS written (item_id, kind, version, revision, deleted, data)
  ON CONFLICT (user_id, item_id) DO UPDATE SET kind = EXCLUDED.kind, version = EXCLUDED.version,
    revision = EXCLUDED.revision, deleted = EXCLUDED.deleted, data = EXCLUDED.data, updated_at = now()
    WHERE vault_items.user_id = $1
  RETURNING ${ITEM_COLUMNS}`;

function envelopeOf(row: Row): Envelope {
  return {
    id: String(row.item_id),
    kind: row.kind as Kind,
    version: Number(row.version),
    revision: Number(row.revision),
    deleted: Boolean(row.deleted),
    data: String(row.data ?? ""),
    updatedAt: iso(row.updated_at),
  };
}

function keyOf(row: Row | undefined): KeyRecord | null {
  return row ? { keyVersion: Number(row.key_version), wrappedKey: String(row.wrapped_key) } : null;
}

const RECLAIM_UNVERIFIED = `DELETE FROM "user" WHERE "email" = $1 AND NOT "emailVerified" AND "createdAt" <= $2
  AND NOT EXISTS (SELECT 1 FROM vault_keys WHERE vault_keys.user_id = "user"."id") RETURNING "id"`;

const PRUNE_AUDIT = `DELETE FROM vault_audit_events WHERE user_id = $1 AND id <= (
  SELECT id FROM vault_audit_events WHERE user_id = $1 ORDER BY id DESC OFFSET $2 LIMIT 1
)`;

async function audit(client: SqlClient | SqlPool, userId: string, event: AuditEvent, itemCount: number): Promise<void> {
  await client.query("INSERT INTO vault_audit_events (user_id, event, item_count) VALUES ($1, $2, $3)", [userId, event, itemCount]);
  await client.query(PRUNE_AUDIT, [userId, MAX_AUDIT_EVENTS]);
}

const COUNT_SIGN_IN = `INSERT INTO vault_sign_in_attempts AS counted (account_hash, attempts, window_started_at) VALUES ($1, 1, $2)
  ON CONFLICT (account_hash) DO UPDATE SET
    attempts = CASE WHEN counted.window_started_at <= $3 THEN 1 ELSE counted.attempts + 1 END,
    window_started_at = CASE WHEN counted.window_started_at <= $3 THEN EXCLUDED.window_started_at ELSE counted.window_started_at END
  RETURNING attempts, window_started_at`;

const KNOWN_ADDRESS = `SELECT 1 FROM vault_known_addresses known JOIN "user" ON "user"."id" = known.user_id
  WHERE "user"."email" = $1 AND known.address = $2`;

const REMEMBER_ADDRESS = `INSERT INTO vault_known_addresses (user_id, address, signed_in_at) VALUES ($1, $2, $3)
  ON CONFLICT (user_id, address) DO UPDATE SET signed_in_at = greatest(vault_known_addresses.signed_in_at, EXCLUDED.signed_in_at)`;

const FORGET_OLD_ADDRESSES = `DELETE FROM vault_known_addresses WHERE user_id = $1 AND (signed_in_at, address) <= (
  SELECT signed_in_at, address FROM vault_known_addresses WHERE user_id = $1 ORDER BY signed_in_at DESC, address DESC OFFSET $2 LIMIT 1
)`;

export class PostgresRepository implements VaultRepository {
  pool: SqlPool;

  constructor(pool: SqlPool) {
    this.pool = pool;
  }

  async kdfForEmail(email: string): Promise<string | null> {
    const result = await this.pool.query<{ kdf: string }>('SELECT "kdf" FROM "user" WHERE "email" = $1', [email]);
    return result.rows[0]?.kdf ?? null;
  }

  async reclaimUnverified(email: string, olderThan: Date): Promise<boolean> {
    return transaction(this.pool, async (client) => {
      const result = await client.query(RECLAIM_UNVERIFIED, [email, olderThan]);
      if (result.rows.length === 0) return false;
      await client.query('DELETE FROM "verification" WHERE "identifier" = $1', [email]);
      return true;
    });
  }

  async getKey(userId: string): Promise<KeyRecord | null> {
    const result = await this.pool.query("SELECT key_version, wrapped_key FROM vault_keys WHERE user_id = $1", [userId]);
    return keyOf(result.rows[0]);
  }

  async createKey(userId: string, wrappedKey: string): Promise<KeyWrite> {
    return transaction(this.pool, async (client) => {
      const inserted = await client.query(
        "INSERT INTO vault_keys (user_id, key_version, wrapped_key) VALUES ($1, 1, $2) ON CONFLICT (user_id) DO NOTHING RETURNING key_version",
        [userId, wrappedKey],
      );
      if (inserted.rows.length === 0) {
        const winner = await client.query("SELECT key_version, wrapped_key FROM vault_keys WHERE user_id = $1", [userId]);
        return { ok: false, current: keyOf(winner.rows[0]) };
      }
      await audit(client, userId, "key.created", 0);
      return { ok: true, keyVersion: 1 };
    });
  }

  async listItems(userId: string, since: number, limit: number, budget = MAX_RESPONSE_BYTES): Promise<Page> {
    const result = await this.pool.query(BUDGETED_PAGE, [userId, since, limit + 1, ENVELOPE_OVERHEAD_BYTES, limit, budget]);
    const items = result.rows.filter((row) => row.item_id !== null && row.item_id !== undefined).map(envelopeOf);
    return { items, nextRevision: items.length ? items[items.length - 1].revision : since, hasMore: result.rows.length > items.length };
  }

  async applyChanges(userId: string, changes: Change[]): Promise<Applied> {
    checkChanges(changes);
    return transaction(this.pool, async (client): Promise<Applied> => {
      await client.query("INSERT INTO vault_cursors (user_id) VALUES ($1) ON CONFLICT (user_id) DO NOTHING", [userId]);
      const cursor = await client.query("SELECT revision FROM vault_cursors WHERE user_id = $1 FOR UPDATE", [userId]);
      const revision = Number(cursor.rows[0]?.revision ?? 0);
      const found = await client.query(
        `SELECT ${ITEM_COLUMNS} FROM vault_items WHERE user_id = $1 AND item_id = ANY($2::text[]) FOR UPDATE`,
        [userId, changes.map((change) => change.id)],
      );
      const existing = new Map(found.rows.map((row) => [String(row.item_id), envelopeOf(row)]));
      const { conflicts, missing } = judge(changes, existing);
      if (conflicts.length || missing.length) return conflicted(conflicts, missing);
      const usage = await client.query<{ live: string | number; bytes: string | number }>(
        "SELECT count(*) FILTER (WHERE NOT deleted) AS live, coalesce(sum(octet_length(data)), 0) AS bytes FROM vault_items WHERE user_id = $1",
        [userId],
      );
      const before = { live: Number(usage.rows[0]?.live ?? 0), bytes: Number(usage.rows[0]?.bytes ?? 0) };
      if (overQuota(before, changes, existing)) return { ok: false, reason: "quota" };
      const written = await client.query(WRITE_ITEMS, [
        userId,
        changes.map((change) => change.id),
        changes.map((change) => storedKind(change, existing.get(change.id))),
        changes.map((change) => change.expectedVersion + 1),
        changes.map((_, index) => revision + index + 1),
        changes.map((change) => change.deleted),
        changes.map((change) => change.data),
      ]);
      const applied = written.rows.map(envelopeOf).sort((a, b) => a.revision - b.revision);
      await client.query("UPDATE vault_cursors SET revision = $2 WHERE user_id = $1", [userId, revision + changes.length]);
      await audit(client, userId, "items.synced", applied.length);
      return { ok: true, applied };
    });
  }

  async audit(userId: string, event: AuditEvent, itemCount: number): Promise<void> {
    await audit(this.pool, userId, event, itemCount);
  }

  async countSignIn(accountHash: string, now: number): Promise<SignInCount> {
    const expired = new Date(now - ACCOUNT_SIGN_IN_WINDOW_MS);
    const result = await this.pool.query(COUNT_SIGN_IN, [accountHash, new Date(now), expired]);
    const count = { attempts: Number(result.rows[0].attempts), windowStartedAt: Date.parse(iso(result.rows[0].window_started_at)) };
    if (count.attempts === 1) await this.pool.query("DELETE FROM vault_sign_in_attempts WHERE window_started_at <= $1", [expired]);
    return count;
  }

  async knowsAddress(email: string, address: string): Promise<boolean> {
    const result = await this.pool.query(KNOWN_ADDRESS, [email, address]);
    return result.rows.length > 0;
  }

  async rememberSignIn(userId: string, accountHash: string, address: string | null, now: number): Promise<void> {
    await this.pool.query("DELETE FROM vault_sign_in_attempts WHERE account_hash = $1", [accountHash]);
    if (!address) return;
    await this.pool.query(REMEMBER_ADDRESS, [userId, address, new Date(now)]);
    await this.pool.query(FORGET_OLD_ADDRESSES, [userId, MAX_KNOWN_ADDRESSES]);
  }
}
