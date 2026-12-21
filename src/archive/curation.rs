use super::{App, Error, Extension, Json, Path, Reply, Scope, State, Value, authorized, json};
use axum::extract::Query;
use chrono::{DateTime, Datelike, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Edit {
    asset: String,
    revision: String,
    version: i32,
    disposition: String,
    topic: String,
    place: String,
    occasion: String,
}

pub(super) fn valid_tag(s: &str) -> bool {
    s.chars().count() <= 60
        && (s.is_empty()
            || (s.chars().any(char::is_alphabetic)
                && s.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '’' | '\''))))
}

pub(super) async fn curate(
    State(app): State<App>,
    scope: Scope,
    Path(trip): Path<i64>,
    Json(edit): Json<Edit>,
) -> Reply {
    let cfg = authorized(scope, trip)?;
    let id = edit.asset.parse::<i64>().map_err(|_| Error::Archive)?;
    let tags = [&edit.topic, &edit.place, &edit.occasion].map(|s| s.trim());
    if !matches!(edit.disposition.as_str(), "normal" | "pinned" | "hidden")
        || !tags.iter().all(|s| valid_tag(s))
    {
        return Err(Error::Archive);
    }
    let _guard = app.guard()?;
    let count = app
        .connect()
        .await?
        .execute(
            "UPDATE archive_assets SET disposition=$6,topic=$7,place=$8,occasion=$9,
        curation_version=curation_version+1
        WHERE library=$1 AND trip=$2 AND asset=$3 AND revision=$4 AND curation_version=$5",
            &[
                &cfg.library,
                &trip,
                &id,
                &edit.revision,
                &edit.version,
                &edit.disposition,
                &tags[0],
                &tags[1],
                &tags[2],
            ],
        )
        .await?;
    if count != 1 {
        return Err(Error::Stale);
    }
    Ok(Json(json!({"saved":true})))
}

#[derive(Default, Deserialize, PartialEq, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Library,
    Series,
    Season,
    Print,
}

#[derive(Default, Deserialize, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum History {
    #[default]
    All,
    Unused,
    Used,
    Repeat,
    Cooling,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Options {
    trip: Option<i64>,
    mode: Mode,
    month: Option<u32>,
    days: Option<u32>,
    ready: bool,
    q: String,
    history: History,
}

impl Options {
    pub(super) fn library(trip: i64) -> Self {
        Self {
            trip: Some(trip),
            ..Self::default()
        }
    }
}

#[derive(Serialize, Default)]
pub(super) struct Item {
    #[serde(skip)]
    pub(super) has_preview: bool,
    pub(super) trip: String,
    pub(super) asset: String,
    pub(super) revision: String,
    pub(super) kind: String,
    captured_ms: Option<i64>,
    duration_ms: i64,
    event: Option<String>,
    pub(super) labels: Vec<String>,
    edits: Vec<String>,
    present: bool,
    offline: bool,
    rights: String,
    changed: bool,
    eligible: bool,
    pending: bool,
    pub(super) uses: usize,
    unpublished: bool,
    repeat: bool,
    publications: BTreeSet<String>,
    pub(super) links: Vec<Value>,
    disposition: String,
    pub(super) topic: String,
    pub(super) place: String,
    pub(super) occasion: String,
    pub(super) curation_version: i32,
    #[serde(skip)]
    pub(super) rights_version: i64,
    last_published: Option<DateTime<Utc>>,
    cooldown_until: Option<DateTime<Utc>>,
    cooling: bool,
    pub(super) ready: bool,
    pub(super) score: i32,
    #[serde(skip)]
    pub(super) capture_reason_count: usize,
    pub(super) reasons: Vec<String>,
}

