CREATE TABLE IF NOT EXISTS profile (
  one boolean PRIMARY KEY DEFAULT true CHECK (one),
  account_id text NOT NULL
);
CREATE TABLE IF NOT EXISTS snapshots (
  media_id text NOT NULL,
  observed_at timestamptz NOT NULL,
  published_at timestamptz NOT NULL,
  format text NOT NULL,
  title text NOT NULL,
  reach bigint,
  saves bigint,
  shares bigint,
  PRIMARY KEY (media_id, observed_at)
);

CREATE TABLE IF NOT EXISTS instagram (
  one boolean PRIMARY KEY DEFAULT true CHECK (one),
  disabled boolean NOT NULL DEFAULT false,
  credential bytea,
  issued_at timestamptz,
  expires_at timestamptz,
  scheduled boolean NOT NULL DEFAULT false,
  next_run timestamptz,
  last_success timestamptz,
  failures integer NOT NULL DEFAULT 0,
  problem text,
  retry_at timestamptz,
  older_cursor text,
  CHECK ((credential IS NULL) = (expires_at IS NULL))
);
INSERT INTO instagram DEFAULT VALUES ON CONFLICT DO NOTHING;
CREATE TABLE IF NOT EXISTS account_history (
  observed_at timestamptz PRIMARY KEY,
  followers bigint
);
CREATE TABLE IF NOT EXISTS daily_reach (
  period_end timestamptz PRIMARY KEY,
  reach bigint NOT NULL
);

ALTER TABLE snapshots
  ADD COLUMN IF NOT EXISTS follows bigint,
  ADD COLUMN IF NOT EXISTS watch_ms bigint,
  ADD COLUMN IF NOT EXISTS duration_s bigint,
  ADD COLUMN IF NOT EXISTS caption_chars bigint,
  ADD COLUMN IF NOT EXISTS boosted boolean,
  ADD COLUMN IF NOT EXISTS audience text,
  ADD COLUMN IF NOT EXISTS language text,
  ADD COLUMN IF NOT EXISTS subject text,
  ADD COLUMN IF NOT EXISTS hook text;
CREATE INDEX IF NOT EXISTS snapshots_published ON snapshots(published_at);
