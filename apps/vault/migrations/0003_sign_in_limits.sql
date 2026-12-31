CREATE TABLE vault_sign_in_attempts (
  account_hash text PRIMARY KEY,
  attempts integer NOT NULL CHECK (attempts >= 1),
  window_started_at timestamptz NOT NULL
);

CREATE INDEX vault_sign_in_attempts_window_idx ON vault_sign_in_attempts (window_started_at);

CREATE TABLE vault_known_addresses (
  user_id text NOT NULL REFERENCES "user" ("id") ON DELETE CASCADE,
  address text NOT NULL,
  signed_in_at timestamptz NOT NULL,
  PRIMARY KEY (user_id, address)
);

INSERT INTO vault_known_addresses (user_id, address, signed_in_at)
  SELECT "userId", "ipAddress", signed_in_at FROM (
    SELECT "userId", "ipAddress", max("createdAt") AS signed_in_at,
      row_number() OVER (PARTITION BY "userId" ORDER BY max("createdAt") DESC, "ipAddress" DESC) AS newest
    FROM "session" WHERE "ipAddress" <> '' GROUP BY "userId", "ipAddress"
  ) AS seen WHERE newest <= 20;