pub(super) async fn shortlist(
    State(app): State<App>,
    Extension(scope): Scope,
    Query(options): Query<Options>,
) -> Reply {
    let cfg = scope.ok_or(Error::Archive)?;
    let allowed: Vec<_> = cfg.trips.iter().copied().collect();
    let selected = match options.trip {
        None => allowed.clone(),
        Some(t) if cfg.trips.contains(&t) => vec![t],
        _ => return Err(Error::Archive),
    };
    let now = Utc::now();
    let month = options.month.unwrap_or(now.month());
    let days = options.days.unwrap_or(90);
    if !(1..=12).contains(&month) || days > 3650 || options.q.len() > 256 {
        return Err(Error::Archive);
    }

    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&cfg.library, &selected];
    let status = tx
        .query_one(
            "SELECT min(refreshed), coalesce(bool_or(offline),false), count(refreshed)
         FROM archive_sync WHERE library=$1 AND trip=ANY($2)",
            args,
        )
        .await?;
    let refreshed: Option<DateTime<Utc>> = status.get(0);
    let offline: bool = status.get(1);
    let cached: i64 = status.get(2);

    let mut assets = load(&tx, &cfg.library, &selected, &allowed, &options, now).await?;
    rank(&mut assets, &options, month);
    tx.commit().await?;
    Ok(Json(
        json!({"trip":options.trip.map(|t|t.to_string()),"refreshed":refreshed,"offline":offline,
        "cached":cached,"month":month,"days":days,"assets":assets}),
    ))
}

pub(super) async fn candidates(
    tx: &tokio_postgres::Transaction<'_>,
    library: &str,
    trips: &[i64],
) -> Result<Vec<Item>, Error> {
    let options = Options {
        mode: Mode::Series,
        ..Options::default()
    };
    let now = Utc::now();
    let mut items = load(tx, library, trips, trips, &options, now).await?;
    rank(&mut items, &options, now.month());
    Ok(items)
}

pub(super) async fn verified_candidates(
    tx: &tokio_postgres::Transaction<'_>,
    cfg: std::sync::Arc<super::Config>,
    trip: Option<i64>,
) -> Result<Vec<Item>, Error> {
    let allowed: Vec<_> = cfg.trips.iter().copied().collect();
    let selected: Vec<_> = allowed
        .iter()
        .copied()
        .filter(|t| trip.is_none_or(|id| id == *t))
        .collect();
    let options = Options {
        mode: Mode::Series,
        ..Options::default()
    };
    let now = Utc::now();
    let items = load(tx, &cfg.library, &selected, &allowed, &options, now).await?;
    // Keep approval evidence stable when an unrelated export changes between syncs.
    let groups = series_counts(&items);
    // Drop each trip's thumbnails before opening the next snapshot.
    tokio::task::spawn_blocking(move || {
        let mut by_trip = BTreeMap::<i64, Vec<Item>>::new();
        for item in items {
            by_trip
                .entry(item.trip.parse().map_err(|_| Error::Archive)?)
                .or_default()
                .push(item);
        }
        let mut current = Vec::new();
        for (trip, cached) in by_trip {
            let Ok(live) = cfg.read(trip) else { continue };
            for mut item in cached {
                let id = item.asset.parse().map_err(|_| Error::Archive)?;
                if let Some(source) = live.get(&id)
                    && source.revision == item.revision
                    && source.kind == item.kind
                {
                    item.edits.clone_from(&source.edits);
                    current.push(item);
                }
            }
        }
        score_and_sort(&mut current, options.mode, now.month(), &groups);
        Ok(current)
    })
    .await
    .map_err(|_| Error::Offline)?
}

