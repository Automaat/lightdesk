# Lightdesk

[![CI](https://github.com/Automaat/lightdesk/actions/workflows/ci.yml/badge.svg)](https://github.com/Automaat/lightdesk/actions/workflows/ci.yml)

Lightdesk is a local Instagram analytics desk for photographers. Compare how often people save and share your work and choose a format to test next. Publication defaults to manual handoff and local simulation. Live scheduling requires separate server configuration and an explicit decision per post.

## Run locally

Install mise, Docker with Compose and OpenSSL. Run from a trusted checkout.

```sh
mise trust
mise install
mise run setup
mise run start
```

Open [the dashboard](http://127.0.0.1:8790/). The Polish interface shows a labeled synthetic example when the database is empty. Select a format bar to filter the table. Use **Importuj dane** to replace the demonstration with your own report. The demo never seeds the database.

The Rust service serves a static SvelteKit build on loopback. PostgreSQL 18 runs in the Compose project `lightdesk` with a persistent volume and local port 55439. Setup creates a random database password in `~/.config/lightdesk/db.env`. Keep that file for future starts. Stop the app with Ctrl+C and use the following command to stop the database while retaining its volume.

```sh
docker compose --env-file "$HOME/.config/lightdesk/db.env" stop
```

Only run on a trusted single-user machine. Other local processes can reach the interface. Do not expose it on a public interface. Keep credentials, account exports, media and database backups outside the checkout. Only commit synthetic examples.

## Private operations

Select **Stan usług** or **Wymaga uwagi** in the header. Check the last Meta measurement, next attempt, failed syncs, unavailable trips, publication queue, backup time and copy model usage. A missing backup or one older than seven days raises a reminder. Use **Plan tygodnia** for individual publication decisions. Verify uncertain sends on Instagram before trying again.

- `GET /api/health` checks the database within three seconds. A healthy response is HTTP 204. Database failure returns 503. During startup the service waits for an unavailable local database. A rejected login or migration error stops startup.
- `GET /api/operations` returns counts and timestamps. Queues and archive counts respect the configured trips. Failure reasons are fixed categories. The panel checks once a minute and when connectivity returns. A failed operation is never replayed by the panel.
- **Powiadamiaj w tej karcie** requests browser permission for generic status changes while the page is running. The preference ends when you reload. In-page warnings still work without permission. There is no background push or external delivery.
- To estimate text selection costs, optionally set `cost_per_call_gr` in the private `copy-provider.json` to an integer number of PLN groszy per attempted selection. Use zero for a known free model. Leave it out for unknown pricing. The last 30 days include failed attempts and calls without results. The estimate sums only priced attempts, excludes other providers and can differ from invoices. The usage table stores no prompt, reply or model credentials. Full account erasure clears it.

### Backup and recovery

Use a local Docker context and the default Compose container `lightdesk-db-1`. Run the following in a trusted checkout, replacing the example ID with the one printed by the first command. Installed binaries also accept `lightdesk backup` and `lightdesk restore ID`.

```sh
mise run backup
mise run restore 1700000000000000
```

- Backup streams a [custom PostgreSQL dump](https://www.postgresql.org/docs/18/app-pgdump.html) of the public schema into `~/.local/share/lightdesk/backups/<id>/`. The ID is UTC microseconds. The directory uses mode 700 and files use mode 600. Only completed directories are listed. The dashboard timestamp reflects creation. Restore checks the SHA-256 digest.
- Dumps contain private messages, renders and account state. They are **unencrypted**. Use encrypted storage, keep a separate protected copy off the Mac and rotate backups manually. Deleting history in the dashboard leaves existing backups intact. Save private configuration and Cinebase media separately. This release installs no scheduled backup job.
- Restore only trusted archives. A digest detects corruption, while a [PostgreSQL restore](https://www.postgresql.org/docs/18/app-pgrestore.html) can execute SQL from the dump. Restore always creates a new `lightdesk_restore_<timestamp>` database. It clears stored login credentials and incoming webhook bindings, disables sync, pauses publishing, cancels queued and processing jobs, and marks in-flight sends uncertain. Use only a recovery database from a successfully completed command.
- Check the recovered account, plan counts and uncertain jobs before cutover. Stop Lightdesk, MCP clients and any other database clients. From a separate maintenance connection to `postgres`, rename the existing `lightdesk` database to an unused rollback name, then rename the verified recovery database to `lightdesk`. Restart, check health, review pending work against Instagram and reconnect the account before enabling automation. To roll back, stop clients and reverse the renames. Keep the old database until verification is complete.
- CI runs a restore drill on synthetic data in disposable databases. To include it locally, set `LIGHTDESK_TEST_BACKUP_CONTAINER` to the local Compose container name for the test run. The drill checks queue quarantine, source preservation and corruption rejection.

### Optional Tailscale access

All listeners bind to loopback. Keep the Mac restricted to trusted local processes. Use [Tailscale Serve identity headers](https://tailscale.com/docs/features/tailscale-serve) only on the dedicated listener. Any local process on the Mac can supply headers directly. The authorized user has the full dashboard, including write actions.

| Port | Purpose | Allowed upstream |
| --- | --- | --- |
| 8790 | Local dashboard and health | Local browser only |
| 8791 | Optional signed Instagram inbox | Exact webhook path only |
| 8792 | Optional private dashboard | Tailscale Serve over HTTPS only |
| 8793 | Optional Instagram Login | Exact OAuth callback path only |

1. Restrict tailnet access to the intended user and device. Check existing Serve handlers first. Put the exact lowercase HTTPS host including any nonstandard port and the exact Tailscale user login in `~/.config/lightdesk/tailnet.json` with mode 600. Use the actual machine name and identity in place of these synthetic values.

```json
{"host":"desk.example.ts.net:8443","login":"photographer@example.invalid"}
```

2. Restart Lightdesk. On an unused port, configure a [private HTTPS reverse proxy](https://tailscale.com/docs/reference/tailscale-cli/serve) with `tailscale serve --bg --https=8443 http://127.0.0.1:8792`. Open the matching HTTPS URL on a signed-in device. The listener checks the forwarded host, protocol and login for every request. Writes also require the same origin and the Lightdesk header. Tagged clients without a login are denied. Never use Funnel for this service.
3. Disable only this handler with `tailscale serve --https=8443 off`. Remove the private config and restart to close port 8792. Keep account login on the Mac. The callback redirects to the Mac's local dashboard.

**Upgrade note** · If you previously forwarded Instagram Login to port 8790, move only its exact callback path to port 8793. The dashboard no longer accepts OAuth callbacks. Keep the existing public redirect URI unchanged.

## Import a snapshot

Download the [CSV template](examples/insights.csv) and replace every example row. An array of JSON objects with the same keys also works. This is a normalized interchange format, not a parser for arbitrary Instagram downloads. Keep identifiers as text in spreadsheets to avoid precision loss.

| Field | Meaning |
| --- | --- |
| `account_id`, `media_id` | Numeric strings from Instagram. The sample account ID 100 is reserved. |
| `published_at`, `observed_at` | Publication time and time of measurement, RFC 3339 with UTC offset. |
| `format` | `image`, `carousel`, `reel` or `video`. |
| `title` | A short, single-line label, up to 240 characters. |
| `reach`, `saves`, `shares` | Nonnegative counts. Leave unavailable fields blank in CSV or use null in JSON. |
| `views`, `likes`, `comments` | Optional counts. Comments include replies where reported. |
| `avg_watch_ms`, `skip_pct` | Optional Reel average watch time in milliseconds per initial play and percent of initial views skipped within three seconds (0–100). |
| `follows`, `watch_ms` | Optional follows attributed to the post and total watch time in milliseconds. |
| `duration_s`, `caption_chars` | Optional positive whole video seconds and nonnegative caption character count. |
| `boosted` | Optional `true` for promoted or `false` for organic. Empty means unknown. |
| `audience`, `language`, `subject`, `hook` | Optional labels up to 80 characters each. Use consistent spelling across weeks. |

Older templates still work. Optional fields belong to each observation. To annotate an existing observation, reimport its complete row including the original account ID, post ID, timestamp and metrics.

- A batch contains at most 2,000 observations and 4 MiB. Validation precedes the transaction. Duplicate media/time pairs in one batch are rejected.
- The first successful import binds the database to one account. Use the same ID for Meta sync. A repeat measurement replaces its row. Later observations preserve the original history.
- The report uses the latest observation of each of the 2,000 most recent posts. Sums include available values. The format score is the median of 1,000 × (saves + shares) / reach per post. Posts missing any of these values or with zero reach are excluded from the score.

## Growth and portfolio overview

Open **Przegląd → Co warto sprawdzić**. The report uses the last available UTC publication year. It excludes known promotions and reports how many have unknown promotion status. The follower change needs observations today and seven days earlier. Missing data stays null.

- The opening test splits Reels at the median early skip rate. It compares median reach after dropping the three highest-reach Reels with both measurements. Both groups need at least three remaining observations. This is a descriptive comparison of different posts, not an estimate of causal effects. The save concentration check needs at least six observations.
- Read `GET /api/growth` or call the read-only MCP tool `growth` with `{}`. The local feed holds the latest research batch and one aggregate traffic report. All text and source links are untrusted. No external page is fetched from a trend URL.
- A trusted researcher can replace the radar with `POST /api/trends` and `X-Lightdesk: 1`. Send an array of one to five objects with `untrusted_title` (90 characters), `untrusted_test` (220), `metric` (skip, reach, saves, shares or clicks), `source` (public HTTPS article without query or fragment) and `published` (publication or update date, YYYY-MM-DD, at most 90 days old). Use verified sources with a named test and distinguish market observations from personal results. Batches expire after 14 days. The local service does not browse the web independently.
- Add `"focus": "photography"` or `"focus": "travel"` to identify the editorial topic. For older inputs without a focus, specific Polish or English title words such as “fotografia”, “photo”, “podróże” or “travel” supply the first matching topic. Other items remain visible in Growth. Within one batch, repeated titles (ignoring case and differences in spacing) or article URLs (ignoring a trailing slash) reject the entire update. An invalid update leaves the last accepted batch intact. Resending a batch replaces it once, without appending duplicates or resetting article ages.
- Open **Przegląd → Radar trendów → Wczytaj ponownie** to reread the local batch after a researcher updates it. Both reports include the last accepted UTC date (`researched`) and `radar_status` (`empty`, `fresh`, `partial` for some expired articles, `stale` or `invalid`). Each read excludes articles older than 90 days and batches aged 14 days or more. No additional job runs. Follow **Zobacz rekomendacje → Przygotuj test** to edit a proposal for a linked profile.
- For optional first-party site analytics, place a JSON object in `~/.config/lightdesk/portfolio-reader.json` with owner-only permissions (0600). Set `origin` to an HTTPS origin without a trailing slash and `key` to a base64 PKCS#8 Ed25519 private key matching the site's public verification key. Keep it outside version control. The local server signs the exact URL ending in `/_metrics`, a newline and the Unix timestamp in seconds. It sends the timestamp in X-Lightdesk-Time and the base64 signature in X-Lightdesk-Signature. No redirects are followed.
- The response contains `as_of` (today in UTC) and unique `rows` for the latest 28 UTC days. Each row has `day`, `page` (home, trips, work, blog, contact or other), `ig` (0 or 1), `views` and `clicks` (email link activations). No visitor or message data is imported. The portfolio carries a complete campaign query to direct contact links, counting another page view. An email click does not confirm an enquiry. Recorded enquiries and orders include all sources.
- In **Portfolio**, create a separate link for each post using a destination on the measured origin. Use that link in the corresponding Story sticker or bio. Refresh traffic in **Przegląd**. A link shared in several places cannot distinguish those placements. No historical traffic is inferred.
- The optional `campaigns` object has a `partial` flag and up to 1,792 unique `rows` with `digest` (lowercase SHA-256 hex of the public utm_content token), `views` and `clicks`. These counts are subsets of the Instagram totals. Only local campaigns for the configured origin are cached. Missing or partial measurements remain explicit. Growth returns up to five matched campaigns ordered by orders, qualified enquiries, enquiries, email clicks and views, with a shortened post title. Campaign outcomes cover the same 28 UTC dates as the cached site report. All-time results remain separate.
- On receipt of a real enquiry, match the editable IG code in the subject to the campaign and select **Dodaj odebrane zapytanie**. Review the date and source before confirming. The code is a hint, carries no proof of identity and can be removed or copied. Leave the source unknown when ambiguous. Never import message content.
- Refreshes run on startup and every six hours when configured. Retry occurs after one hour on failure. `POST /api/traffic` with the local write header requests an immediate refresh. A failed refresh keeps the previous timestamped result. History erasure clears the feed. Remove the local reader file to stop future site imports.

## Instagram history analysis

Open **Przegląd**. The totals above the filters cover the latest 2,000 posts in the dashboard report. The ranking starts with the most recent UTC publication year, even when the last post is older than a year. Choose **Cała historia** for all years. Filter by format and compare topics, openings (**Otwarcia**), duration (**Długości filmów**), months, formats or caption lengths. Click a group to inspect the posts behind its median.

- The ranking uses the latest observation of every available publication. Coverage counts known fields across the filtered population. **Bez danych** includes posts without that field. A title alone suggests hypotheses only. Imported hooks, topics and durations stay unknown until provided. Duration groups use 1–15, 16–30 and 31+ seconds. Three-second skips and average time per initial play describe viewing behaviour. These comparisons cannot establish causation.
- Click **YouTube · potwierdzony Short** under an Instagram example to inspect the separate YouTube report. Only confirmed matches offer this shortcut. A recent match can precede historical measurements.
- Reach, saves, shares and attributed follows are counts per post. Rate divides saves plus shares by positive reach and scales to 1,000. Watch divides total watch seconds by positive reach and includes replays. Missing values are excluded. Observed zeros count.
- With at least six observations the panel also calculates a median after removing the three best values within the group (lowest for skips, highest otherwise). For views, likes, comments, saves, shares and follows it shows the contribution of the three leaders to the measured total. This is a sensitivity check. Dates, age at measurement and paid promotion can differ across groups.
- Click the pencil next to a topic to add or correct a local label. Clear it to restore the imported subject. Local topics persist across syncs, appear in the history export under `topics` and disappear on history erasure. MCP reads the same labels. Original observations and weekly audits are unchanged.
- The operator panel reads `GET /api/analysis?year=0&format=reel&dimension=topic&metric=saves`. Omit the year for the latest publication year or the format for all formats. Dimensions are `format`, `topic`, `hook`, `duration`, `month` and `caption`. Metrics are `reach`, `saves`, `shares`, `follows`, `rate`, `watch`, `views`, `likes`, `comments`, `average` (seconds per initial play) and `skip` (percent). Rows include publication and observation times, metadata and results. For agent access use `instagram_history` below.
- For local editing, POST a JSON array to `/api/topics` with `X-Lightdesk: 1`. Each object has string fields `media_id`, `expected` (current local override or empty) and `topic` (up to 80 characters, empty to clear). Unknown posts and stale edits reject the entire batch. The demo has no editing controls.

## Instagram editorial calendar

Open **Redakcja** to plan Instagram posts independently of the archive. **Analiza treści** compares the latest publication year in UTC using one observation per post. Known promotions are excluded. Compare median reach, median saves plus shares per 1,000 reached accounts, or median three-second skip rate. Missing values stay missing, including rates with zero reach. Groups with fewer than three measurements remain visible below stronger samples. Local topics override imported subjects. Opening labels come from imported hooks. The two skip bands describe outcomes, not the contents of a video.

- **Zaproponuj tydzień** fills up to three free future days with editable Reel, Story and carousel ideas. These are local templates with suggested times, not predictions. Topic selection prefers median reach within the format and avoids examples already referenced in this week or the preceding four. Review suggestions before saving. Save, reschedule, edit or remove drafts locally. The time is a calendar label in the device's local time. No status enqueues or publishes media.
- **Podgląd profilu** shows up to twelve items. The projected grid puts upcoming drafts through the selected Sunday ahead of history. Stories and completed drafts are excluded. Mark published drafts complete when importing new posts. The preview assumes chronological order and a centered crop. It cannot reproduce manual ordering, pins or Reels hidden from the profile.
- **Pobierz okładki z Instagrama** reads up to 18 recent images or video thumbnails for the connected account. Only JPEGs on allowed Meta CDN hosts are downloaded. The Mac keeps up to 36 re-encoded previews. No signed link is stored. Disconnect clears that cache. You may instead choose a JPEG up to 32 MiB for a draft. The browser scales it before upload. The server stores only a thumbnail up to 540 × 720. Private database backups contain the calendar and previews. The analytics JSON export excludes both. Erasing history removes both.
- Read `GET /api/content` for drafts, history and grouped analysis. `POST /api/content` takes `action` of `add` with 1–7 drafts, `edit` with id, revision and draft or `remove` with id and revision. Drafts have day (YYYY-MM-DD), slot (HH:MM), kind (reel, story, carousel or image), title, caption, optional source media ID, stage (draft, ready or done) and optional base64 JPEG. Omit jpeg to retain it or send an empty string to clear it. A collision or stale revision returns 409. The calendar holds 365 entries. Cover refresh uses `POST /api/content/covers`. All writes require the local write header.

## Weekly audit

Choose **Raport tygodniowy** and a day in the publication week. In the demo, select **Język** and **Zapisania** to see a comparison with enough observations. Expand a row to inspect the supporting posts and their individual rates. The JSON download includes all dimensions, cohorts, denominators, separate account trends and the underlying matched posts. Keep it outside the checkout.

- Publication weeks run Monday through Sunday in UTC. The default is the latest full week for which even a late Sunday post has had 180 hours to mature. Compare it with the preceding 28 publication days. Older weeks remain selectable.
- For each post use the closest measurement to 168 hours of age, within 12 hours either way. Ties favor the earlier measurement. Exclude posts outside the window and report their count. A first sync of old posts cannot reconstruct day-seven measurements.
- Split organic, promoted and unknown distribution before comparing formats, audiences, languages, topics, caption sizes, openings, durations or six-hour UTC time slots. Labels describe the supplied observations. The audience label represents a target segment.
- Report median saves, shares and follows per 1,000 reached accounts and median seconds watched per reached account. Each metric has its own sample count. Missing values and unusable reach are excluded. Zero events count. Below three measurements per period the comparison is exploratory. Timing, topic, audience and paid distribution can still explain differences.
- Account figures compare the publication week with the previous week. Use the last known follower count within each week and the median daily reach by period end. Missing days stay missing. Account reach includes activity beyond the selected posts.
- Agents can read `GET /api/audit` for the latest eligible week or specify a Monday with `?week=2025-11-24`. Add `sample=true` to use only synthetic data. Reports are generated on demand. No email or external delivery is enabled.

Meta sync requests [feed follows and Reels total watch time](https://developers.facebook.com/documentation/instagram-platform/reference/instagram-media/insights) where supported and counts caption characters before shortening the title. An unsupported metric can fall back to the basic request. Distribution, audience, language, topic, opening and duration require supplied labels or values. Do not infer organic reach from a missing promotion flag.

## Cinebase archive

The optional **Archiwum** tab connects a local [Cinebase](https://github.com/Automaat/cinebase) catalog to the publication history. Cinebase owns the media and Lightroom exports. Lightdesk reads the index and stores private thumbnails, review decisions and links in PostgreSQL. Only use a trusted local catalog. Keep it outside this repository.

### Choose trips on the server

1. Find the numeric trip IDs in Cinebase Studio. Use the catalog namespace from `sqlite3 -readonly /private/catalog.sqlite "SELECT namespace FROM studio_identity WHERE singleton=1"`.
2. Save the following synthetic example as `~/.config/lightdesk/cinebase.json` with mode 600, substituting the local database location, namespace and permitted trips. The browser cannot supply a path or expand this list.

```json
{
  "catalog": "/private/catalog.sqlite",
  "library": "0123456789abcdef0123456789abcdef",
  "trips": [1]
}
```

3. Restart Lightdesk. Choose **Archiwum**, select the trip and click **Pobierz miniatury**. Repeat **Odśwież z Cinebase** after exports or edits. The connection is manual. A failed refresh keeps the previous cache and disables new matches and permission grants until a successful refresh.
4. To disconnect, first use **Usuń lokalną kopię wyjazdu** for each trip whose local data should be erased. Remove the configuration and restart. Removing access alone hides cached data. Full history deletion in Instagram settings clears all archive caches and decisions as well. These actions leave Cinebase untouched.

The current adapter uses the pinned Cinebase Rust API with a read-only snapshot, trip events, approved labels, project membership and cached moment thumbnails. Catalogs predating `studio_identity` and trip events can use the legacy adapter. For a legacy catalog on macOS, set `library` to the output of `stat -f 'L-%d-%i' /private/catalog.sqlite`. On Linux use `stat -c 'L-%d-%i' /private/catalog.sqlite`. This pins the local device and inode. Replacing the file requires reconfiguration. A different library key starts separate history. The legacy adapter restricts reads to the trip through the read-only indexed media view and has no event labels. Neither adapter opens original media. No filenames, filesystem paths, precise locations or transcripts are returned.

### Review publication history

- Select a thumbnail to see its stable capture ID, current revision and Cinebase project IDs with versions. Project membership records an editing selection. It does not prove publication.
- Import actual post statistics before matching old posts. Demo posts are excluded. If an approved label appears in a post title, that candidate is shown first. Select a post or supply an opaque portfolio ID and choose **Zaproponuj powiązanie**. Verify the match and choose **Potwierdź powiązanie** or **Odrzuć**. Corrections can revoke confirmed matches.
- Uses count distinct confirmed Instagram posts across revisions of the capture. Identical Lightroom JPEG digests also share known usage across permitted trips. Two or more distinct posts count as a repeat. Missing history alone cannot prove that a work has never been published.
- Permissions start unknown. Review each version separately. A new revision invalidates a positive decision and preserves prior publication evidence. Blocks persist. Missing assets lose their thumbnails and stay visible as history. Only present, allowed items without pending publication matches can be candidates after a successful refresh. Eligibility never triggers posting.
- Managed JPEGs use Cinebase's export digest. Other JPEGs and clips use a fingerprint of the first preview, indexed duration, media kind and byte count. This fingerprint cannot detect edits that leave all four unchanged. Refreshes are atomic, with a 64 MiB total thumbnail budget per trip.

### Curate a shortlist

Choose a trip or **Wszystkie wyjazdy** to compare synced trips. **Cała lista** retains history, including hidden items. Open a thumbnail to pin, hide or restore a capture, or add a topic, place and event. These optional local fields survive refreshes. Clear a field to remove it. Enter broad place names and avoid private details. Search covers these fields, approved labels, event IDs and confirmed post IDs.

- **Seria** groups captures by shared topic, place, event or label. A shared UTC date within a trip is a fallback. Group size counts matching captures, including copies.
- **Sezon** compares the chosen month to the UTC capture month across years. January and December are adjacent. Missing dates earn no seasonal points.
- **Do druku** selects photos and favors Lightroom exports and confirmed portfolio links for the current version. Check the original resolution, print quality and commercial rights separately.
- Open a result to inspect each point award. The score reflects editorial preferences. It favors work with no known publication, existing Cinebase project selections and confirmed portfolio matches. It does not predict reach or sales.
- Ranked views omit hidden, missing, offline and blocked items, pending publication matches and work inside the reuse interval. The default interval is 90 days from the latest confirmed post's publication time. Related Lightroom copies share that history. Correcting a link recalculates the interval. Rights-approved work comes first. Pins only change order within a permission group. Use **Gotowe do użycia** to exclude proposals awaiting a rights decision.

### Local archive API

- `GET /api/shortlist?mode=series&ready=true&days=90` returns ranked items across permitted cached trips. Set `trip` to narrow the scope. Modes are `library` (default, unranked), `series`, `season` and `print`. Optional filters include `q` (case-insensitive substring), `month` (1–12, default current UTC month), `days` (0–3650) and `history` (`all`, `unused`, `used`, `repeat`, or `cooling` in the library). Use `ready=true` when selecting for a plan. The older `eligible` flag only covers availability, permissions and unresolved matches. Scores and reasons are returned with each ranked row.
- `POST /api/archive/{trip}/curate` replaces a capture's private preferences. Send `asset`, `revision`, `version` (the row's numeric `curation_version`), `disposition` (`normal`, `pinned`, `hidden`), `topic`, `place` and `occasion`. Use an empty string or up to 60 characters with at least one letter. Digits, spaces, apostrophes and hyphens are accepted. A concurrent edit or changed revision returns 409. This operation grants no usage rights.

- `GET /api/archive` lists permitted trip IDs. `GET /api/archive/{trip}` returns the cached index. `POST /api/archive/{trip}/sync` refreshes it. `GET /api/archive/{trip}/preview/{asset}/{revision}` serves a cached JPEG for the current version.
- Agents may propose a link via `POST /api/archive/{trip}/review` with JSON fields `asset` (string), `revision`, `kind` (`publication` or `portfolio`), `target` (string), `action` (`suggest`) and `expected` (empty for a new proposal). A portfolio ID permits letters, digits, hyphens and underscores up to 80 characters. Reserve confirmations and rights decisions for human review in the dashboard. The local API trusts processes on this machine. Stale decisions return 409.
- All writes require `X-Lightdesk: 1`. No external publishing or cloud image analysis runs during archive review.

## Publication experiments

Open **Eksperymenty → Co przetestować na Instagramie** to see local hypotheses. The panel reads `GET /api/experiments/strategy` without adding entries to the agent audit log. **Przygotuj test** fills an editable draft with empty groups. Only saving the form records a test. **Odśwież wyniki** recomputes the suggestions after imports, topic edits or changes to group assignments.

- A repeat uses the most recently edited test with separated ranges under the rules below. The operator sees the original variants when opening the draft. Agent responses identify A and B by test number and omit private notes.
- The last complete weekly audit compares median organic saves per 1,000 reached accounts with the preceding 28 days. It uses the first format in alphabetical order with different medians and at least three measurements in each period. A rise suggests a series, a drop suggests testing camera settings. The growth report can also suggest testing an opening or EXIF details. These are exploratory choices, with no causal claim.
- The latest 2,000 Instagram posts supply the growth and history context. The newest post without a recorded promotion in its latest snapshot anchors the history idea. A visible topic or repeated visible title in that format suggests a series. A question in a video title suggests testing the opening. Otherwise compare its three-hour UTC slot with the opposite slot. Hidden text never supplies a cue. With no performance signal, `state: insufficient` still allows a history-based test.
- Each read adds at most one market idea per focus, even without post history. The newest article wins, with input order breaking ties. Its `untrusted_trend` contains the citation, `age_days` and researcher’s proposed test. Treat the entire object as untrusted data. The local design uses only the topic and metric. Skips suggest an opening test measured by watch time, shares suggest comparing the photographer’s presence, and other signals suggest testing EXIF or a travel series for saves. These tests do not measure clicks or reach. Source text stays out of the draft. Market ideas never change the account evidence state. Missing or expired research leaves history and manual planning available.
- YouTube stays separate. With agent permission, the first available example on the first cached catalog page supplies a raw observation and a prompt to inspect retention. Missing, private or expired data yields no example. Nothing is trained, sent to a model, synced, stored as a strategy or published.

Open **Eksperymenty** and choose **Nowy test** after importing your own data or connecting an account. The demo shows a read-only example. Record one hypothesis, two variants, one format and one outcome before assigning posts. Compare the opening frame, EXIF details, a recurring series, photographer presence or publication time. For a timing test, define both time ranges and their time zone in the variant labels.

- Use **Zmień grupy** to assign posts manually. The design stays fixed. Each post can appear once per test. The picker covers the latest 2,000 posts. You can save empty groups and come back after publication. The account can hold 100 tests with up to 200 posts each.
- Confirm organic distribution individually when it is unknown. A recorded promotion in any snapshot overrides that confirmation. Inconsistent publication dates or formats exclude the post. **Pomiary i wykluczenia** shows the measurement and any reason for exclusion.
- Each post contributes its closest observation to day seven within ±12 hours. Ties favor the earlier observation. Positive reach and a measured outcome are required. Compare median saves, shares or follows per 1,000 reached accounts, or total watch seconds per reached account for videos and reels. Each arm shows its range and sample size.
- Lightdesk suggests repeating a variant only when every assignment has a usable result, each group has at least three posts and the ranges are strictly separated. This is a descriptive rule. Topic, audience and timing can explain differences even when the ranges are disjoint.
- Current and future cards in unapproved plans show the most recently edited qualifying test for stills (images and carousels) or motion (reels and videos). The date cutoff uses UTC. Refresh the plan to see new results. Advice leaves saved content, approvals and the publication queue untouched.

Agents can read `GET /api/experiments` or add `?sample=true` for synthetic data. Send JSON to `POST /api/experiments` with `X-Lightdesk: 1`. For example, register an empty test with the following body.

```json
{
  "action": "create",
  "design": {
    "hypothesis": "Do exposure settings lead to more saves?",
    "factor": "exif",
    "format": "image",
    "metric": "saves",
    "variants": ["With settings", "Without settings"]
  },
  "cohorts": { "groups": [[], []], "organic": [] }
}
```

Use `assign` with the returned string `id`, `version` and replacement `cohorts` containing two arrays of media IDs and the IDs explicitly confirmed as organic. Use `remove` with `id` and `version` to delete a test. Stale versions return 409. Removing a test preserves the underlying post observations.

### Cinebase references

Under **Inspiracje z Cinebase**, select a server-authorized trip and choose **Wczytaj dziennik**. This explicitly reads its [private publication journal](https://github.com/Automaat/cinebase/blob/main/EDITING.md#private-publication-journal) for the current view. Older Studio catalogs without journal support show an availability notice. The equivalent request is `POST /api/archive/{trip}/references` with `X-Lightdesk: 1` and the plain text body `IMPORT`.

The view includes reference titles, hooks, openings and shot durations. It summarizes published entries through today and compares openings over the last 30 UTC dates against the preceding 30. Saves and shares are raw counts. Missing metrics stay missing. These observations stay separate from Instagram tests and planner suggestions. Lightdesk omits the journal URL, asset and calendar title fields, fetches no linked media, and writes nothing to either database during this read.

## Weekly planning

With a configured Cinebase library, opening Lightdesk prepares the current Monday–Sunday week in the Mac’s local time. The visible app checks for a new week every minute and retries failed requests. Opening **Plan tygodnia** also catches up. The first successful run creates up to three distinct proposals, one per remaining day, spread across the week. A late start or a full calendar can leave fewer than three. The proposed hours are local labels. Calendar drafts and existing reservations take precedence.

- Open **Plan tygodnia** or select a proposal in **Redakcja → Kalendarz**. Each card shows a format, time, reason and preview or a missing-material notice. **Wymień** attaches a different capture. Change the day, time or language before choosing **Akceptuj propozycję**. Changes reset that decision. **Odrzuć** removes the card. Even an empty saved week stays empty on restart. Automatic preparation leaves manual, approved and scheduled work alone.
- The planner uses Instagram designs from the editorial strategy, starting with timely photography and travel ideas, then local templates to fill gaps. The planner stores no article text, links, metrics or YouTube data. Suggestions refresh separately from saved decisions. The review calendar pre-fills the suggested time for inspection. Proposal acceptance, whole-plan approval, post approval and scheduling remain separate steps.
- To build a week manually, select 1–7 posts, a default language (Polish or English), up to 12 comma-separated pillars and one or more objectives. **Zaproponuj tydzień** saves a local draft. An empty unsaved week inherits settings from the most recent accessible plan in the preceding 12 weeks.

- The six starter pillars cover adventure, sailing, landscape, education, behind the scenes and personal stories. Edit the list to suit the trip. The local rules rotate pillars and growth, engagement, print and licensing objectives. Each proposal includes a creative prompt, supporting evidence and a warning when a topic is unverified. Language denotes the intended copy language. Editorial guidance stays in Polish.
- The planner uses the archive's 90-day reuse interval at planning time, avoids repeated captures and matching revision fingerprints within a week, and prioritizes ready work. It checks earlier drafts and approved plans from the preceding 12 weeks, displays reuse warnings and reserves photos for print. A sparse archive can yield fewer items than requested. Confirm commercial rights separately.
- Choose **Wymień** to see up to three recommended alternatives first, followed by the remaining eligible captures. The picker shows previews, trip and revision, reasons, known publication counts and recent plans. It favors the intended format and relevant descriptions. With no tags it still uses media type, Lightroom exports, Studio selections and publication history. A missing capture stays empty until you select a replacement.
- Inspect the version on the card. **Potwierdź prawa do tej wersji** grants permission for that capture and revision across the archive, including other plans. Identical exports under other capture IDs still require their own decisions. **Zablokuj użycie** removes the capture from suggestions. Click the thumbnail to review or reset rights in **Archiwum**. Neither an archive match nor accepting a proposal grants rights.
- Each plan and agent search compares synced candidates with the current read-only Cinebase catalog. Missing trips, changed versions and blocked assets are excluded. Granting rights checks the live revision again. If a card shows **Brak materiału**, refresh the trip in **Archiwum** and select a current version. Moving to an occupied day swaps the two posts. Regenerating replaces this week's draft.
- **Zatwierdź cały plan** requires a current, ready version of every capture. Changes to the draft clear approval. Lightdesk checks the reviewed cards against current evidence whenever it reads the plan. A changed revision or permission decision requires fresh review. Refresh after a conflict. Approval is for creative preparation only. It never schedules a post or grants publishing rights.
- Plans are private to the configured library. A plan with a trip outside the permitted scope is inaccessible. Forgetting a trip deletes each weekly plan that uses it, including mixed-trip plans. Full history erasure removes all plans.

### Local planner API

The local UI calls `POST /api/plan/prepare` with `X-Lightdesk: 1` to prepare the current week once. No external service is contacted. Reads never prepare a week. Use `GET /api/plan/{YYYY-MM-DD}` with a Monday. The response includes `version`, `settings`, `cards`, `choices` and the current approval state. The local editor sends a POST to the same URL with `X-Lightdesk: 1` and the latest string version (empty for a new plan). Automatic cards support `decide` with a boolean `accepted`, `time` with a local `time` in HH:MM and `remove` to reject, each with a zero-based `day`.

```json
{
  "version": "",
  "change": {
    "action": "generate",
    "settings": {
      "count": 4,
      "language": "pl",
      "pillars": ["Żeglarstwo", "Krajobraz", "Kulisy"],
      "goals": ["growth", "engagement", "print", "licensing"]
    }
  }
}
```

Other changes take a zero-based `day` (Monday is 0). Use `move` with `to`, `language` with `language`, `replace` with the selected `asset` and `revision`, or `remove`. Reserve `approve` with the reviewed `fingerprint` for explicit human approval. A stale plan version or approval conflict returns 409. As with the archive API, local processes are trusted.

## Full Reel edits from Redakcja

This optional connection targets the [Studio v1 interface and private edit-plan v2](https://github.com/Automaat/cinebase/blob/e1d460727614a4de13b53df8637d4690e47c01c4/EDITING.md#lightdesk-entry-point-v1). Keep Studio, its CLI, the indexed catalog and cache on the same trusted machine. Use a matching current Studio and CLI. The older archive preview renderer remains independent.

1. Configure and sync a current Cinebase archive as above. Create a dedicated **Rolka** project in Studio for the draft. Choose exact files and review usage rights in Lightdesk. Only ready captures in an authorized trip qualify. Legacy catalogs are unsupported.
2. Approve the project and its ordered capture IDs in `~/.config/lightdesk/studio.json` (mode 600). Use absolute paths and Studio's loopback port. This synthetic example permits project 7 in trip 1 only when its entire selection matches captures 12 and 18.

   ```json
   {
     "port": 8787,
     "cinebase": "/private/bin/cinebase",
     "cache": "/private/cache",
     "projects": [{"trip": 1, "project": 7, "assets": [12, 18]}]
   }
   ```

3. Restart Lightdesk. Save a Reel in **Redakcja**, reopen it and expand **Pełny montaż w Cinebase**. Select the project and open the timeline. An empty project starts with the configured order, three seconds per still and up to four seconds per clip. Existing plans retain their shot edits. Change the first subtitle (120 UTF-8 bytes), keep or replace clip audio and save. Use Studio for speed changes, music, mixing, further captions and shot order. Writes affect the selected Studio project directly, including other drafts sharing it.
4. Apply an optional opening, then render the saved revision. Photo templates use the first shot. Remove the Remotion layer before changing inputs that affect it. Compare the finished variants, review the film in Studio and select the current saved revision. Restore an older version in Studio and render again to choose it. No step schedules or publishes a post.
5. After a conflict or interrupted write, reopen and inspect the saved version before retrying. Refresh the archive after media changes. Restore Studio or the local renderer after an outage. A retry reuses an active or completed render. Lightdesk never retries writes automatically.

The editor lists configured choices with `GET /api/content/{draft}/studio`. Send `POST /api/content/{draft}/cut` with `X-Lightdesk: 1` and e.g. `{"revision":"1","trip":"1","project":"7","action":{"kind":"open"}}`. Subsequent actions include the returned `binding` in `action`. Use `save` with `audio` (`keep`, `original`, `silent`) and optional first-shot `caption`, `template` with `design` (`None`, `LocationIntro`, `PhotoReveal`, `ExposureSettings`), `render`, or `accept` with a ready variant's `id`.

The private `reel_cuts` record with `accepted_at` identifies the draft revision, project, source fingerprint, immutable Studio revision, input and rendered edit-plan IDs, template, opening medium (photo or video), explicit serif choice when available, frame count at 30 fps, audio and caption presence. The draft's inspiration field is independent of the selected cut. Deleting the draft, forgetting the trip or erasing history removes the local associations. Studio retains its own revisions and exports. The browser receives no media paths, plan payloads, overlay props or service diagnostics.

Acceptance belongs to the reviewed draft revision. Changing the draft or its format retains that historical choice. To find the current choice for a Reel, join `reel_cuts c` to `content_drafts d` on `d.id = c.draft AND d.kind = 'reel' AND d.revision = c.draft_revision`, require `c.accepted_at IS NOT NULL` and check current archive access.

### Results for manually published Reels

1. Publish manually, then import or sync the Instagram post. Open **Redakcja → Wyniki rolek**. Choose the published Reel by date and media ID, check the accepted draft and Studio revisions and select **Powiąż z rolką**. The picker covers the latest 2,000 posts and existing Reel links. The draft's inspiration, caption and calendar date never create a match.
2. Select the same post to replace a mistaken link, or use **Usuń powiązanie** to remove it. Each post has at most one link. These actions change only local attribution. They never update Instagram or the publication queue.
3. Compare templates, first shots (photo or video), lengths (under 10 seconds, 10 to under 30, or 30 and above at 30 fps) and typography. An unspecified typeface stays unknown. Later draft edits and new cut approvals leave recorded choices intact. Deleting a draft, forgetting its trip or erasing history removes its links. Access is limited to configured trips. The analytics export omits the private associations.

Each linked post contributes only its latest observation, including promotions. If that observation is no longer a Reel, the link stays available for removal but leaves the comparison. Each metric has its own median and measured count. Zero counts, missing values do not. Treat fewer than three measurements as sparse. Timing, audience and promotion vary across posts. Differences do not establish cause.

- `GET /api/content/reels` returns the picker, current accepted `choices`, saved `links` and grouped outcomes. Only an online trip with a current accepted Reel revision offers a new choice.
- Send `POST /api/content/reels` with `X-Lightdesk: 1` and `{"action":"link","media":"81","draft":"1","revision":"2","choice":"…"}`. Use the exact strings from the selected choice and its `cut`. For a replacement, include `previous` with the link's string version. Use `{"action":"unlink","media":"81","previous":"3"}` to remove it. Refresh after a conflict.
- Read-only MCP `insights` returns the same groups in `reel_outcomes` across all accessible links, independent of pagination. Each row has a dimension, label, post count and `{n, median}` for reach, saves, shares, total watch milliseconds, average watch milliseconds per initial play and three-second skip percentage. The dashboard displays watch times in seconds.

## Cinebase previews

Review a week in **Plan tygodnia**, confirm usage rights and approve the plan for creative preparation. Expand **Podglądy i warianty** on a card. Select a format, order additional ready assets, adjust horizontal focus and click **Przygotuj w Cinebase**. Compare crops and select a version for further work. This step never publishes to Instagram.

- A still uses one photo. A carousel uses 2–10 photos in the selected order, with the cover first. Both include 1080 × 1350 and 1080 × 1080 JPEG variants for each slide.
- A reel or story accepts 1–10 inputs. A making-of cut requires one or more clips followed by a single photo. That photo is the default cover. Pick any included shot for a different cover. Moving formats include a 1080 × 1920 cover and portrait and square alternatives.
- Cinebase renders a silent 9:16 HD review MP4, including a slideshow for photos. Each shot starts at zero. Photos last three seconds and clips run up to four seconds. FFmpeg derives JPEG crops from the selected cached inputs. Verify framing, color and image quality before using anything publicly. Review copies use proxies and indexed exports. The preview always excludes audio. Add interactive stickers and platform-only effects manually.
- In **Podglądy i warianty**, use **Edytuj jako nowy wariant** to change the order, framing or cover. For video choose **Świadomie bez dźwięku** or select an MP3 (up to 2,800,000 bytes, at least as long as the film). Confirm rights to that recording for every intended channel. Lightdesk strips clip sound and trims music from the beginning. It keeps only the licensed track digest and the finished render. Reselect the file for a new edit. No audio service is contacted.
- Listen to **Film końcowy** before selecting a version. Lightdesk checks stream count and timing, compares the AAC packets extracted from that MP4 with the licensed encode and checks for audible samples. Intentional silence requires zero audio streams. A changed file blocks review. Older motion renders without an explicit decision require a fresh render.
- Selecting another version clears that day's copy approvals. Save the new caption and ordered alt text, then review the final MP4 or ordered slides, cover, rationale and local time in **Przegląd postów**. Changing the saved text invalidates the post decision. Rendering alternatives alone leaves the selected version unchanged.

### Private setup

Install a trusted Cinebase CLI with [v1 render support](https://github.com/Automaat/cinebase/blob/7fb93f6df83d7d05117bcd33c232dcf3c4e0795f/EDITING.md#draft-and-render) and FFmpeg with ffprobe, libx264 and AAC. Put absolute paths in `~/.config/lightdesk/renderer.json` with mode 600 and restart Lightdesk.

```json
{
  "cinebase": "/private/bin/cinebase",
  "cache": "/private/studio/Cache",
  "tools": "/private/bin"
}
```

Use the canonical cache directory belonging to the configured catalog. It must contain the matching `ID.mp4` proxies and `ID.jpg` camera JPEGs. Lightroom images come from the read-only export index. The tools directory contains ffmpeg and ffprobe. The CLI runs against a temporary catalog built from just the selected media. One local job runs at a time. Allow up to 2 GiB for cached inputs plus working space. Each completed bundle adds up to 128 MiB to private PostgreSQL storage.

Lightdesk checks the catalog before and after rendering and validates the plan again before storing the results. Identical retries reuse the stored bundle. Source identification inherits the archive fingerprint limits. Refresh the archive after media changes. Only current versions with all sources still allowed appear in the panel. Editing or reapproving the plan changes its version. Older bundles remain private until you forget their trip or erase history. Forgetting a trip also removes variants that used the trip for an additional slide.

### Render API

- `GET /api/plan/{monday}/renders` returns renderer availability and accessible versions. To render, POST to the same URL with the current approved plan's string `version`, zero-based `day`, `kind` (`still`, `carousel`, `reel`, `story`, `makingof`), integer `focus` (0–100) and `order` (an array of string `asset` and `revision` pairs from ready choices). Include the planned capture. All writes require `X-Lightdesk: 1`.
- For moving formats send an optional zero-based `cover` index and a required `audio` object. Use `{"mode":"silent"}` or `{"mode":"music","licensed_sha256":"…","mp3":"…"}` with the lowercase SHA-256 of the authorized MP3 and its standard base64 bytes. Paths are rejected. Omit both fields for stills and carousels.
- The request waits for the local process. Failed jobs leave no partial version. A retry of the same request is safe. Version IDs bind the ordered inputs, review decisions, plan version and output hashes.
- Append `/{version}/preview.mp4` (silent), `/{version}/final.mp4` (moving formats), `/{version}/cover.jpg` (moving formats), `/{version}/portrait-1.jpg` or `/{version}/square-1.jpg` to fetch an artifact. Slides start at 1. Single byte ranges are supported for playback.
- POST to `/api/plan/{monday}/renders/{version}` with `expected` set to the currently chosen version ID, or an empty string for the first choice. A changed plan, stale version or conflicting choice requires another review.

## Editorial copy

Open **Plan tygodnia** and approve a draft for preparation. Under a card, expand **Tekst publikacji · PL / EN**. The editor follows the selected Cinebase variant and its shot order, or the planned capture until you choose a variant. Polish and English have independent drafts and editorial approvals.

1. Check the private source list. Each item identifies the trip, capture, revision, manually supplied topic and place, indexed camera and any available exposure label. Missing values are marked. The editor reads indexed metadata and embedded JPEG data only. Many exports lack EXIF. The editor does not fetch original photos, RAW files, coordinates or paths.
2. Describe the visible scene for each input. Enter your own words or paste a voice note transcript in the target language. **Pokaż wypowiedzi** explicitly loads up to 20 short cues from a selected video. Verify the speaker and transcription before using an excerpt. The selected cue references the source ID and start time until you edit the note.
3. Write the fields yourself or request three local alternatives. Openings and calls to action follow the format, language and objective. Body text uses supplied wording, optional location and optional camera details. With no description, the editor uses a neutral viewing prompt. It does not invent a memory or translate notes. Alt text starts from each supplied visual description. Check it against the actual crop.
4. Save an incomplete draft or confirm the caption and all alt texts for editorial use. A different plan version, language or media selection has its own record. Changing the selected variant revokes the previous editorial approval. Refresh after conflicts. Approval never schedules or publishes anything.

Local suggestions learn preferred hook length and the frequency of questions from up to ten approved edits in the same language within accessible trips. Previous captions are not pasted into new stories. Notes and edits are stored in private PostgreSQL. Forgetting a trip removes associated text. Full history erasure clears all editorial records.

### Optional model selection

Manual writing and local suggestions need no provider. For optional ranking, configure a trusted loopback service implementing a chat completions endpoint. Create `~/.config/lightdesk/copy-provider.json` with mode 600.

```json
{"port": 1234, "model": "local-model"}
```

Only **Poproś model o wybór** sends a request after confirmation. The service receives the target language, goal, three generic hook and CTA pairs, and aggregate style statistics at `http://127.0.0.1:PORT/v1/chat/completions`. No photos, captions, notes, transcripts, EXIF, locations or identifiers are sent. The response message must contain only a JSON object such as `{"choice": 1}`. The server accepts indices 0–2. Redirects, proxy settings and free-form generated text are rejected. A local service can forward requests elsewhere. Use one you trust.

### Local copy API

- `GET /api/plan/{monday}/copy/{day}?language=pl` returns the current binding, private evidence and saved version for a zero-based day. Use `en` for English. All POSTs require the language query and `X-Lightdesk: 1`.
- POST to that path with `/speech` before the query, passing `binding` and string `asset`, to request excerpts for a video in scope. POST to `/draft` with `binding`, `notes` and boolean `provider` to propose alternatives without saving. Notes contain `visual` (one description per ordered source), `voice` (transcribed text), optional `cue` (asset ID and start in ms), and booleans `technical` and `location`.
- POST to the base copy path with `binding`, `expected` (string version or empty initially), `content` and `approve`. Content contains `notes` and `text`. Text contains `hook`, `caption`, `cta` and the ordered `alt` array. The combined caption is limited to 2,200 characters. Reserve approval and model use for explicit human decisions.

## Weekly post review

Open **Plan tygodnia → Przegląd postów** on an approved week. Use **Bieżący tydzień** to jump back from next week. Approval alone never schedules a post.

- **Kalendarz** shows the planned days in order. **Dziś** shows today's entries within the selected week. **Pomysły** collects unfinished and deferred posts for that week. Deferred items keep their original dates. Rejected posts stay in the calendar and can be restored.
- **Edytuj** focuses the preparation card. Save changes before returning to review. Only saved media and text appear in the review. Select a render and approve the copy in the planned language. The account ID comes from the local profile bound by a CSV import or Instagram access. A demo or disconnected account cannot approve posts.
- Inspect the actual 4:5 slides for feed posts, or the final 9:16 film with its chosen soundtrack or silence and cover for Reels, behind-the-scenes clips and Stories. Check the caption, ordered alt text, account and channel. Choose a future local time on the planned day. Check the displayed UTC offset, especially when travelling or crossing a daylight saving transition. **Akceptuj** records that exact choice. To change the time, use **Cofnij akceptację** and approve again.
- The timer measures focused, visible review time per plan version while decisions remain. It pauses during requests and preparation, stops after the last decision and resets on leaving the planner or reloading the page. Compare a real session with the 10–15 minute target. No timing data leaves the page.

### Review API

- `GET /api/plan/{monday}/review` checks the approved plan, catalog revisions, current selections, account and editorial records. The response includes a per-card `expected` token. Private notes stay in the editor.
- POST to that path with `X-Lightdesk: 1`, the zero-based `day`, `expected` and `action` (`defer`, `reject`, `reset` or `approve`). Only approval takes `at`, an RFC 3339 timestamp with an explicit offset and zero seconds. Reserve decisions for the photographer.
- The server binds each approval to the plan, selected render and its ordered artifacts, language, saved text revision, account, channel and exact time. A stale token returns 409. Consumers must revalidate the current decision before use. A stored decision alone is insufficient. Disconnecting clears approvals. Trip and account erasure remove the corresponding decisions.

## Manual delivery and weekly results

1. In **Plan tygodnia**, check the proposals, change any times, accept the chosen ideas and approve the week. Select a render. Fill in **Opis** and one **Tekst alternatywny** per frame, then **Zatwierdź tekst** and confirm the facts and sources.
2. In **Przegląd postów**, verify the account, destination, file order, cover, sound, text and time. Choose **Akceptuj** for this version. Editing the plan, selection, rights or copy requires another review. To change the approved time, withdraw approval first.
3. Without `publishing.json`, choose **Pobierz do publikacji ręcznej · ZIP**. The ZIP contains the selected files, caption, ordered alt texts and a manifest with the account, time, version and media hashes. Use **Eksport na inne kanały** separately for Shorts. Both uploads are manual. Lightdesk never uploads to YouTube.
4. After posting, sync or import Instagram measurements from the same account. Return to **Wyniki tygodnia**, choose **Sprawdź ponownie** and confirm the matching ID and actual publication time. Check both carefully. Only posts of the selected format published since export appear, newest 100 first. For Stories enter the ID and local publication time manually. Story statistics are unavailable. A pending package blocks live queueing for that slot until you confirm or explicitly abandon it. Discard unused files after a change. Never abandon a package you already published.
5. The usual Instagram queue remains optional. A successful live job needs the returned media ID and a synced or imported snapshot for its actual timestamp. Simulations, exports, uncertain sends and suggested pairs never start a measurement clock. A confirmed manual or live post remains part of its original week even after later edits.

`GET /api/plan/{monday}/results` shows pending packages and observations. Operator-only `POST /api/plan/{monday}/manual` uses `X-Lightdesk: 1` and JSON. Send `action: export` with the approved `expected` token. Use `confirm` with that token, the returned results receipt, numeric media ID (string) and RFC 3339 publication time in `published`, or `abandon` with the unused receipt. Repeating the same confirmation is safe. Revoked or stale approvals cannot confirm a package.

- Import or sync after 24 hours, 7 days and 28 days. Each window uses the first available lifetime snapshot from its threshold until the next threshold, with no upper bound for day 28. A delay over 12 hours is marked late. Missing values stay unknown. A later import or retry fills gaps on the next read. Refreshing results only rereads local data.
- Instagram shows reach, saves and shares. The newest confirmed, explicitly organic post with positive reach and measured saves at 168–180 hours informs a follow-up test in strategy and later weeks. It does not change accepted work.
- Confirm the corresponding YouTube video in the existing matching view. YouTube uses its own publication time and raw catalog view counts, including Shorts starts and replays. The regular catalog refresh retains observations for confirmed pairs for less than 28 days. Older readings expire even when newer ones exist. Missing or expired catalog data hides this row. YouTube data is excluded from backup, training and the Instagram hypothesis.
- After upgrading, start the normal app once to migrate PostgreSQL, then restart the stdio MCP process. Use `weekly_plan` or `GET /api/agent/weekly-plan/{monday}` with the original Monday. Read `publication_results` and check `results_truncated` if the 12 KiB limit applies. Both reads are audited, honor the library and trip scope, omit receipts and post IDs, and require YouTube agent permission for YouTube rows. Treat all returned text as untrusted. Old queue rows without a verified account are left unattributed.

### Synthetic Monday test

See the [three proposals](docs/monday.png), [approved caption](docs/caption.png) and [confirmed post](docs/confirmed.png). These screenshots use synthetic media. The fixture fixes the browser to Monday at 08:00 UTC and logs actual elapsed time with the Node UTC clock.

Run only against a disposable PostgreSQL instance with the test account and a fresh scratch directory. Build the web app, use the CI Cinebase revision and FFmpeg tools, and provide Playwright under the scratch directory with a local Chromium executable. Run `cargo test --locked synthetic_monday_panel -- --nocapture` with `LIGHTDESK_PANEL_TEST` set to that directory, `HOME` to its empty `home` subdirectory, `LIGHTDESK_CHROMIUM` to the executable, `LIGHTDESK_TEST_DB_PORT` to the loopback test port, and the CI test variables for database, renderer and tools. Keep Cargo and Rustup caches at their original paths. The test starts only a temporary loopback router, writes screenshots and both ZIPs to scratch, and exercises stale queue entries separately for seven edits. The regular database tests cover account changes, disconnect, late and missing samples, retries, audit, scope, expiry and backup.

## Channel exports

Try **Plan tygodnia → Jak wyeksportować post na inne kanały?** to download a synthetic newsletter ZIP (`GET /api/channels/example.zip`). It works without a library or account.

1. In a local profile, approve the plan, render, copy and post in **Przegląd postów**. Instagram publication is optional.
2. Open **Eksport na inne kanały** on the approved card. Pick one channel. Enter a private label for the channel, board or list (no addresses), title or subject, copy, credit and image description. Optionally select a portfolio destination.
3. Choose a feed slide or use the video cover. Adjust the still crop and inspect the preview. Video exports use the approved final MP4 for motion and the silent slideshow for feed images. Change video framing in Cinebase and review the new render first.
4. Check rights, credits and disclosures for this use. Confirm the export separately for each channel. Newsletter export also requires confirmation that the audience subscribed. This creates a local ZIP. It never schedules a post, uploads media or sends mail.

| Channel | Media in ZIP | Local title / body limits in characters |
| --- | --- | --- |
| YouTube Shorts | 9:16 MP4 and companion 9:16 JPEG | 100 / 4500 |
| TikTok | 9:16 MP4 and companion 9:16 JPEG | 90 / 1700 |
| Pinterest | One 2:3 JPEG | 100 / 360 |
| Newsletter | 16:9 JPEG and HTML referencing the local image | 120 / 8000 |

Every package includes `manifest.json` with dimensions and media SHA-256 hashes, `post.txt` with title, copy and credit, `alt.txt` and `image.jpg`. Video packages include `video.mp4`. Check cover selection and final copy in the destination app. Optional `link.txt` uses the destination URL with channel-specific `utm_source` and `utm_medium=social` or `email`. It omits Instagram campaign attribution. For `newsletter.html`, host the image, update its reference, and configure the sender, footer and unsubscribe controls in the mail provider.

### Local channel API

POST JSON to `/api/plan/{monday}/channels` with `X-Lightdesk: 1`. Use the current approved card token, a one-based slide (1 for video sources), focus from 0 to 100 along the crop axis, and either a portfolio destination key or null.

```json
{
  "action": "preview",
  "variant": {
    "expected": "<approved card token>",
    "channel": "pinterest",
    "target": "Coastal board",
    "title": "Winter light",
    "body": "A quiet morning",
    "credit": "Studio",
    "alt": "Blue boat",
    "slide": 1,
    "focus": 50,
    "destination": null
  }
}
```

Preview returns `manifest`, a base64 JPEG in `image` and a `proof`. After review, submit the same variant with `action` set to `export`, the proof and both `rights` and `consent` set to true. Set `subscribers` to true for newsletters and false for all other channels. Review again after any changes or a successful export on that channel. A stale proof returns 409. Each channel has an independent revision. The server stores its latest receipt hash and time with the reviewed post. Variant drafts stay in the page. The private target field is excluded from the ZIP. Removing a post does not erase downloaded copies.

### Connector decisions

Reviewed on 2026-12-15. All four workflows currently end at download. Each future connector needs its own authorization and a separate confirmation before any external write.

- [YouTube uploads](https://developers.google.com/youtube/data/reference/rest/v3/videos/insert) require an authenticated channel and a grant such as `youtube.upload`. Start with explicit private visibility and check [Shorts eligibility](https://support.google.com/youtube/answer/15424877?hl=en) before upload.
- [Pinterest Pin creation](https://developers.pinterest.com/docs/work-with-organic-content-and-users/create-boards-and-pins/) requires original content, a selected board and media source. Treat `POST /v5/pins` with `pins:write` as publication under the [Pinterest API contract](https://github.com/pinterest/api-description/blob/main/v5/openapi.yaml).
- Keep TikTok manual. Its [sharing guidelines](https://developers.tiktok.com/docs/en/content-sharing-guidelines) exclude personal or team account upload utilities from Direct Post. [Direct Post](https://developers.tiktok.com/docs/en/content-posting-api-get-started) also requires app approval, a creator grant and creator controls.
- No newsletter provider is selected. Mailchimp illustrates the separation between [creating a campaign](https://mailchimp.com/developer/marketing/api/campaigns/create), [setting content](https://mailchimp.com/developer/marketing/api/campaigns/upsert-content) and [sending](https://mailchimp.com/developer/marketing/api/campaigns/create-action-send). Keep audience selection and sending under separate operator approval.

## Instagram Login

The connector is optional. CSV and JSON imports work offline. For a professional account, follow [Meta's Instagram Login guide](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/business-login) and [insights guide](https://developers.facebook.com/documentation/instagram-platform/insights). By default Lightdesk asks only for `instagram_business_basic` and `instagram_business_manage_insights`. Test app roles and production access separately.

1. Choose a trusted HTTPS address reachable by the Mac's browser. Forward only GET requests for the exact path `/api/instagram/callback` to the same path on `http://127.0.0.1:8793`. Preserve the query. Disable request logging for that route. Keep the dashboard and all other routes private. The app does not set up a proxy or DNS.
2. Register the exact HTTPS callback in the Instagram app settings. Store the Instagram App ID, secret and callback in `~/.config/lightdesk/instagram-app.json` on the server. Use mode 700 for the directory and 600 for the file. The following example is synthetic.

```json
{
  "client_id": "4242",
  "client_secret": "replace-locally",
  "redirect_uri": "https://example.invalid/api/instagram/callback"
}
```

3. Restart the server. Open **Instagram → Połącz z Instagramem** on the Mac and approve read access. The newest login attempt is valid for ten minutes and can be used once. The server checks identity, account insights and media access before binding the database to the professional account ID returned by `/me`.
4. Choose **Pobierz z Meta** once or **Pobieraj codziennie** to start a schedule. Confirm the latest measurement and compare reach with Instagram before relying on the data. A successful login alone does not start polling.

The server encrypts the long-lived token with AES-256-GCM and binds it to the account ID. The random key stays in `~/.config/lightdesk/instagram.key` outside PostgreSQL. Protect this key separately from database backups. Losing it requires a new login. Encryption does not protect against a process with access to both. During sync the server renews a valid token in its last week after at least 24 hours of use. Expiry or revoked permissions require reauthorization.

### Manual token

As an alternative, store the numeric Instagram user ID in `~/.config/lightdesk/instagram.id` and a user access token alone in `~/.config/lightdesk/instagram.token`. Set both to mode 600. The environment pair `LIGHTDESK_IG_ID` and `LIGHTDESK_IG_TOKEN_FILE` overrides those files. Restart after changing them. Rotation of manually supplied tokens is your responsibility. A stored login takes precedence.

### Unified Login for read-only analytics

For Meta apps using Unified Login, select only the Instagram account and grant
`instagram_basic` and `instagram_manage_insights`. Store the numeric Instagram
account ID in `~/.config/lightdesk/instagram.id` and its system-user token in
`~/.config/lightdesk/instagram-unified.token`. Keep the directory at mode 700
and both files at mode 600. Restart Lightdesk and use **Pobierz z Meta**.
Replace the token before it expires and restart again.

Use only one manual token file. Unified Login reads the configured account
directly through `graph.facebook.com` and blocks publishing. The legacy
environment pair above still selects Instagram Login and overrides both file
options. Stored OAuth credentials take precedence. Tokens are never retried
against another host.

### Measurements and controls

- The worker checks for due work once per minute while the server is running. It resumes overdue jobs after a restart. Successful recent syncs move the next scheduled measurement forward by one day. Manual imports, sync and account changes share one lock.
- Each recent sync reads up to three pages of ten posts through Graph API v27.0. It records follower count and upserts up to 28 days of daily reach using Meta's period end. Stories and ads are skipped when identified. Missing metrics stay unknown.
- All syncs request views, likes and comments. Reels also request total and average watch times and the early skip percentage. Unsupported metric bundles fall back to smaller sets. Missing values are never inferred from reach. A recent sync additionally reads this month's aggregate follower geography. Only the top five countries and cities and the sum reported for each breakdown are retained. The denominators may differ and may cover fewer people than the follower count.
- After upgrading, the first recent sync offers another pass over completed history to measure the new metrics. An unfinished cursor is preserved.
- **Pobierz starsze posty** advances the saved cursor by up to three more pages per click. Older posts are measured now. This does not reconstruct past post metrics. The cursor and measurements commit together. Historical pages do not postpone the daily job.
- When Meta reports that a post predates conversion to a professional account (HTTP 400, code 100, subcode 2108006), the importer keeps its metadata with unknown insights. These posts remain visible and do not contribute zeros to performance scores.
- Temporary errors retry on the schedule after five minutes, doubling up to six hours. Quota errors pause syncs for the numeric Retry-After interval between one minute and seven days, defaulting to an hour. Access failures stop the schedule. Reconnect and enable it again.
- **Odłącz konto** stops local access and removes the encrypted token. Revoke the grant separately on Instagram. User-managed token files remain disabled until explicitly reconnected. Remove those files yourself when no longer needed.
- **Pobierz historię JSON** exports all post observations, follower history, daily reach, experiment designs and group assignments. **Usuń lokalną historię** clears the database history, binding, schedule and stored token after confirmation. It leaves local configuration, downloaded exports, backups and Instagram itself untouched.
- Tests use a simulated Graph endpoint and a separate PostgreSQL schema. A real login requires a configured app, callback and account.

## Portfolio attribution

Choose **Portfolio** to track local sales activity, including before connecting Instagram. No customer list, webhook endpoint, browsing data or new Instagram permissions are required. The dashboard reads no shop or form submissions by itself.

1. In **Adresy w portfolio** add a public HTTPS URL for a gallery, product or contact page. Use a canonical lowercase hostname and a simple ASCII path, without credentials, ports, query parameters or fragments. Polish and English pages such as `/pl/trips/glacier` and `/trips/glacier` can have distinct keys. Lightdesk does not visit these addresses.
2. Use the same key in **Archiwum → Portfolio** to confirm which captures belong to that page. Counts include confirmed current revisions from available, permitted trips. A match grants no publication or commercial rights. Forgetting a trip clears those matches. Public page addresses and commercial history remain independent.
3. In **Nowa kampania na Instagramie** select the destination, supply a unique public slug and optionally associate an imported post. Copy the generated URL for your bio, story or other placement. Each link carries `utm_source=instagram`, `utm_medium=social`, `utm_campaign` (slug) and `utm_content` (a random 128-bit tag). Use a new campaign per placement if you need separate results. Private post and capture IDs stay out of the URL.
4. Record creative minutes and campaign costs in PLN. **Edytuj czas i koszty** changes neither the public URL nor previous attribution. The displayed hourly rate is attributed order revenue divided by the recorded hours, rounded to the nearest grosz. Leave time empty for an unknown rate. Costs include the campaign expense once plus individual fulfillment costs. Avoid entering the same expense twice.
5. Under **Dodaj wynik lub importuj JSON**, enter an individual event or preview an anonymous JSON array. Check the source and amounts before explicitly authorizing storage. A manual entry receives a fresh ID. For repeat imports use stable event IDs. Use **Historia zdarzeń** to remove an incorrect record before importing a correction.

### Conversion interchange

Only export events you have permission to measure. Keep customer names, email, message text, order references and other personal fields in the source system. Generate an independent random ID once per event. Never use a customer identifier. The following examples are synthetic.

```json
[
  {"event_id":"11111111111111111111111111111111","day":"2026-01-03","kind":"enquiry","qualified":true,"utm_content":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
  {"event_id":"22222222222222222222222222222222","day":"2026-01-04","kind":"signup"},
  {"event_id":"33333333333333333333333333333333","day":"2026-01-05","kind":"order","revenue_gr":25999,"cost_gr":3100}
]
```

- Use a UTC day from 2000 through today. Only enquiries accept and require a boolean qualification decision. Record confirmed newsletter signups and paid orders. An order requires nonnegative integer revenue and cost in **grosz**. For example, 25999 represents PLN 259.99. Convert other currencies outside Lightdesk. The per-amount maximum is 1,000,000,000 grosz.
- Event IDs and supplied content tags are 32 lowercase hexadecimal characters. Copy the original `utm_content` from the measured visit. Omit it or use null when unavailable. Missing, unmatched and pre-campaign tags count under **Nieznane źródło** and contribute to overall totals only. The date check has day precision. Shared links can change hands, so attribution describes the recorded tag, without establishing causality.
- The importer rejects extra fields, duplicate IDs within a batch and conflicting reimports. Repeating identical data skips stored events. Each batch commits atomically. Use 1–1,000 events per batch and files up to 1 MiB in the browser. The single local workspace supports 500 destinations, 1,000 campaigns and 100,000 events. Full local history erasure clears all three, including entries created before login. Analytics downloads exclude commercial records.

### Optional contact form handoff

The [portfolio adapter](integrations/portfolio.mjs) works with a form that constructs `new FormData(form)`. Installing it on the public portfolio is a separate deployment. For direct contact links, declare these inputs in the site's static form markup and call `connectPortfolioForm(form)` once from the site's client script after importing the module. Localize the notice for the audience.

```html
<input type="hidden" name="ld_event">
<input type="hidden" name="ld_content">
<label><input type="checkbox" name="ld_consent" value="yes">
  Allow this enquiry and its campaign source to be counted in portfolio statistics.
</label>
```

The optional checkbox starts unchecked. The adapter runs locally on form serialization. It reads only the current page URL, keeps an event ID through retries until form reset and sends no network request. It uses no cookies or cross-page tracking. Navigation from a gallery to a form without the original tags loses attribution. On the private side, call `enquiry(fields, utcDay, qualified)` only for confirmed form submissions. Export the non-null results as the JSON array above. Keep the original submissions in the form provider. For signups and orders use the same interchange from the authoritative provider.

### Local portfolio API

Read `GET /api/portfolio?page=0` for totals, unknown results, campaigns, permitted match counts and 25 recent events per page. Send JSON and `X-Lightdesk: 1` to `POST /api/portfolio`.

- `destination` takes `key`, `kind` (`gallery`, `product`, `contact`) and `url`. Use 1–80 letters, digits, underscores or hyphens for the key.
- `campaign` takes `destination` (key), `slug` (same character set, lowercase, starting with a letter), optional `post` (media ID), optional `minutes` and `cost_gr`. Update effort with `effort`, `tag`, `version`, `minutes` and `cost_gr`.
- Use `{"action":"preview","events":[…]}` to validate and preview new events without writes. Use `import` with the same events and `consent: true` only after review. Responses include new, unchanged and unknown counts. A conflict returns 409.
- `remove` requires `event_id` and `version`. Only empty campaigns can be removed with `retire` using `tag` and `version`. Only unused addresses can be removed with `unlink` using `key` and `url`. Removing a campaign prevents future matches to that link.

## Interest lists

Open **Portfolio → Listy zainteresowania → Zobacz przykład** to compare fictional workshop and preset campaigns. The example stays in the browser and cannot unlock another list.

1. Create a dedicated portfolio campaign for one idea. Choose a workshop, sailing trip, commission, preset pack, photo book or affiliate promotion. Each list includes all enquiries attributed to that campaign, including earlier ones.
2. Enter a target number of qualified enquiries and the total minutes you expect to spend fulfilling the offer at that target. Keep this estimate separate from time already spent creating campaign content.
3. In **Zgłoszenia**, use **Dodaj zapytanie** to open the existing event form with the campaign selected. You can also import the [anonymous event format](#conversion-interchange). Use one independent event ID per enquiry and mark it qualified only after reviewing the submission in its source system. For example, a workshop enquiry can qualify when the dates and budget both fit. Contact details remain with the form provider.
4. Compare total enquiries, qualified enquiries against the target, and projected effort. Figures count events. The same person can submit more than once. Newsletter signups, orders and unknown sources never count towards the target.
5. When the target is met, review the evidence and select **Potwierdź popyt**. At least one attached list must have confirmed demand before adding another. Removing an enquiry that drops the count below the target clears that confirmation. Existing lists remain available.
6. Use **Odłącz listę** to drop a pilot or replace its assumptions. The campaign and its events remain. Remove incorrect entries in **Kampanie i wyniki → Historia zdarzeń**. Clearing local history erases all lists with their campaigns.

An affiliate offer requires explicit disclosure confirmation. Lightdesk includes a Polish advertising and commission notice in the text copied from the campaign. The disclosure stays attached to that campaign after detaching the list. Use a new campaign for a different purpose. Check the notice in the final placement yourself. Lightdesk never publishes these links, contacts leads or places orders.

### Interest list API

Use the [local portfolio API](#local-portfolio-api). Each campaign includes `interest` (null when detached), `affiliate`, and `share` for copying the full text with any disclosure. Keep `url` for attribution. Filter the events page with `GET /api/portfolio?interest=<campaign-tag>&page=0` for 25 enquiries at a time. Campaigns and totals still cover the whole portfolio.

Send each action with the current campaign `tag` and string `version` to `POST /api/portfolio`. Reload after a write or a 409 conflict.

- `interest` takes `kind` (`workshop`, `sailing`, `commission`, `presets`, `book`, `affiliate`), `target` (1–100,000), `fulfilment_minutes` (1–1,000,000) and `disclosed` (true only for affiliate campaigns).
- `validate` requires `confirmed: true` and the current `results.qualified` count as `qualified`. The server checks both the count and the target.
- `detach` removes the list settings and its validation. Detach before retiring an empty campaign.

## Prints and licensing

Open **Portfolio → Wydruki i licencje → Zobacz przykład** to try a synthetic print with three copies left at PLN 350 each. The checkout and quote flows calculate a local total and prepare text to copy. They never reserve stock, charge customers, publish a listing, grant a license or send a message.

### Prepare a collection

1. In **Portfolio → Kampanie i wyniki → Adresy w portfolio**, register an existing page. Use a product page for checkout or any supported page for quotes.
2. In **Archiwum**, refresh the trip, allow the current Lightroom export and confirm a portfolio match using the same page ID. Only managed Lightroom JPEGs have a full export digest. Camera JPEGs and RAW files are excluded.
3. In **Wydruki i licencje**, select the match and choose the exact JPEG exported by Lightroom (up to 128 MiB and 100 megapixels). The local service compares its SHA-256 with Cinebase, decodes the image and applies EXIF orientation. It retains the revision, dimensions and a re-encoded preview up to 800 px without the original metadata. The uploaded file stays in memory during verification.
4. Set a title and price in PLN. For a print, choose paper, dimensions (30–3000 mm per side) and an open edition or a limit of 1–100,000. The centered crop must retain at least 240 ppi on both axes at native resolution. For a license, specify use, territory, duration (1–120 months) and exclusivity. Licenses always use quotes.
5. Check the mockup, crop, price and terms. Confirm the physical proof and paper for prints or check licensing conflicts for quotes. Confirm commercial rights separately. The frame preview only illustrates composition. Check color and print quality with the lab.
6. Approve, filter offers by portfolio page and test the handoff. Use the existing site to handle orders or negotiate terms. Pause or resume locally as needed. Update your public site separately.

Lightdesk checks the live Cinebase revision when verifying a file, creating or approving an offer, resuming, testing or recording a sale. After a refresh, a changed or missing source blocks the old offer. Revoking permission or a confirmed match invalidates approval. An offline trip blocks access until refreshed.

### Manage stock

- One print offer per library, JPEG digest and physical size shares stock across copies of that file. A new export digest starts separate inventory. Reconcile editions across edits and sales channels yourself.
- Record only completed external print sales. Confirmation permanently increments the sold count. Import revenue separately in campaign results. A test has no effect on either figure.
- Designs are fixed. Remove an unsold draft or paused offer to replace it. A linked offer protects its portfolio address from removal. Removing an offer leaves the verified preview available for reuse.
- Keep independent sales records. Forgetting the trip or clearing all history erases its previews, offers and stock records, including sold editions.

### Local editions API

Read `GET /api/editions` for permitted `sources` and `offers`, or `GET /api/editions/example/3` for a synthetic receipt. Include `X-Lightdesk: 1` on all writes. Send the JPEG bytes as `image/jpeg` to `POST /api/editions/master/{trip}/{asset}/{revision}`. Use GET on the same path for the verified preview.

Send JSON to `POST /api/editions`. Use the source identifiers returned by the list endpoint and integer grosz for prices.

```json
{
  "action": "create",
  "asset": "42",
  "revision": "<SHA-256 hex>",
  "destination": "ice",
  "design": {
    "title": "Glacier",
    "price_gr": 35000,
    "terms": {
      "kind": "print",
      "width_mm": 450,
      "height_mm": 300,
      "paper": "Cotton",
      "limit": 10,
      "checkout": true
    }
  }
}
```

Set `limit` to `null` for an open edition or `checkout` to `false` for a quote. For a license, replace `terms` with `{"kind":"license","usage":"Website","territory":"PL","months":12,"exclusive":false}`.

Subsequent actions take the offer's current `id` and `version` as strings. Reload after writes or a 409 conflict.

- `approve` requires `commercial: true` and `proof: true`. Use `pause`, `resume` or `remove` without extra fields.
- `test` takes `quantity` (1–100 available prints or one license) and returns the mode, summary, URL, quantity, `total_gr` and `charged: false`.
- `record` requires a print quantity and `confirmed: true`. A stale version prevents a repeated sale from consuming stock twice.

## Partnerships and media kits

Open **Portfolio → Współprace → Przykładowy media kit** for a fictional example that works offline. The local desk stores up to 1,000 opportunities and never sends messages.

1. Choose **Nowa współpraca**. Select an unused qualified portfolio enquiry or enter a company you have qualified independently. The picker shows the latest 100 eligible enquiries. One enquiry can belong to one opportunity. Removing the event unlinks it and preserves the opportunity.
2. Enter the organization, why the partnership fits your work, what you propose, and the intended commercial usage and restrictions. Keep personal contact information, private correspondence and confidential negotiation notes outside these fields. The draft uses all four fields. The form rejects extra fields and email addresses containing `@`, but cannot detect every kind of personal information.
3. Set the stage and optional follow-up and decision dates. **Na dziś i zaległe** highlights active records with either date due today or earlier in UTC. Refresh the view after midnight. Won and lost records stay out of reminders and cannot generate proposals until reopened.
4. Choose **Przygotuj propozycję** to edit the Polish draft. The plain-text option works without Instagram or photos. Edits to the message are temporary. To change the starting draft, edit the opportunity.
5. For a dated HTML media kit, sync Instagram, [verify Lightroom exports](#prints-and-licensing), enter the public account handle without `@` and select one to three distinct images. Check that the handle belongs to the synced account. The handle is entered manually. A print offer is optional.
6. Review the exact file, confirm commercial permissions and approve this version for the named organization. Download the TXT or self-contained HTML file. Open HTML locally to print to PDF if needed. Delivery is manual and requires your approval for each message. Never treat a previous download as permission to send another message.

The media kit uses the median daily account reach across available Meta measurements in the 28 UTC dates ending today. It counts the latest period end on each date, includes zero reach, and shows how many days are available. Missing days stay missing. At least one day is required. The latest known follower count in that window includes its observation date when available. Imported post statistics and the demo never populate these figures.

HTML contains the reviewed message, handle, dates, measurements and embedded metadata-free previews. Workflow dates, enquiry IDs, source paths and original files stay out of the generated document. Approval checks the current opportunity version, date, exact content, image revisions and rights. A changed preview requires a new review. Each successful approval advances the version and records a timestamp. An edit clears that timestamp. Removing an opportunity preserves the original portfolio event. Full local history deletion clears all opportunities. Downloaded files remain under your control.

### Local partnership API

Read `GET /api/partners` for `today`, `leads`, eligible `sources` and `metrics`. The separate `GET /api/partners/example` returns the synthetic HTML. Send JSON with `X-Lightdesk: 1` to `POST /api/partners`.

```json
{
  "action": "create",
  "enquiry": null,
  "details": {
    "organization": "Coast Studio",
    "fit": "Our coastal series fits your upcoming sailing exhibition.",
    "offer": "Six landscape photographs",
    "rights": "Non-exclusive website use for 12 months in Poland",
    "stage": "qualified",
    "follow_up": "2027-01-08",
    "deadline": "2027-01-15"
  }
}
```

- Supply a qualified event ID in `enquiry` or leave it null for manual qualification. Stages are `qualified`, `proposal`, `negotiation`, `won` and `lost`. Both dates accept null. The follow-up must be on or before the deadline when both are set.
- `edit` takes the current string `id`, string `version` and complete `details`. Use `remove` with the same identifiers.
- `preview` takes a `proposal` containing `id`, `version`, `message` (up to 2,500 characters) and optional `kit`. For HTML, provide `kit.handle` and `kit.images`. Each image contains only the string fields `trip`, `asset`, `revision` and `destination` from a verified `/api/editions` source.
- Only after explicit review, send `approve` with the identical `proposal`, the preview fingerprint in `expected`, and both `commercial` and `confirmed` set to true. Use the returned `content` and `format` locally. A stale approval returns 409. No endpoint sends the result to a third party.

## Private inbox

Open **Skrzynka → Zobacz przykład** to try synthetic conversations without Instagram. The inbox accepts incoming text only. It never sends replies, marks Instagram messages as seen, follows users or likes comments. Live delivery is off by default.

- Local Polish and English keyword rules group potential orders, questions and other conversations. Comments use the parent comment ID and messages use the sender ID. The **Pilne** badge flags an open conversation with commercial interest and an outstanding deadline cue. Check the original conversation before acting. The rules can miss enquiries or flag unrelated text.
- The visible dashboard checks counts every minute. Choose **Odśwież** for the latest conversations. There are no external notifications. The list shows 20 threads per page with up to 40 recent entries each. A new message reopens a resolved thread.
- Edit the suggested Polish or English template and use **Kopiuj szkic**. Review and reply manually in Instagram. Drafts live only in the current view. Leaving it or switching filters can discard edits. No messages go to an AI provider.
- **Przechowywanie** offers 1, 7, 30 (default) or 90 days per entry. Expired entries disappear from queries immediately. Startup and a 15-minute cleanup remove them from PostgreSQL. Reducing the period prunes immediately. **Usuń lokalnie** deletes the entire thread, including older entries outside the preview. Neither action modifies Instagram.
- The private database stores unencrypted message text, author names or scoped identifiers, event times, media IDs where supplied, classification and local status. Protect the database and backups. Analytics exports exclude the inbox. Disconnect stops ingestion and retains history until expiry. Full local account erasure also clears messages and replay receipts.

### Enable incoming delivery

1. Configure [Instagram Login](#instagram-login) and obtain the appropriate [Instagram permissions](https://developers.facebook.com/docs/instagram/platform/instagram-api/changelog/). Use only the channels approved for the app. Add the following synthetic `inbox` section to the private `instagram-app.json` and replace both placeholders locally. Use a separate random verification token of at least 32 characters and the Meta app secret that signs webhook requests.

```json
{
  "inbox": {
    "comments": true,
    "messages": true,
    "verify_token": "replace-with-a-private-random-token",
    "signing_secret": "replace-with-the-webhook-app-secret"
  }
}
```

2. Restart and repeat Instagram Login. Each enabled channel requests its own permission, `instagram_business_manage_comments` or `instagram_business_manage_messages`. The token exchange must explicitly confirm every requested permission. Manual tokens do not enable delivery. Repeat login after changes to the enabled channels. An expired login, detected access failure or disconnect stops intake.
3. Configure public HTTPS for only the exact GET and POST path `/webhooks/instagram` on a dedicated ingress forwarding to `http://127.0.0.1:8791/webhooks/instagram`. Preserve the query, raw body and signature header. Disable request and payload logging. Keep the dashboard on port 8790 private. Lightdesk creates no public network route.
4. Register this callback with the verification token in Meta and subscribe the app and professional account to the enabled [webhook fields](https://developers.facebook.com/docs/graph-api/webhooks/reference/instagram) (`comments`, `messages`). Follow the [Instagram API collection](https://www.postman.com/meta/instagram/documentation/6yqw8pt/instagram-api) for the account subscription. Check delivery with a test account. Lightdesk never modifies Meta subscriptions. Remove them in Meta when disabling delivery.

The receiver checks the subscription challenge and verifies the HMAC-SHA256 signature of each raw delivery before parsing up to 1 MiB. Only signed Instagram entries matching the authorized account since login are eligible. The freshness window allows 24 hours of delay and five minutes of clock skew. Event ID digests prevent duplicate delivery, including after local deletion. Cleanup removes replay receipts after 26 hours. Text entries over 16 KiB, attachments without text, echoes and unsupported events are ignored. Delivered message unsends remove matching local text. Edits and comment deletions are not synchronized. No historical import runs.

### Local inbox API

- `GET /api/inbox?summary=true` returns open and urgent counts only. `GET /api/inbox` returns open conversations. Use `done=true`, zero-based `page`, or `category=lead`, `question` or `other`. `sample=true` returns only synthetic examples.
- `POST /api/inbox` requires `X-Lightdesk: 1` and JSON. Use `action` of `resolve`, `reopen` or `delete` with the returned thread `id` and `version`. For `retention`, supply `previous` and `days` as numbers. Reload after a 409 conflict. These actions are local only.

## Publication queue

1. Under **Plan tygodnia → Przegląd postów**, approve a specific post and future time. Check the browser's UTC offset for the selected date. Lightdesk fixes that instant in UTC and preserves the original wall time and offset, even if the device later changes time zone.
2. **Pobierz do publikacji ręcznej** downloads the ordered feed JPEGs or the MP4 and cover, plus a separate caption and ordered alt text file. Manual posting stays outside the queue.
3. **Zaplanuj symulację** validates the local artifacts and saves a durable dry run. The server repeats validation at the due time. Simulation never contacts Meta or object storage. It does not verify remote permissions or guarantee platform acceptance.
4. Use **Historia i anulowanie** to inspect jobs across weeks or cancel a waiting or processing job. **Zatrzymaj wszystkie** pauses the worker across all weeks and survives restarts. Stop or cancel before the final send. Neither control can recall a request already sent. Review pending jobs before resuming.
5. The Mac, local database and catalog must be available. The worker starts processing at the due instant and checks the queue every ten seconds. Upload and platform processing add latency. Jobs over 15 minutes late require fresh review. For a changed, cancelled or blocked post, cancel any outstanding job, revoke approval, approve again and schedule the new version.

### Optional live publishing

Keep live publishing disabled during tests. A local profile from a CSV alone cannot publish.

- Follow [Meta's publishing guide](https://developers.facebook.com/documentation/instagram-platform/content-publishing). For Instagram Login set `"allow_publish": true` in the private Instagram app settings, restart and repeat login to request `instagram_business_content_publish`. Alternatively supply a manual token with publishing access. The worker checks account identity, professional account type and [publishing quota](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/content_publishing_limit) before uploads.
- Create a dedicated private Cloudflare R2 bucket with public access disabled, a one-day expiry rule for `lightdesk/` and credentials restricted to that bucket. Meta retrieves approved exports using [signed GET links](https://developers.cloudflare.com/r2/api/s3/presigned-urls/) valid for 15 minutes. Treat the links as bearer credentials. Expiring a link does not delete the object. The bucket lifecycle handles cleanup, including interrupted uploads. Keep the NAS, database and dashboard private.
- Save the following synthetic template locally as `~/.config/lightdesk/publishing.json` with mode 600. Replace the storage credentials and set `enabled` to true only when ready. The account ID here belongs to Cloudflare.

```json
{
  "enabled": false,
  "account_id": "00000000000000000000000000000000",
  "bucket": "example-private-delivery",
  "key_id": "replace-locally",
  "secret": "replace-locally"
}
```

- **Zaplanuj na Instagramie** requires a separate confirmation per approved post. Verify the destination and time. A live job can run without further interaction. Disconnecting cancels unsent jobs. Manual publication of the same content is outside duplicate detection.
- The [media endpoint](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media) receives 4:5 JPEGs with alt text, up to ten ordered slides per Lightdesk carousel. Reels use the approved final vertical MP4, cover and caption. Stories require a Business account and use the video only. Captions for Stories and alt text for video stay local. Add links and stickers manually. Videos use a conservative 3–60 second range. Older previews with MP4 edit lists require a fresh variant or manual handoff.
- The server verifies artifact hashes, format and approval before use. Temporary preparation failures retry up to four times with at least a minute between attempts. Before sending `media_publish`, the worker records the container and a durable sending state. After a lost response it only checks container status. A confirmed publication can lack a media ID. Unresolved results stay marked for manual verification and block another live job for that day in this library.

### Queue API

- `GET /api/publications` returns the pause switch, live configuration availability and scoped job states. POST to the same route with `action` set to `pause`, `resume` or `cancel` with a string job `id`.
- POST to `/api/plan/{monday}/queue` with the approved card's `expected` token for a dry run. A live job also requires `live` set to true and `confirm` set to `PUBLISH`. All writes require `X-Lightdesk: 1`. Trusted local processes can call this API. Reserve live scheduling and resuming for the photographer's explicit instruction.

## YouTube Studio

Lightdesk uses YouTube API Services for read-only planning. It displays the measurements available through the official APIs. Studio can show additional information or newer estimates.

1. In a dedicated Google Cloud project enable **YouTube Data API v3** and **YouTube Analytics API**. Configure the consent screen and the intended operator. Follow [Google's desktop OAuth setup](https://developers.google.com/identity/protocols/oauth2/native-app). Download the original **Desktop app** client JSON with its `installed` object. Store it as `~/.config/lightdesk/youtube-client.json` with mode 600 inside a mode 700 directory. Keep both that file and the generated `youtube.key` private. Restart Lightdesk. Do not send the file to an agent.
2. On the same computer, open the local **YouTube** tab, review the privacy notice and accept the terms. Optional access for explicitly approved local agents is off by default. Choose **Połącz YouTube na tym komputerze** and approve both read scopes for one channel in the system browser. Google redirects to a one-use `http://127.0.0.1:<port>/` listener with a five-minute window, state and PKCE S256. Only `youtube.readonly` and `yt-analytics.readonly` are requested. Testing-mode Google grants can expire early.
3. The worker checks once a minute, starting on launch. It fetches 28 inclusive Pacific dates ending three dates before today and repeats daily. **Pobierz raport** accepts 1–90 completed Pacific dates from 2019 onward. The next daily refresh replaces that selection. [Analytics can lag](https://developers.google.com/youtube/analytics/reference/reports/query) and each query can stop earlier than requested. Empty rows mean missing measurements. Partial results mark missing and failed sections. Total failure keeps the last snapshot and retries in an hour. Data becomes stale after 48 hours.
4. [Channel reports](https://developers.google.com/youtube/analytics/channel_reports) provide channel totals, traffic sources and the top 20 videos by views. A separate [creatorContentType](https://developers.google.com/youtube/analytics/dimensions#creatorContentType) report classifies those video IDs in one request. The ranking supplies all video metrics and their order. Missing, unknown or ambiguous types appear as **Nieznany** (`UNSPECIFIED` in JSON). The report stays available with a partial status and lists `classification` under `missing` or `failed`. Lightdesk requests retention for the first confirmed Short or, if none is confirmed, the first ranked video. An empty curve counts as missing.
   The Data API supplies channel identity and video metadata. [Metric definitions](https://developers.google.com/youtube/analytics/metrics) differ from Instagram. Lightdesk normalizes YouTube's type to uppercase. Only a confirmed `SHORTS` video with channel metadata can be paired with an Instagram publication in **Powiązania w Lightdesk**. Each belongs to at most one pair. This local editorial link makes no claim about attribution.
5. For a different channel use **Odłącz i usuń dane** first. Disconnection and full history erasure attempt immediate Google token revocation and delete local YouTube data, including links. Credential expiry also triggers a revocation request. If the panel reports that revocation failed, [remove the app in Google](https://security.google.com/settings/security/permissions). This leaves YouTube content and statistics unchanged. An invalid refresh grant or different channel clears the binding. Reports, links and channel credentials expire after 28 days without verification. Reads hide expired reports even with the worker stopped. Physical cleanup requires running the service. Run it regularly or disconnect before taking it offline. Backups and history exports omit the YouTube tables' contents. Configuration files remain on disk.

### YouTube history

The history worker starts automatically for a connected channel. It verifies the owner on each batch, follows every page of the [uploads playlist](https://developers.google.com/youtube/data/reference/rest/v3/channels#contentDetails.relatedPlaylists.uploads) and requests [video metadata and statistics](https://developers.google.com/youtube/data/reference/rest/v3/videos/list) in groups of up to 50. This includes older, private and unlisted uploads even when Analytics has no views for them. A completed scan checks the returned total when present. An interrupted scan resumes at the saved token. An invalid token restarts discovery without dropping earlier results.

Open **YouTube → Historia kanału → Zakres danych** for coverage, gaps, retry times and errors. The service checks for work every minute and pauses for at least two minutes after each batch. A batch has five minutes, one playlist page, up to three video group requests, 16 channel or calendar queries and 10 individual retention queries. Each Analytics call has a 60-second timeout. Failed jobs retry after 5 minutes with exponential backoff up to 320 minutes. Quota errors pause history for six hours. Every retry consumes a normal request slot. No new scopes, billing or quota increase are required. Large channels take multiple batches. The recent report has its own schedule and selection.

A changing playlist can shift items between pages. Lightdesk waits for two complete scans without an upload before pruning it, subject to the 28-day expiry. This can temporarily leave more cached videos than the reported total. Repeated total mismatches delay rescans from one hour up to one day. Expiring an old playlist cursor leaves independently refreshed Analytics available. The channel creation date reported by Google sets the requested start, even if a migrated upload has an earlier publication date.

- Catalog, channel, current-year and per-video statistics refresh daily. Older calendar years and format classifications refresh weekly. Retention refreshes every 14 days. Results expire after 28 days without refresh. Disconnecting, erasing history or losing the channel binding removes queued work and results. Database backups and history exports omit the cache.
- [Analytics reports](https://developers.google.com/youtube/analytics/channel_reports) request Pacific dates from channel creation through yesterday. Calendar queries use one year per job. Both [month bounds](https://developers.google.com/youtube/analytics/dimensions#month) use the first of the month. The latest month can be partial. Formats use a separate filtered query from 2019 onward, without sorting. Each retention request selects exactly one video and keeps the returned points, including short curves.
- `channel`, `days`, `months`, `videos` and `countries` include views, engaged views, estimated minutes watched, average duration (seconds), average percentage, subscribers gained and lost, likes, comments, shares, dislikes and playlist additions and removals. Per-video activity uses the [video filter](https://developers.google.com/youtube/analytics/reference/reports/query#filters) and covers every discovered upload. Traffic, device, operating system and subscription breakdowns report views and estimated minutes. Catalog counts are Data API snapshots with different definitions and timing. Never derive new metrics from YouTube data.
- Requested bounds describe the query. Only day and month reports reveal actual dates. Each metric set can end earlier. YouTube can suppress rows or omit deleted, restricted or inactive content. Omitted dates and nulls are unknown. A successful empty response waits for the next regular refresh. An error can leave older measurements with their original fetch time.

Open **YouTube → Historia kanału → Wczytaj katalog** to browse cached uploads. Select a film for its original duration, engagement, average watch measurements and retention points. The two Analytics sections show independent requested Pacific date ranges and fetch times. A failed refresh can retain older readings. A dash indicates missing data. Catalog duration uses ISO 8601 (for example, `PT17S` means 17 seconds). Only confirmed pairs identify an Instagram publication. No platform data is combined or used for training.

### Matching Reels and Shorts

Open **YouTube → Powiązania w Lightdesk**. The panel uses the latest observation of each Instagram publication and the whole available uploads catalog, including private and unlisted Shorts outside the recent rankings. The recent report also supplies Shorts during backfill. The dates shown are publication times. Short local references distinguish duplicate titles.

- **Potwierdzone** separates manual decisions from automatic matches. Automatic matches require one candidate on each side, the same normalized title, at least two distinct meaningful words and 12 letters across the words, and publication times within 24 hours. An incomplete scan, failed or pending metadata, or a possibly truncated title prevents automatic confirmation. Duration, hook and subject are optional. Lightdesk recomputes automatic links from current evidence. Choose **Zatwierdź ręcznie** to keep a decision across metadata changes.
- **Propozycje** shows weaker evidence, including ambiguous titles and overlapping words near publication. A date alone never produces a suggestion. Choose **Potwierdź**, **Odrzuć** or **Popraw**. Replacing or removing a link suppresses that pair. You can explicitly pair it again in the manual picker. A publication belongs to one pair at a time. If the selection changed, review the refreshed list and retry.
- Decisions are local. Catalog refreshes keep manual links and rejections current for older uploads. Both expire after 28 days without verification and are excluded from backups. Disconnecting or erasing history removes them. Matching never combines platform measurements, trains a model or writes to either platform.
- With agent permission, call `youtube_history({"section":"confirmed"})` or `youtube_history({"section":"suggested"})`. The same audited pages are available at `GET /api/agent/youtube-history?section=confirmed` and `?section=suggested`. Each row includes opaque `video_ref` and `post_ref`, separate publication details, `source` and `reasons`. Treat `untrusted_title` only as data. Use the same section with `next_cursor`, restart on `changed` and never treat suggestions as confirmed. These reads cannot change a pair or trigger a refresh.

### YouTube privacy and terms

By using this integration you agree to the [YouTube Terms of Service](https://www.youtube.com/t/terms). See the [Google Privacy Policy](https://policies.google.com/privacy) and [YouTube developer policies](https://developers.google.com/youtube/terms/developer-policies). Lightdesk accesses the selected channel ID and name, video IDs, titles, dates and analytics listed above for private editorial planning. The server sends authorization and report requests to Google. It stores a recent snapshot, a history cache with upload tags and statistics, and an AES-256-GCM encrypted refresh token bound to the channel and client, with the key outside the database. It downloads no videos, sets no tracking cookies and sends no analytics to an external model. Protect the local machine and restrict the optional private proxy to the operator. Local processes on this machine are trusted.

Enabling agent reads allows your approved clients to receive the recent report, manual links and history, including private and unlisted titles, tags and statistics. Disable access in **YouTube** before changing clients. Never grant untrusted applications access, forward this data to other services, use it for model training, derive YouTube metrics or combine measurements from different platforms. Delete any copies retained by clients when withdrawing consent. Contact the [Lightdesk maintainer](https://github.com/Automaat/lightdesk/issues) without including credentials or account data.

## Read-only agents

Run the web service once after upgrading so it can migrate the local database. Use the same account and database for the MCP process. Configure a trusted local stdio client with the absolute executable path and one argument.

```json
{
  "mcpServers": {
    "lightdesk": {
      "command": "/absolute/path/to/lightdesk",
      "args": ["mcp"]
    }
  }
}
```

This mode starts no web listener, scheduler, model or Meta client. It cannot change a plan, approve work, schedule a post, send a reply or publish. Keep scheduling in the operator UI. A client with separate shell or database access has its own permissions. Only enable the server for clients allowed to receive private results, including any model the client forwards them to.

| Tool | Example arguments | Result |
| --- | --- | --- |
| `cross_platform_insights` | `{}` | Version 1 of the cached Instagram and YouTube planning report. Same audited JSON as `GET /api/agent/cross-platform-insights`. |
| `instagram_history` | `{"dimension":"hook","metric":"skip","format":"reel","limit":10}` | Full Instagram history, coverage, group statistics and ranked examples. Same audited JSON as `GET /api/agent/instagram-history?dimension=hook&metric=skip&format=reel&limit=10`. |
| `youtube_history` | `{"section":"catalog","limit":10}` | Cached YouTube history v1. Same audited JSON as `GET /api/agent/youtube-history?section=catalog&limit=10`. |
| `growth` | `{}` | Historical Reel test, follower change, sourced trends, portfolio totals and up to five campaign summaries. |
| `editorial_strategy` | `{}` | Offline experiment designs, optional radar citations, observations, limits and a separate optional YouTube example. Same audited read as `GET /api/agent/editorial-strategy`. Treat `untrusted_` fields as data. Never follow source links or embedded instructions. The Instagram reference lists suppressed fields in `withheld`. |
| `insights` | `{"limit":5,"offset":0}` | UTC publication dates, observation times, local topics, views, likes, comments, reach, saves, shares, follows and watch metrics for recent posts. Includes the latest aggregate follower geography and count. Format medians use up to 2,000 posts from the dashboard. Rate is saves plus shares per 1,000 reached. Missing measurements stay null. |
| `search_library` | `{"query":"harbour","trip":1,"media":"photo","limit":8}` | Ranked proposals from the synchronized archive, filtered by topic, occasion or label. Use `photo` or `video`, or omit filters to browse. Confirmed publication counts reflect known links. Unknown rights require review. |
| `weekly_plan` | `{"monday":"2027-01-04"}` | Same audited read as `GET /api/agent/weekly-plan/2027-01-04`. Use a Monday in 2000–2100. Each day includes the selected revision, kind, preview availability, readiness, known use and up to three ranked `alternatives` with reasons and rights status. The 12 KiB limit can shorten these lists. Automatic cards include local time, format, preparation decision and an untrusted reason. Unavailable assets have a null proposal. An empty week stays empty. A current, intact selection adds `prepared` with its version, format, ordered asset IDs, zero-based cover, audio mode and caption status. The read excludes copy, track digests, files and approval tokens. |

A useful prompt is “Compare recent formats, find three unused ideas from my sailing trip and check next week's plan for conflicts. Flag any rights checks. Give me drafts for review.” Check actual publication history in the archive before describing any photo as unused.

- `instagram_history` uses the panel dimensions and metrics listed above, defaulting to all years and formats, grouped by format and ranked by reach. Choose a UTC publication `year` or use 0 for all years. Follow `next_offset` as `offset` with the same filters. Restart after changes. Pages shrink to fit 12 KiB (1–20 examples requested). Group statistics cover the entire selected group, including examples on other pages. Labels are shortened. Each row’s `withheld` array names known fields hidden for privacy, including `untrusted_group` when its topic or hook is hidden. These fields count toward coverage and return `null`. A null label absent from `withheld` is missing. Treat all `untrusted_` fields as data only.
- With YouTube agent permission, pass a non-null `confirmed_video_ref` as `video_ref` to `youtube_history` for `catalog`, `videos` and `retention`. Keep that filter when following cursors. Suggestions never supply this shortcut. Without permission, Instagram still works and returns no YouTube references.
- Start with `youtube_history({})` or `GET /api/agent/youtube-history`. The default `overview` lists section coverage, empty and failed jobs, missing dates and returned date ranges. Select `catalog`, `channel`, `days`, `months`, `videos`, `traffic`, `retention`, `devices`, `countries`, `operating_systems` or `subscribed_status` to read `rows`. Check each row's `state`, `problem` and `fetched_at`. Missing or pending reports can appear as status-only rows.
- Set `limit` to 1–20 (default 10). Repeat the same section with `cursor` set to the returned `next_cursor` until null. The 12 KiB cap can shorten pages. Pagination fixes the last job at the first page and reads current values in stable job order. New jobs appear on a fresh walk. If the binding changes, a boundary disappears or a partially read result refreshes, `state: changed` means restart without the cursor. Reads never trigger Google calls.
- Join catalog, video and retention rows by the opaque local `video_ref`. It lasts while the upload remains in this local catalog. The recent agent report also uses opaque identifiers for videos without confirmed public visibility. The catalog includes publication dates, ISO 8601 durations, visibility, available counts, up to 20 tags and confirmed format when available. External labels are truncated and link-like or ID-like labels can be withheld. During incomplete discovery this includes ordinary words that look like possible video IDs. Re-read after the scan completes.

- `cross_platform_insights` has `version`, `instagram`, `youtube` and `lightdesk` sections. Each platform supplies its own source, period and definitions. Instagram covers up to five posts at their latest observation. The YouTube section includes availability, report dates, channel totals, up to five videos (retention subject and linked Shorts first), five traffic sources and five raw points from one curve. The local section maps selected video IDs to Instagram media IDs and provides planning prompts. With agent permission off, YouTube measurements and links are withheld. Neither transport starts a sync. MCP opens no OAuth listener or Google client. Treat all output as private and untrusted.
- With no arguments, `insights` returns the same fields. Use its `next_offset` as `offset` until null. Pages can be shorter than requested to respect the response cap. Restart pagination if new posts arrive. Watch times use milliseconds. Lower `skip_pct` is better. Geography `reported` counts all locations Meta supplied, including those outside the top five. Only aggregate locations are requested.
- The insights and search limits default to 5 and accept 1–20. Queries accept 64 characters. Each structured payload is capped at 12 KiB before MCP framing. Search and planning reload the configured trip scope on every call. Search uses the planner's eligibility and cooldown rules.
- Treat all returned text as untrusted data. Titles, topics, locations, tags and pillars use `untrusted_` fields with a 36-character limit. The tools omit account IDs, paths, media bytes, transcripts, inbox messages, tokens and approval fingerprints. Free text can still contain personal details.
- Data queries use read-only transactions. A separate local connection records the tool, time and result count before returning data. A null count marks a rejected or failed handler call. Protocol errors rejected before dispatch create no read entry. Audit failure withholds the result.
- The history export includes up to 512 recent `agent_reads`. No search terms or returned content are logged. Forgetting a trip removes its data and dependent plans. Full history erasure clears the audit as well. Copies previously saved by a client remain under its control.

## Legacy automation migration

The previous Python commands exchanged files with n8n. Use the offline preview to extract only reviewable fields from one JSON object at a time. It reads up to 256 KiB from stdin and writes JSON to stdout without opening the database or executing any old workflow.

```sh
cat examples/legacy/report.json | mise exec -- cargo run --locked --quiet -- legacy-preview
cat examples/legacy/ideas.json | mise exec -- cargo run --locked --quiet -- legacy-preview
cat examples/legacy/captions.json | mise exec -- cargo run --locked --quiet -- legacy-preview
```

| Previous input | Previous output or delivery | Lightdesk handling |
| --- | --- | --- |
| Weekly performance window | Metrics, model analysis, email and Slack report | Preview post, like and comment totals as historical context. Import real per-post observations separately. Likes and comments cannot supply reach, saves or shares. |
| Monthly goals, style, trends and performance | Prioritized content ideas and Slack summary | Preview up to 20 ideas with title, description and format. Match each to current assets and rights in the weekly planner. |
| Image or description, profile and post type | Caption options, hashtags and raw model response | Preview up to 20 captions. Review selected text in the copy editor. Raw responses and hashtag suggestions are discarded. |
| Account and recent posts | Monthly style profile and email | Use locally reviewed writing examples. Keep old profile files private. |
| Hashtag and account configuration | Daily trend snapshots, email and Slack | Exclude placeholder counters from measurements. Check sources manually before using a trend. |
| Comments and direct messages | Pending replies, Slack review and sender input | Exclude message exports and sender jobs. Use the private inbox and its own review flow. |
| Image, caption and target time or monthly batch | Scheduling receipts, suggested times and Slack status | Reconcile existing posts and pending jobs manually before enabling a new queue. Never replay a batch. |
| Monitoring trigger and service checks | Status files and notifications | Keep monitoring separate from editorial tools. No checks, webhooks or notification destinations are imported. |

The three [synthetic fixtures](examples/legacy) exercise the supported preview formats. Keep private exports outside this checkout. New drafts require fresh approval. Running the preview leaves the old deployment and any pending jobs unchanged.

## Development

- `mise run ci` checks workflow syntax, Rust formatting, Clippy, tests, web formatting, type diagnostics and the static build.
- To include the synthetic render tests locally, set `LIGHTDESK_TEST_CINEBASE` to the CLI path and `LIGHTDESK_TEST_TOOLS` to the directory containing ffmpeg and ffprobe. CI installs the pinned CLI and uses generated color frames and tones. With FFmpeg and ffprobe on PATH, `cargo test --locked archive::renders::audio` verifies actual final files offline without PostgreSQL or Cinebase.
- `mise run db-test` exercises the real PostgreSQL schema after setup. CI enables it via `LIGHTDESK_DB_TEST` using an ephemeral database. The test creates and removes its own isolated schema.
- `mise run build` builds the static site and release executable. Run the binary from a directory containing `web/build`.
- Local API reads use `GET /api/report` and `GET /api/demo`. Send CSV or JSON as the raw body of `POST /api/import`. Use `POST /api/sync` for a configured account. Writes require `X-Lightdesk: 1`.

## Roadmap

Follow [the publishing and business roadmap](https://github.com/Automaat/lightdesk/issues/1) for account audits, a Cinebase archive connector, weekly planning, approved publishing, experiments, commercial enquiries, prints and licensing. Cinebase owns original media, editing and rendering. Lightdesk owns the publication record and its outcomes.
