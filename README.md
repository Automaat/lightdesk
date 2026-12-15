# Lightdesk

[![CI](https://github.com/Automaat/lightdesk/actions/workflows/ci.yml/badge.svg)](https://github.com/Automaat/lightdesk/actions/workflows/ci.yml)

Lightdesk is a local Instagram analytics desk for photographers. Compare how often people save and share your work and choose a format to test next. This first release has no publishing, messaging or engagement actions.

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

## Import a snapshot

Download the [CSV template](examples/insights.csv) and replace every example row. An array of JSON objects with the same keys also works. This is a normalized interchange format, not a parser for arbitrary Instagram downloads. Keep identifiers as text in spreadsheets to avoid precision loss.

| Field | Meaning |
| --- | --- |
| `account_id`, `media_id` | Numeric strings from Instagram. The sample account ID 100 is reserved. |
| `published_at`, `observed_at` | Publication time and time of measurement, RFC 3339 with UTC offset. |
| `format` | `image`, `carousel`, `reel` or `video`. |
| `title` | A short, single-line label, up to 240 characters. |
| `reach`, `saves`, `shares` | Nonnegative counts. Leave unavailable fields blank in CSV or use null in JSON. |
| `follows`, `watch_ms` | Optional follows attributed to the post and total watch time in milliseconds. |
| `duration_s`, `caption_chars` | Optional positive whole video seconds and nonnegative caption character count. |
| `boosted` | Optional `true` for promoted or `false` for organic. Empty means unknown. |
| `audience`, `language`, `subject`, `hook` | Optional labels up to 80 characters each. Use consistent spelling across weeks. |

Older templates still work. Optional fields belong to each observation. To annotate an existing observation, reimport its complete row including the original account ID, post ID, timestamp and metrics.

- A batch contains at most 2,000 observations and 4 MiB. Validation precedes the transaction. Duplicate media/time pairs in one batch are rejected.
- The first successful import binds the database to one account. Use the same ID for Meta sync. A repeat measurement replaces its row. Later observations preserve the original history.
- The report uses the latest observation of each of the 2,000 most recent posts. Sums include available values. The format score is the median of 1,000 × (saves + shares) / reach per post. Posts missing any of these values or with zero reach are excluded from the score.

## Weekly audit

Choose **Raport tygodniowy** and a day in the publication week. In the demo, select **Język** and **Zapisania** to see a comparison with enough observations. Expand a row to inspect the supporting posts and their individual rates. The JSON download includes all dimensions, cohorts, denominators, separate account trends and the underlying matched posts. Keep it outside the checkout.

- Publication weeks run Monday through Sunday in UTC. The default is the latest full week for which even a late Sunday post has had 180 hours to mature. Compare it with the preceding 28 publication days. Older weeks remain selectable.
- For each post use the closest measurement to 168 hours of age, within 12 hours either way. Ties favor the earlier measurement. Exclude posts outside the window and report their count. A first sync of old posts cannot reconstruct day-seven measurements.
- Split organic, promoted and unknown distribution before comparing formats, audiences, languages, topics, caption sizes, openings, durations or six-hour UTC time slots. Labels describe the supplied observations. The audience label represents a target segment.
- Report median saves, shares and follows per 1,000 reached accounts and median seconds watched per reached account. Each metric has its own sample count. Missing values and unusable reach are excluded. Zero events count. Below three measurements per period the comparison is exploratory. Timing, topic, audience and paid distribution can still explain differences.
- Account figures compare the publication week with the previous week. Use the last known follower count within each week and the median daily reach by period end. Missing days stay missing. Account reach includes activity beyond the selected posts.
- Agents can read `GET /api/audit` for the latest eligible week or specify a Monday with `?week=2025-11-24`. Add `sample=true` to use only synthetic data. Reports are generated on demand. No email or external delivery is enabled.

Meta sync requests [feed follows and Reels total watch time](https://developers.facebook.com/documentation/instagram-platform/reference/instagram-media/insights) where supported and counts caption characters before shortening the title. An unsupported metric can fall back to the basic request. Distribution, audience, language, topic, opening and duration require supplied labels or values. Do not infer organic reach from a missing promotion flag.

## Instagram Login

The connector is optional. CSV and JSON imports work offline. For a professional account, follow [Meta's Instagram Login guide](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/business-login) and [insights guide](https://developers.facebook.com/documentation/instagram-platform/insights). Lightdesk asks for `instagram_business_basic` and `instagram_business_manage_insights` only. Test app roles and production access separately.

1. Choose a trusted HTTPS address reachable by the Mac's browser. Forward only GET requests for the exact path `/api/instagram/callback` to the same path on `http://127.0.0.1:8790`. Preserve the query and set the upstream Host to `127.0.0.1:8790`. Disable request logging for that route. Keep the dashboard and all other routes private. The app does not set up a proxy or DNS.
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

### Measurements and controls

- The worker checks for due work once per minute while the server is running. It resumes overdue jobs after a restart. Successful recent syncs move the next scheduled measurement forward by one day. Manual imports, sync and account changes share one lock.
- Each recent sync reads up to three pages of ten posts through Graph API v27.0. It records follower count and upserts up to 28 days of daily reach using Meta's period end. Stories and ads are skipped when identified. Missing metrics stay unknown.
- **Pobierz starsze posty** advances the saved cursor by up to three more pages per click. Older posts are measured now. This does not reconstruct past post metrics. The cursor and measurements commit together. Historical pages do not postpone the daily job.
- Temporary errors retry on the schedule after five minutes, doubling up to six hours. Quota errors pause syncs for the numeric Retry-After interval between one minute and seven days, defaulting to an hour. Access failures stop the schedule. Reconnect and enable it again.
- **Odłącz konto** stops local access and removes the encrypted token. Revoke the grant separately on Instagram. User-managed token files remain disabled until explicitly reconnected. Remove those files yourself when no longer needed.
- **Pobierz historię JSON** exports all post observations, follower history and daily reach. **Usuń lokalną historię** clears the database history, binding, schedule and stored token after confirmation. It leaves local configuration, downloaded exports, backups and Instagram itself untouched.
- Tests use a simulated Graph endpoint and a separate PostgreSQL schema. A real login requires a configured app, callback and account.

## Development

- `mise run ci` checks workflow syntax, Rust formatting, Clippy, tests, web formatting, type diagnostics and the static build.
- `mise run db-test` exercises the real PostgreSQL schema after setup. CI enables it via `LIGHTDESK_DB_TEST` using an ephemeral database. The test creates and removes its own isolated schema.
- `mise run build` builds the static site and release executable. Run the binary from a directory containing `web/build`.
- Local API reads use `GET /api/report` and `GET /api/demo`. Send CSV or JSON as the raw body of `POST /api/import`. Use `POST /api/sync` for a configured account. Writes require `X-Lightdesk: 1`.

## Roadmap

Follow [the publishing and business roadmap](https://github.com/Automaat/lightdesk/issues/1) for account audits, a Cinebase archive connector, weekly planning, approved publishing, experiments, commercial enquiries, prints and licensing. Cinebase owns original media, editing and rendering. Lightdesk owns the publication record and its outcomes.
