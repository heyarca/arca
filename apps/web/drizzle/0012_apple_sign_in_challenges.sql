-- Apply before the nonce-required Apple sign-in route. No existing accounts or claims are changed.
CREATE TABLE IF NOT EXISTS apple_sign_in_challenges (
  device_id text PRIMARY KEY,
  nonce_hash text NOT NULL,
  expires_at timestamptz NOT NULL
);
CREATE INDEX IF NOT EXISTS apple_sign_in_challenges_expires_at_idx ON apple_sign_in_challenges (expires_at);
ALTER TABLE apple_sign_in_challenges ENABLE ROW LEVEL SECURITY;
