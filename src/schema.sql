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
