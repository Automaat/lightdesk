CREATE TABLE IF NOT EXISTS profile (
  one boolean PRIMARY KEY DEFAULT true CHECK (one),
  account_id text NOT NULL
);
CREATE TABLE IF NOT EXISTS post_topics (
  owner boolean NOT NULL DEFAULT true REFERENCES profile(one) ON DELETE CASCADE,
  media_id text PRIMARY KEY,
  topic text NOT NULL CHECK (char_length(topic) BETWEEN 1 AND 80)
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
CREATE TABLE IF NOT EXISTS provider_calls (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  owner boolean NOT NULL DEFAULT true REFERENCES instagram(one) ON DELETE CASCADE,
  started timestamptz NOT NULL DEFAULT now(),
  estimate_gr integer CHECK(estimate_gr >= 0),
  succeeded boolean
);
CREATE INDEX IF NOT EXISTS provider_started ON provider_calls(started);
CREATE TABLE IF NOT EXISTS agent_reads (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  owner boolean NOT NULL DEFAULT true REFERENCES instagram(one) ON DELETE CASCADE,
  recorded_at timestamptz NOT NULL DEFAULT now(),
  tool text NOT NULL CHECK (tool IN ('insights','search_library','weekly_plan')),
  result_count integer CHECK (result_count BETWEEN 0 AND 20)
);
DO $$ BEGIN
  IF NOT EXISTS(SELECT 1 FROM pg_constraint WHERE conrelid='agent_reads'::regclass AND conname='agent_reads_tools_v5') THEN
    ALTER TABLE agent_reads DROP CONSTRAINT IF EXISTS agent_reads_tools_v4;
    ALTER TABLE agent_reads DROP CONSTRAINT IF EXISTS agent_reads_tools_v3;
    ALTER TABLE agent_reads DROP CONSTRAINT IF EXISTS agent_reads_tools_v2;
    ALTER TABLE agent_reads DROP CONSTRAINT IF EXISTS agent_reads_tool_check;
    ALTER TABLE agent_reads DROP CONSTRAINT IF EXISTS agent_reads_tools;
    ALTER TABLE agent_reads ADD CONSTRAINT agent_reads_tools_v5 CHECK(tool IN ('insights','search_library','weekly_plan','growth','cross_platform_insights','youtube_history','instagram_history','editorial_strategy'));
  END IF;
END $$;
CREATE TABLE IF NOT EXISTS youtube (
  owner boolean PRIMARY KEY REFERENCES instagram(one) ON DELETE CASCADE DEFAULT true,
  pending text,
  channel text UNIQUE,
  title text,
  credential bytea,
  agents boolean NOT NULL DEFAULT false,
  verified timestamptz NOT NULL DEFAULT now(),
  next_run timestamptz,
  problem text,
  fetched timestamptz,
  report text,
  CHECK ((channel IS NULL) = (credential IS NULL))
);
ALTER TABLE youtube ADD COLUMN IF NOT EXISTS connected_at timestamptz;
UPDATE youtube SET connected_at=verified WHERE channel IS NOT NULL AND connected_at IS NULL;
CREATE TABLE IF NOT EXISTS youtube_history (
  channel text PRIMARY KEY REFERENCES youtube(channel) ON DELETE CASCADE,
  binding text NOT NULL DEFAULT gen_random_uuid()::text,
  next_run timestamptz NOT NULL DEFAULT now(),
  problem text,
  failures integer NOT NULL DEFAULT 0,
  started date,
  started_at timestamptz,
  scan bigint NOT NULL DEFAULT 1,
  completed_scan bigint NOT NULL DEFAULT 0,
  gaps integer NOT NULL DEFAULT 0,
  page_token text,
  pages integer NOT NULL DEFAULT 0,
  expected integer,
  scanned_at timestamptz,
  page_due timestamptz NOT NULL DEFAULT now(),
  page_failures integer NOT NULL DEFAULT 0,
  page_updated timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS youtube_uploads (
  channel text NOT NULL REFERENCES youtube_history(channel) ON DELETE CASCADE,
  video text PRIMARY KEY,
  ref text UNIQUE NOT NULL DEFAULT gen_random_uuid()::text,
  scan bigint NOT NULL,
  seen timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS youtube_history_jobs (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  channel text NOT NULL REFERENCES youtube_history(channel) ON DELETE CASCADE,
  section text NOT NULL,
  video text REFERENCES youtube_uploads(video) ON DELETE CASCADE,
  year integer,
  due timestamptz NOT NULL DEFAULT now(),
  failures integer NOT NULL DEFAULT 0,
  problem text,
  fetched timestamptz,
  first_day date,
  last_day date,
  first_returned text,
  last_returned text,
  gaps integer NOT NULL DEFAULT 0,
  items text[],
  UNIQUE NULLS NOT DISTINCT(channel,section,year,video)
);
CREATE INDEX IF NOT EXISTS youtube_due ON youtube_history_jobs(section,due,id);
CREATE INDEX IF NOT EXISTS youtube_subject ON youtube_history_jobs(video);
CREATE TABLE IF NOT EXISTS youtube_links (
  owner boolean NOT NULL DEFAULT true REFERENCES profile(one) ON DELETE CASCADE,
  channel text NOT NULL REFERENCES youtube(channel) ON DELETE CASCADE,
  video text PRIMARY KEY,
  media_id text UNIQUE NOT NULL,
  verified timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE youtube ADD COLUMN IF NOT EXISTS match_epoch text NOT NULL DEFAULT gen_random_uuid()::text;
ALTER TABLE youtube ADD COLUMN IF NOT EXISTS match_version bigint NOT NULL DEFAULT 0;
CREATE TABLE IF NOT EXISTS youtube_rejections (
  owner boolean NOT NULL DEFAULT true REFERENCES profile(one) ON DELETE CASCADE,
  channel text NOT NULL REFERENCES youtube(channel) ON DELETE CASCADE,
  video text NOT NULL,
  media_id text NOT NULL,
  verified timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY(video,media_id)
);
CREATE TABLE IF NOT EXISTS growth_feed (
  owner boolean PRIMARY KEY REFERENCES instagram(one) ON DELETE CASCADE DEFAULT true,
  trends text,
  researched date,
  traffic text,
  refreshed timestamptz,
  failed boolean NOT NULL DEFAULT false
);
CREATE TABLE IF NOT EXISTS account_history (
  observed_at timestamptz PRIMARY KEY,
  followers bigint
);
CREATE TABLE IF NOT EXISTS daily_reach (
  period_end timestamptz PRIMARY KEY,
  reach bigint NOT NULL
);

ALTER TABLE instagram ADD COLUMN IF NOT EXISTS extended_insights boolean NOT NULL DEFAULT false;
ALTER TABLE account_history
  ADD COLUMN IF NOT EXISTS countries jsonb,
  ADD COLUMN IF NOT EXISTS cities jsonb;
ALTER TABLE snapshots
  ADD COLUMN IF NOT EXISTS views bigint,
  ADD COLUMN IF NOT EXISTS likes bigint,
  ADD COLUMN IF NOT EXISTS comments bigint,
  ADD COLUMN IF NOT EXISTS avg_watch_ms bigint,
  ADD COLUMN IF NOT EXISTS skip_pct double precision CHECK (skip_pct BETWEEN 0 AND 100),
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

CREATE TABLE IF NOT EXISTS archive_sync (
  library text NOT NULL,
  trip bigint NOT NULL,
  refreshed timestamptz,
  offline boolean NOT NULL DEFAULT true,
  PRIMARY KEY(library,trip)
);
CREATE TABLE IF NOT EXISTS archive_assets (
  library text NOT NULL,
  trip bigint NOT NULL,
  asset bigint NOT NULL,
  revision text NOT NULL,
  kind text NOT NULL,
  captured bigint,
  duration_ms bigint NOT NULL,
  event_id bigint,
  labels text[] NOT NULL,
  edits text[] NOT NULL,
  preview bytea,
  present boolean NOT NULL DEFAULT true,
  rights text NOT NULL DEFAULT 'unknown' CHECK (rights IN ('unknown','allowed','blocked')),
  changed boolean NOT NULL DEFAULT false,
  PRIMARY KEY(library,asset),
  FOREIGN KEY(library,trip) REFERENCES archive_sync ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS archive_trip ON archive_assets(library,trip);
CREATE TABLE IF NOT EXISTS archive_links (
  library text NOT NULL,
  asset bigint NOT NULL,
  revision text NOT NULL,
  kind text NOT NULL CHECK(kind IN ('publication','portfolio')),
  target text NOT NULL,
  state text NOT NULL CHECK(state IN ('suggested','confirmed','rejected')),
  PRIMARY KEY(library,asset,revision,kind,target),
  FOREIGN KEY(library,asset) REFERENCES archive_assets ON DELETE CASCADE
);

ALTER TABLE archive_assets
  ADD COLUMN IF NOT EXISTS disposition text NOT NULL DEFAULT 'normal'
    CHECK (disposition IN ('normal','pinned','hidden')),
  ADD COLUMN IF NOT EXISTS topic text NOT NULL DEFAULT '',
  ADD COLUMN IF NOT EXISTS place text NOT NULL DEFAULT '',
  ADD COLUMN IF NOT EXISTS occasion text NOT NULL DEFAULT '',
  ADD COLUMN IF NOT EXISTS curation_version integer NOT NULL DEFAULT 0;

ALTER TABLE archive_assets ADD COLUMN IF NOT EXISTS rights_version bigint NOT NULL DEFAULT 0;
CREATE SEQUENCE IF NOT EXISTS plan_versions;
CREATE TABLE IF NOT EXISTS weekly_plans (
  library text NOT NULL,
  monday date NOT NULL,
  trips bigint[] NOT NULL,
  version bigint NOT NULL DEFAULT nextval('plan_versions'),
  draft text NOT NULL,
  approval text,
  PRIMARY KEY (library, monday)
);

CREATE OR REPLACE VIEW editorial_slots AS
  SELECT library,monday+(s->>'day')::int AS day,s->'proposal'->>'time' AS slot
  FROM weekly_plans CROSS JOIN LATERAL jsonb_array_elements(draft::jsonb->'slots') s
  WHERE s->'proposal'->>'time' IS NOT NULL;

CREATE TABLE IF NOT EXISTS creative_versions (
  library text NOT NULL,
  monday date NOT NULL,
  day smallint NOT NULL,
  plan_version text NOT NULL,
  trips bigint[] NOT NULL,
  job text NOT NULL UNIQUE,
  version text PRIMARY KEY,
  request text NOT NULL,
  chosen boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (library,monday) REFERENCES weekly_plans ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS creative_week ON creative_versions(library,monday,plan_version);
CREATE UNIQUE INDEX IF NOT EXISTS creative_pick ON creative_versions(library,monday,day) WHERE chosen;
CREATE TABLE IF NOT EXISTS creative_files (
  version text REFERENCES creative_versions ON DELETE CASCADE,
  name text NOT NULL,
  bytes bytea NOT NULL,
  PRIMARY KEY(version,name)
);

CREATE SEQUENCE IF NOT EXISTS copy_versions;
CREATE TABLE IF NOT EXISTS editorial_copy (
  library text NOT NULL,
  monday date NOT NULL,
  day smallint NOT NULL,
  language text NOT NULL CHECK(language IN ('pl','en')),
  trips bigint[] NOT NULL,
  plan_version text NOT NULL,
  binding text NOT NULL,
  version bigint NOT NULL DEFAULT nextval('copy_versions'),
  content text NOT NULL,
  approved boolean NOT NULL,
  PRIMARY KEY(library,binding),
  FOREIGN KEY(library,monday) REFERENCES weekly_plans ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS copy_style ON editorial_copy(library,language,version DESC) WHERE approved;

CREATE SEQUENCE IF NOT EXISTS review_versions;
CREATE TABLE IF NOT EXISTS post_reviews (
  library text NOT NULL,
  monday date NOT NULL,
  day smallint NOT NULL CHECK(day BETWEEN 0 AND 6),
  trips bigint[] NOT NULL,
  version bigint NOT NULL DEFAULT nextval('review_versions'),
  decision text NOT NULL CHECK(decision IN ('approve','defer','reject','reset')),
  slot_time text,
  proof text NOT NULL,
  PRIMARY KEY(library,monday,day),
  FOREIGN KEY(library,monday) REFERENCES weekly_plans ON DELETE CASCADE,
  CHECK((decision='approve') = (slot_time IS NOT NULL))
);

CREATE TABLE IF NOT EXISTS channel_exports (
    library text NOT NULL,
    monday date NOT NULL,
    day smallint NOT NULL,
    channel text NOT NULL CHECK(channel IN ('youtube','tiktok','pinterest','newsletter')),
    revision bigint NOT NULL DEFAULT 1,
    receipt text NOT NULL,
    exported_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (library,monday,day,channel),
    FOREIGN KEY (library,monday,day) REFERENCES post_reviews ON DELETE CASCADE
);

ALTER TABLE instagram ADD COLUMN IF NOT EXISTS publishing_paused boolean NOT NULL DEFAULT false;
CREATE TABLE IF NOT EXISTS publication_jobs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    library text NOT NULL,
    monday date NOT NULL,
    day smallint NOT NULL CHECK(day BETWEEN 0 AND 6),
    trips bigint[] NOT NULL,
    approval text NOT NULL,
    live boolean NOT NULL DEFAULT false,
    local_time text NOT NULL,
    due timestamptz NOT NULL,
    next_run timestamptz NOT NULL,
    phase text NOT NULL DEFAULT 'queued' CHECK(phase IN
      ('queued','processing','sending','published','uncertain','simulated','blocked','cancelled')),
    attempts integer NOT NULL DEFAULT 0,
    container text,
    media text,
    problem text,
    UNIQUE(approval,live),
    FOREIGN KEY(library,monday) REFERENCES weekly_plans ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS publication_due ON publication_jobs(library,next_run)
    WHERE phase IN ('queued','processing','sending');
CREATE UNIQUE INDEX IF NOT EXISTS publication_slot ON publication_jobs(library,monday,day)
    WHERE live AND phase IN ('queued','processing','sending','published','uncertain');

ALTER TABLE publication_jobs ADD COLUMN IF NOT EXISTS account text;
CREATE TABLE IF NOT EXISTS manual_posts (
    owner boolean NOT NULL DEFAULT true REFERENCES profile ON DELETE CASCADE,
    account text NOT NULL,
    library text NOT NULL,
    monday date NOT NULL,
    day smallint NOT NULL,
    trips bigint[] NOT NULL,
    approval text NOT NULL UNIQUE,
    receipt text NOT NULL DEFAULT gen_random_uuid()::text,
    format text NOT NULL,
    exported_at timestamptz NOT NULL DEFAULT now(),
    media text UNIQUE,
    published_at timestamptz,
    CHECK ((media IS NULL) = (published_at IS NULL)),
    PRIMARY KEY(library,monday,day),
    FOREIGN KEY(library,monday) REFERENCES weekly_plans ON DELETE CASCADE
);

CREATE OR REPLACE VIEW confirmed_posts AS
    SELECT d.* FROM (
        SELECT library,monday,day,trips,account,media,published_at FROM manual_posts WHERE media IS NOT NULL
        UNION ALL
        SELECT j.library,j.monday,j.day,j.trips,j.account,j.media,s.published_at
        FROM publication_jobs j CROSS JOIN LATERAL (
            SELECT published_at FROM snapshots WHERE media_id=j.media AND observed_at<=now()
            ORDER BY observed_at DESC LIMIT 1
        ) s WHERE j.live AND j.phase='published'
    ) d JOIN profile p ON p.account_id=d.account JOIN instagram i USING(one)
    WHERE NOT i.disabled AND p.account_id<>'100' AND d.published_at<=now();

CREATE TABLE IF NOT EXISTS youtube_observations (
    video text REFERENCES youtube_links(video) ON DELETE CASCADE,
    observed_at timestamptz NOT NULL,
    published_at timestamptz NOT NULL,
    views bigint,
    PRIMARY KEY(video,observed_at)
);

CREATE TABLE IF NOT EXISTS experiments (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    owner boolean NOT NULL DEFAULT true REFERENCES profile(one) ON DELETE CASCADE,
    version bigint NOT NULL DEFAULT 1,
    created timestamptz NOT NULL DEFAULT now(),
    updated timestamptz NOT NULL DEFAULT now(),
    design text NOT NULL,
    cohorts text NOT NULL
);

ALTER TABLE instagram
  ADD COLUMN IF NOT EXISTS inbox_binding text,
  ADD COLUMN IF NOT EXISTS inbox_since timestamptz,
  ADD COLUMN IF NOT EXISTS inbox_days integer NOT NULL DEFAULT 30;

CREATE TABLE IF NOT EXISTS inbox_receipts (
    event bytea PRIMARY KEY,
    owner boolean NOT NULL DEFAULT true REFERENCES profile(one) ON DELETE CASCADE,
    received timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS inbox_items (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    owner boolean NOT NULL DEFAULT true REFERENCES profile(one) ON DELETE CASCADE,
    event bytea UNIQUE NOT NULL,
    thread text NOT NULL,
    happened timestamptz NOT NULL,
    channel text NOT NULL,
    actor text NOT NULL,
    media text,
    body text NOT NULL,
    category text NOT NULL,
    deadline boolean NOT NULL,
    done boolean NOT NULL DEFAULT false
);
CREATE INDEX IF NOT EXISTS inbox_thread ON inbox_items(thread,id DESC);
CREATE INDEX IF NOT EXISTS inbox_age ON inbox_items(happened);

CREATE TABLE IF NOT EXISTS portfolio_destinations (
    owner boolean NOT NULL DEFAULT true REFERENCES instagram(one) ON DELETE CASCADE,
    key text PRIMARY KEY,
    kind text NOT NULL CHECK(kind IN ('gallery','product','contact')),
    url text NOT NULL
);
CREATE TABLE IF NOT EXISTS portfolio_campaigns (
    tag text PRIMARY KEY,
    slug text NOT NULL UNIQUE,
    destination text NOT NULL REFERENCES portfolio_destinations(key) ON DELETE CASCADE,
    post text,
    created timestamptz NOT NULL DEFAULT now(),
    minutes integer CHECK (minutes > 0),
    cost_gr bigint NOT NULL CHECK (cost_gr >= 0),
    version bigint NOT NULL DEFAULT 1
);
ALTER TABLE portfolio_campaigns ADD COLUMN IF NOT EXISTS affiliate boolean NOT NULL DEFAULT false;
CREATE TABLE IF NOT EXISTS interest_offers (
    tag text PRIMARY KEY REFERENCES portfolio_campaigns(tag) ON DELETE CASCADE,
    kind text NOT NULL CHECK (kind IN ('workshop','sailing','commission','presets','book','affiliate')),
    target integer NOT NULL CHECK (target BETWEEN 1 AND 100000),
    fulfilment_minutes integer NOT NULL CHECK (fulfilment_minutes BETWEEN 1 AND 1000000),
    validated_at timestamptz
);
CREATE TABLE IF NOT EXISTS portfolio_events (
    owner boolean NOT NULL DEFAULT true REFERENCES instagram(one) ON DELETE CASCADE,
    event_id text PRIMARY KEY,
    day date NOT NULL,
    kind text NOT NULL CHECK(kind IN ('enquiry','signup','order')),
    qualified boolean,
    revenue_gr bigint,
    cost_gr bigint,
    tag text REFERENCES portfolio_campaigns(tag) ON DELETE CASCADE,
    fingerprint bytea NOT NULL,
    seq bigint GENERATED ALWAYS AS IDENTITY
);
CREATE INDEX IF NOT EXISTS portfolio_dates ON portfolio_events(day DESC, seq DESC);
CREATE INDEX IF NOT EXISTS portfolio_tags ON portfolio_events(tag);

CREATE TABLE IF NOT EXISTS partners (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    owner boolean NOT NULL DEFAULT true REFERENCES instagram(one) ON DELETE CASCADE,
    enquiry text UNIQUE REFERENCES portfolio_events(event_id) ON DELETE SET NULL,
    organization text NOT NULL,
    fit text NOT NULL,
    offer text NOT NULL,
    rights text NOT NULL,
    stage text NOT NULL CHECK (stage IN ('qualified','proposal','negotiation','won','lost')),
    follow_up date,
    deadline date,
    version bigint NOT NULL DEFAULT 1,
    last_approval timestamptz
);
CREATE TABLE IF NOT EXISTS edition_masters (
    library text NOT NULL,
    trip bigint NOT NULL,
    asset bigint NOT NULL,
    revision text NOT NULL,
    width_px integer NOT NULL,
    height_px integer NOT NULL,
    preview bytea NOT NULL,
    PRIMARY KEY (library,trip,asset,revision),
    FOREIGN KEY (library,trip) REFERENCES archive_sync ON DELETE CASCADE,
    FOREIGN KEY (library,asset) REFERENCES archive_assets ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS editions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    library text NOT NULL,
    trip bigint NOT NULL,
    asset bigint NOT NULL,
    revision text NOT NULL,
    destination text NOT NULL REFERENCES portfolio_destinations(key) ON DELETE CASCADE,
    design text NOT NULL,
    print_size text,
    version bigint NOT NULL DEFAULT 1,
    approved_at timestamptz,
    approved_rights bigint,
    available boolean NOT NULL DEFAULT false,
    sold integer NOT NULL DEFAULT 0 CHECK (sold >= 0),
    FOREIGN KEY (library,trip,asset,revision) REFERENCES edition_masters ON DELETE CASCADE,
    UNIQUE (library,revision,print_size)
);

CREATE OR REPLACE VIEW edition_sources AS
    SELECT a.library,a.trip,a.asset,a.revision,a.rights_version,d.key AS destination,
           d.kind AS page_kind,d.url
    FROM archive_assets a JOIN archive_sync s USING(library,trip)
    JOIN archive_links l USING(library,asset,revision)
    JOIN portfolio_destinations d ON d.key=l.target
    WHERE a.kind='lightroom' AND a.present AND a.rights='allowed'
        AND NOT s.offline AND l.kind='portfolio' AND l.state='confirmed';

CREATE TABLE IF NOT EXISTS content_drafts (
    owner boolean NOT NULL DEFAULT true REFERENCES instagram(one) ON DELETE CASCADE,
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    revision bigint NOT NULL DEFAULT 1,
    day date NOT NULL,
    slot text NOT NULL,
    kind text NOT NULL CHECK(kind IN ('image','reel','carousel','story')),
    title text NOT NULL,
    caption text NOT NULL,
    source text,
    stage text NOT NULL CHECK(stage IN ('draft','ready','done')),
    cover bytea,
    UNIQUE (day, slot)
);
CREATE TABLE IF NOT EXISTS content_covers (
    owner boolean NOT NULL DEFAULT true REFERENCES instagram(one) ON DELETE CASCADE,
    media_id text PRIMARY KEY,
    fetched timestamptz NOT NULL DEFAULT now(),
    preview bytea NOT NULL
);

CREATE TABLE IF NOT EXISTS reel_projects (
    draft bigint PRIMARY KEY REFERENCES content_drafts(id) ON DELETE CASCADE,
    library text NOT NULL,
    trip bigint NOT NULL,
    project bigint NOT NULL,
    FOREIGN KEY (library,trip) REFERENCES archive_sync ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS reel_cuts (
    draft bigint NOT NULL REFERENCES content_drafts(id) ON DELETE CASCADE,
    draft_revision bigint NOT NULL,
    library text NOT NULL,
    trip bigint NOT NULL,
    project bigint NOT NULL,
    source text NOT NULL,
    studio_revision bigint NOT NULL,
    plan_id text NOT NULL,
    job text NOT NULL,
    template text NOT NULL,
    hook text NOT NULL,
    typography text,
    audio boolean NOT NULL,
    captions boolean NOT NULL,
    frames integer NOT NULL,
    accepted_at timestamptz,
    rendered_id text,
    PRIMARY KEY (draft, library, project, plan_id),
    FOREIGN KEY (library,trip) REFERENCES archive_sync ON DELETE CASCADE
);
CREATE UNIQUE INDEX IF NOT EXISTS reel_choice ON reel_cuts(draft) WHERE accepted_at IS NOT NULL;

CREATE OR REPLACE VIEW accepted_reels AS
  SELECT c.*, d.title, d.day,
    encode(sha256(convert_to(jsonb_build_array(p.account_id,c)::text,'UTF8')), 'hex') AS choice
  FROM reel_cuts c
  JOIN content_drafts d ON d.id=c.draft AND d.revision=c.draft_revision AND d.kind='reel'
  JOIN archive_sync a USING(library,trip)
  CROSS JOIN profile p
  WHERE c.accepted_at IS NOT NULL AND c.rendered_id IS NOT NULL AND NOT a.offline;

CREATE TABLE IF NOT EXISTS reel_publications (
    owner boolean NOT NULL DEFAULT true REFERENCES profile(one) ON DELETE CASCADE,
    media_id text PRIMARY KEY,
    version bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    choice text NOT NULL,
    draft bigint NOT NULL REFERENCES content_drafts(id) ON DELETE CASCADE,
    draft_revision bigint NOT NULL,
    library text NOT NULL,
    trip bigint NOT NULL,
    project bigint NOT NULL,
    studio_revision bigint NOT NULL,
    plan_id text NOT NULL,
    rendered_id text NOT NULL,
    accepted_at timestamptz NOT NULL,
    template text NOT NULL,
    hook text NOT NULL,
    typography text,
    frames integer NOT NULL CHECK(frames > 0),
    FOREIGN KEY (library,trip) REFERENCES archive_sync ON DELETE CASCADE
);