async fn load(
    tx: &tokio_postgres::Transaction<'_>,
    library: &str,
    selected: &[i64],
    allowed: &[i64],
    options: &Options,
    now: DateTime<Utc>,
) -> Result<Vec<Item>, Error> {
    let days = options.days.unwrap_or(90);
    let mut usage = Usage::read(tx, library, selected, allowed).await?;
    let sql = "SELECT asset,revision,kind,captured,duration_ms,event_id,labels,edits,present,rights,changed,
        trip,offline,disposition,topic,place,occasion,curation_version,rights_version,preview IS NOT NULL AS has_preview
        FROM archive_assets JOIN archive_sync USING(library,trip)
        WHERE library=$1 AND trip=ANY($2) ORDER BY present DESC,kind,asset";
    let rows = tx.query(sql, &[&library, &selected]).await?;
    let mut assets = Vec::with_capacity(rows.len());
    for row in rows {
        let mut item = usage.item(row);
        item.availability(now, days);
        if options.mode == Mode::Library || item.discoverable(options.mode) {
            assets.push(item);
        }
    }
    Ok(assets)
}

#[derive(Default)]
struct Usage {
    links: BTreeMap<i64, Vec<Value>>,
    used: BTreeMap<i64, BTreeSet<String>>,
    by_revision: BTreeMap<String, BTreeSet<String>>,
    dates: BTreeMap<String, DateTime<Utc>>,
}

impl Usage {
    async fn read(
        tx: &tokio_postgres::Transaction<'_>,
        library: &str,
        selected: &[i64],
        allowed: &[i64],
    ) -> Result<Self, Error> {
        let mut usage = Self::default();

        let sql = "SELECT l.asset,l.revision,l.kind,l.target,l.state,a.trip=ANY($2),p.published_at
         FROM archive_links l JOIN archive_assets a USING(library,asset)
         LEFT JOIN (SELECT media_id,max(published_at) AS published_at FROM snapshots GROUP BY media_id) p
           ON l.kind='publication' AND l.target=p.media_id
         WHERE a.library=$1 AND (a.trip=ANY($2) OR
            (a.trip=ANY($3) AND l.kind='publication' AND l.state='confirmed'))
         ORDER BY l.asset,l.kind,l.target,l.revision";
        let rows = tx.query(sql, &[&library, &selected, &allowed]).await?;
        for row in rows {
            let id: i64 = row.get(0);
            let revision: String = row.get(1);
            let kind: String = row.get(2);
            let target: String = row.get(3);
            let state: String = row.get(4);
            let in_view: bool = row.get(5);
            if state == "confirmed" && kind == "publication" {
                if let Some(date) = row.get(6) {
                    usage.dates.insert(target.clone(), date);
                }
                if in_view {
                    usage.used.entry(id).or_default().insert(target.clone());
                }
                usage
                    .by_revision
                    .entry(revision.clone())
                    .or_default()
                    .insert(target.clone());
            }
            if in_view {
                usage
                    .links
                    .entry(id)
                    .or_default()
                    .push(json!({"revision":revision,"kind":kind,"target":target,"state":state}));
            }
        }
        Ok(usage)
    }

    fn item(&mut self, row: tokio_postgres::Row) -> Item {
        let id: i64 = row.get("asset");
        let revision: String = row.get("revision");
        let mut publications = self.used.remove(&id).unwrap_or_default();
        let kind: String = row.get("kind");
        if kind == "lightroom"
            && let Some(same) = self.by_revision.get(&revision)
        {
            publications.extend(same.iter().cloned());
        }
        let history = self.links.remove(&id).unwrap_or_default();
        let pending = history
            .iter()
            .any(|l| l["state"] == "suggested" && l["kind"] == "publication");
        let present: bool = row.get("present");
        let offline: bool = row.get("offline");
        let rights: String = row.get("rights");
        let eligible = present && !offline && rights == "allowed" && !pending;
        let last_published = publications
            .iter()
            .filter_map(|id| self.dates.get(id))
            .max()
            .copied();
        Item {
            has_preview: row.get("has_preview"),
            trip: row.get::<_, i64>("trip").to_string(),
            asset: id.to_string(),
            revision,
            kind,
            captured_ms: row.get("captured"),
            duration_ms: row.get("duration_ms"),
            event: row.get::<_, Option<i64>>("event_id").map(|v| v.to_string()),
            labels: row.get("labels"),
            edits: row.get("edits"),
            present,
            offline,
            rights,
            changed: row.get("changed"),
            eligible,
            pending,
            uses: publications.len(),
            unpublished: publications.is_empty() && !pending,
            repeat: publications.len() > 1,
            publications,
            links: history,
            disposition: row.get("disposition"),
            topic: row.get("topic"),
            place: row.get("place"),
            occasion: row.get("occasion"),
            curation_version: row.get("curation_version"),
            rights_version: row.get("rights_version"),
            last_published,
            ..Item::default()
        }
    }
}

