use super::{Config, Error, Json, Path, Reply, Scope, Value, authorized, json};
use crate::audit::median;
use chrono::{NaiveDate, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Journal {
    references: BTreeMap<i64, Reference>,
    calendar: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Reference {
    title: String,
    opening: String,
    hook: String,
    seconds: Vec<u32>,
}

#[derive(Deserialize)]
struct Entry {
    reference: i64,
    published: bool,
    day: NaiveDate,
    metrics: Metrics,
}

#[derive(Deserialize)]
struct Metrics {
    retention: Option<f64>,
    saves: Option<u32>,
    shares: Option<u32>,
}

fn summary(rows: &[&Entry]) -> Value {
    let collect = |values: Vec<f64>| json!({"n":values.len(),"median":median(values)});
    json!({"posts":rows.len(),
        "retention":collect(rows.iter().filter_map(|p|p.metrics.retention).collect()),
        "saves":collect(rows.iter().filter_map(|p|p.metrics.saves.map(f64::from)).collect()),
        "shares":collect(rows.iter().filter_map(|p|p.metrics.shares.map(f64::from)).collect())})
}

fn summarize(journal: Journal, revision: i64, today: NaiveDate) -> Result<Value, Error> {
    if journal.references.len() > 500 || journal.calendar.len() > 1000 {
        return Err(Error::Journal);
    }
    let mut grouped: BTreeMap<i64, Vec<&Entry>> = BTreeMap::new();
    let mut windows: BTreeMap<&str, [Vec<&Entry>; 2]> = BTreeMap::new();
    for p in journal
        .calendar
        .values()
        .filter(|p| p.published && p.day <= today)
    {
        let r = journal.references.get(&p.reference).ok_or(Error::Journal)?;
        if p.metrics
            .retention
            .is_some_and(|x| !(0.0..=100.0).contains(&x))
        {
            return Err(Error::Journal);
        }
        grouped.entry(p.reference).or_default().push(p);
        let age = (today - p.day).num_days();
        if age < 60 {
            windows.entry(&r.opening).or_default()[usize::from(age >= 30)].push(p)
        }
    }
    let mut refs = vec![];
    for (id, r) in &journal.references {
        if *id <= 0
            || !matches!(r.opening.as_str(), "speech" | "photo" | "scene")
            || !(2..=30).contains(&r.seconds.len())
            || r.seconds.iter().any(|d| !(1..=3600).contains(d))
            || [(&r.title, 100), (&r.hook, 240)].iter().any(|(s, n)| {
                s.trim().is_empty() || s.contains(char::is_control) || s.chars().count() > *n
            })
        {
            return Err(Error::Journal);
        }
        let rows = grouped.remove(id).unwrap_or_default();
        refs.push(
            json!({"id":id.to_string(),"opening":r.opening,"hook":r.hook,"title":r.title,
            "seconds":r.seconds,"results":summary(&rows)}),
        );
    }
    let trends=windows.into_iter().map(|(opening,[current,previous])|
        json!({"opening":opening,"current":summary(&current),"previous":summary(&previous)})).collect::<Vec<_>>();
    Ok(
        json!({"available":true,"revision":revision.to_string(),"asOf":today,"references":refs,"trends":trends}),
    )
}

// Read the Studio journal on demand. No link, attachment, calendar title or
// raw document crosses this boundary. Nothing is written back to either store.
fn read(cfg: &Config, trip: i64) -> Result<Value, Error> {
    use std::os::unix::fs::MetadataExt;
    if !cfg.trips.contains(&trip) {
        return Err(Error::Archive);
    }
    let file = cfg.catalog.symlink_metadata().map_err(|_| Error::Offline)?;
    if !file.is_file() {
        return Err(Error::Offline);
    }
    let db = Connection::open_with_flags(&cfg.catalog, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| Error::Offline)?;
    if cfg.library.starts_with("L-") {
        if cfg.library != format!("L-{}-{}", file.dev(), file.ino()) {
            return Err(Error::Archive);
        }
    } else {
        let library: String = db
            .query_row(
                "SELECT namespace FROM studio_identity WHERE singleton=1",
                [],
                |row| row.get(0),
            )
            .map_err(|_| Error::Offline)?;
        if library != cfg.library {
            return Err(Error::Archive);
        }
    }
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='publication_journals')",[],|r|r.get(0)).map_err(|_|Error::Offline)?;
    if !exists {
        return Ok(json!({"available":false}));
    }
    let sql =
        "SELECT j.revision, CASE WHEN length(CAST(j.document AS BLOB))<=8388608 THEN j.document END
        FROM trips t LEFT JOIN publication_journals j ON j.trip=t.id WHERE t.id=?";
    let (revision, body) = db
        .query_row(sql, [trip], |row| {
            Ok((
                row.get::<_, Option<i64>>(0)?,
                row.get::<_, Option<String>>(1)?,
            ))
        })
        .optional()
        .map_err(|_| Error::Journal)?
        .ok_or(Error::Archive)?;
    let after = cfg.catalog.symlink_metadata().map_err(|_| Error::Offline)?;
    if file.dev() != after.dev() || file.ino() != after.ino() {
        return Err(Error::Archive);
    }
    let Some(revision) = revision else {
        return Ok(json!({"available":true,"references":[],"trends":[]}));
    };
    let journal = serde_json::from_str(&body.ok_or(Error::Journal)?).map_err(|_| Error::Journal)?;
    summarize(journal, revision, Utc::now().date_naive())
}

pub(super) async fn import(scope: Scope, Path(trip): Path<i64>, body: String) -> Reply {
    if body != "IMPORT" {
        return Err(Error::Journal);
    }
    let cfg = authorized(scope, trip)?;
    let view = tokio::task::spawn_blocking(move || read(&cfg, trip))
        .await
        .map_err(|_| Error::Offline)??;
    Ok(Json(view))
}