type Group = (bool, String);

impl Item {
    fn availability(&mut self, now: DateTime<Utc>, days: u32) {
        self.cooldown_until = self
            .last_published
            .and_then(|date| date.checked_add_signed(Duration::days(days.into())));
        self.cooling = self.uses > 0 && self.cooldown_until.is_none_or(|until| until > now);
        self.ready = self.eligible && self.disposition != "hidden" && !self.cooling;
    }

    fn discoverable(&self, mode: Mode) -> bool {
        !self.pending
            && (mode != Mode::Print || self.kind != "video")
            && self.present
            && !self.offline
            && self.rights != "blocked"
            && self.disposition != "hidden"
            && !self.cooling
    }

    fn matches(&self, options: &Options, query: &str) -> bool {
        let history = match options.history {
            History::All => true,
            History::Unused => self.unpublished,
            History::Used => self.uses > 0,
            History::Repeat => self.repeat,
            History::Cooling => self.cooling,
        };
        history
            && (!options.ready || self.ready)
            && (query.is_empty()
                || [&self.topic, &self.place, &self.occasion]
                    .into_iter()
                    .chain(&self.labels)
                    .chain(&self.event)
                    .chain(&self.publications)
                    .any(|s| s.to_lowercase().contains(query)))
    }

    fn captured(&self) -> Option<DateTime<Utc>> {
        DateTime::from_timestamp_millis(self.captured_ms?)
    }

    fn groups(&self) -> BTreeSet<Group> {
        let mut keys = Vec::new();
        if !self.occasion.is_empty() {
            keys.push(format!("wydarzenie · {}", self.occasion));
        } else if let Some(event) = &self.event {
            keys.push(format!("wyjazd #{} · wydarzenie #{event}", self.trip));
        }
        if !self.topic.is_empty() {
            keys.push(format!("temat · {}", self.topic));
        }
        if !self.place.is_empty() {
            keys.push(format!("miejsce · {}", self.place));
        }
        keys.extend(
            self.labels
                .iter()
                .map(|label| format!("etykieta · {label}")),
        );
        let mut groups: BTreeSet<_> = keys
            .into_iter()
            .map(|key| (true, key.to_lowercase()))
            .collect();
        // A shared day is a fallback when no specific group matches.
        if let Some(d) = self.captured() {
            groups.insert((
                false,
                format!("wyjazd #{} · {} UTC", self.trip, d.date_naive()),
            ));
        }
        groups
    }

    fn add(&mut self, points: i32, reason: &str) {
        self.score += points;
        self.reasons.push(format!("+{points} · {reason}"));
    }

    fn score(&mut self, mode: Mode, month: u32, groups: &BTreeMap<Group, usize>) {
        if self.disposition == "pinned" {
            self.add(100, "Przypięte");
        }
        if self.unpublished {
            self.add(25, "Bez znanej publikacji");
        } else if self.uses == 1 {
            self.add(8, "Jedna wcześniejsza publikacja");
        }
        if !self.edits.is_empty() {
            self.add(5, "Wybrane do projektu Cinebase");
        }
        if self.links.iter().any(|l| {
            l["kind"] == "portfolio" && l["state"] == "confirmed" && l["revision"] == self.revision
        }) {
            self.add(
                if mode == Mode::Print { 35 } else { 10 },
                "Ta wersja jest w portfolio",
            );
        }
        self.capture_reason_count = self.reasons.len();
        match mode {
            Mode::Series => {
                if let Some((_, count, key)) = self
                    .groups()
                    .into_iter()
                    .map(|key| (key.0, groups[&key], key.1))
                    .filter(|(_, count, _)| *count > 1)
                    .max()
                {
                    self.add(
                        20 + (count.min(6) as i32 - 1) * 3,
                        &format!("Seria · {key} · razem {count}"),
                    );
                }
            }
            Mode::Season => {
                if let Some(d) = self.captured() {
                    match d.month().abs_diff(month) {
                        0 => self.add(40, &format!("Ten sam miesiąc · {} UTC", d.date_naive())),
                        1 | 11 => {
                            self.add(18, &format!("Sąsiedni miesiąc · {} UTC", d.date_naive()))
                        }
                        _ => (),
                    }
                }
            }
            Mode::Print if self.kind == "lightroom" => self.add(12, "Eksport z Lightroom"),
            _ => (),
        }
        if self.reasons.is_empty() {
            self.reasons.push("Brak dodatkowych punktów".into());
        }
    }
}

fn rank(items: &mut Vec<Item>, options: &Options, month: u32) {
    let query = options.q.trim().to_lowercase();
    items.retain(|a| a.matches(options, &query));
    if options.mode == Mode::Library {
        return;
    }
    let groups = if options.mode == Mode::Series {
        series_counts(items)
    } else {
        BTreeMap::new()
    };
    score_and_sort(items, options.mode, month, &groups);
}

fn series_counts(items: &[Item]) -> BTreeMap<Group, usize> {
    let mut groups = BTreeMap::new();
    for a in items {
        for group in a.groups() {
            *groups.entry(group).or_default() += 1;
        }
    }
    groups
}

fn score_and_sort(items: &mut [Item], mode: Mode, month: u32, groups: &BTreeMap<Group, usize>) {
    for a in items.iter_mut() {
        a.score(mode, month, groups);
    }
    // Preserve the deterministic SQL order on ties.
    items.sort_by_key(|a| std::cmp::Reverse((a.ready, a.score)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_boundary_uses_elapsed_time() {
        let now = Utc::now();
        let mut a = Item {
            uses: 1,
            eligible: true,
            last_published: Some(now - Duration::days(90)),
            ..Item::default()
        };
        a.availability(now, 90);
        assert!(a.ready);
        a.availability(now - Duration::seconds(1), 90);
        assert!(a.cooling && !a.ready);
        a.last_published = None;
        a.availability(now, 0);
        assert!(!a.ready);
    }

    #[test]
    fn series_use_scoped_events_and_shared_topics() {
        let item = |trip: &str, topic: &str| Item {
            trip: trip.into(),
            topic: topic.into(),
            event: Some("7".into()),
            ..Item::default()
        };
        let mut rows = vec![item("1", ""), item("2", "Regaty"), item("3", "regaty")];
        rank(
            &mut rows,
            &Options {
                mode: Mode::Series,
                ..Options::default()
            },
            1,
        );
        assert_eq!(rows[0].trip, "2");
        assert!(rows[0].reasons[0].contains("regaty"));
        assert_eq!(rows[1].score, 23);
        assert_eq!(rows[2].score, 0);
    }

    #[test]
    fn season_wraps_at_new_year_and_respects_readiness() {
        let mut rows = vec![
            Item {
                disposition: "pinned".into(),
                ..Item::default()
            },
            Item {
                ready: true,
                captured_ms: Some(0),
                ..Item::default()
            },
        ];
        rank(
            &mut rows,
            &Options {
                mode: Mode::Season,
                ..Options::default()
            },
            12,
        );
        assert_eq!(rows[0].score, 18);
        assert_eq!(rows[1].score, 100);
    }
}
