use anyhow::{Result, ensure};
use cinebase_catalog::{Catalog, timestamp_ms};
use ring::digest::SHA256;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::MetadataExt,
    path::PathBuf,
};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub catalog: PathBuf,
    pub library: String,
    pub trips: BTreeSet<i64>,
}

pub struct Asset {
    pub id: i64,
    pub revision: String,
    pub kind: &'static str,
    pub captured: Option<i64>,
    pub duration: i64,
    pub event: Option<i64>,
    pub labels: Vec<String>,
    pub edits: Vec<String>,
    pub preview: Vec<u8>,
}

type Assets = BTreeMap<i64, Asset>;

impl Config {
    pub fn load() -> Result<Option<Self>> {
        let Some(dir) = crate::config_dir() else {
            return Ok(None);
        };
        let path = dir.join("cinebase.json");
        if !path.try_exists()? {
            return Ok(None);
        }
        let cfg: Self = serde_json::from_str(&crate::oauth::private_file(&path)?)
            .map_err(|_| anyhow::anyhow!("invalid cinebase.json"))?;
        ensure!(
            cfg.catalog.is_absolute()
                && !cfg.trips.is_empty()
                && cfg.trips.iter().all(|t| *t > 0)
                && !cfg.library.is_empty()
                && cfg.library.len() <= 80
                && cfg
                    .library
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() || c == b'-' || c == b'L'),
            "invalid Cinebase scope"
        );
        Ok(Some(cfg))
    }

    pub fn read(&self, trip: i64) -> Result<Assets> {
        ensure!(self.trips.contains(&trip), "trip outside scope");
        let info = self.catalog.symlink_metadata()?;
        ensure!(info.is_file(), "local database required");
        let rows = if self.library.starts_with("L-") {
            ensure!(
                self.library == format!("L-{}-{}", info.dev(), info.ino()),
                "legacy database replaced"
            );
            self.legacy(trip)?
        } else {
            self.current(trip)?
        };
        let after = self.catalog.symlink_metadata()?;
        ensure!(
            after.dev() == info.dev() && after.ino() == info.ino(),
            "catalog changed"
        );
        Ok(rows)
    }

    fn current(&self, trip: i64) -> Result<Assets> {
        let db = Catalog::read_view(&self.catalog)?;
        ensure!(db.studio_namespace()? == self.library, "different catalog");
        let mut rows = Assets::new();
        let mut size = 0;
        for event in db.trip_events(trip)?.events {
            for source in event.sources {
                let labels = source
                    .labels
                    .approved()
                    .filter(|s| safe_label(s))
                    .map(str::to_owned)
                    .collect();
                let mut asset = Asset::new(
                    source.asset,
                    source.jpeg,
                    source.jpeg_digest,
                    source.bytes,
                    source.duration_ms,
                    db.thumbnail(source.moment)?,
                    &mut size,
                )?;
                asset.captured = source.utc_ms;
                asset.event = Some(event.id);
                asset.labels = labels;
                ensure!(
                    rows.insert(source.asset, asset).is_none(),
                    "duplicate asset"
                );
            }
        }
        for project in db.projects(trip)? {
            attach(&mut rows, project.id, project.version, project.assets);
        }
        Ok(rows)
    }

    // Before trip_events, the indexed view already excludes RAW targets.
    // Filter in SQLite so paths and unrelated trip data never enter the adapter.
    fn legacy(&self, trip: i64) -> Result<Assets> {
        let mut db = Connection::open_with_flags(&self.catalog, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tx = db.transaction()?;
        let offset: i32 =
            tx.query_row("SELECT offset_minutes FROM trips WHERE id=?", [trip], |r| {
                r.get(0)
            })?;
        let mut query = tx.prepare(
            "SELECT i.id, i.kind, i.digest, i.bytes,
             coalesce(json_extract(i.metadata,'$.captured'),
               (SELECT json_extract(metadata,'$.captured') FROM links
                WHERE owner=i.id AND role='proxy' ORDER BY id LIMIT 1)),
             (SELECT max(end_ms) FROM moments WHERE asset=i.id), m.preview
             FROM indexed_media i JOIN trip_sources s ON s.collection=i.collection
             JOIN moments m ON m.id=i.moment_id AND m.asset=i.id
             WHERE s.trip=? AND i.start_ms=0 AND
               (i.kind='video' OR (i.kind='photo' AND
                 (lower(i.path) LIKE '%.jpg' OR lower(i.path) LIKE '%.jpeg')))",
        )?;
        let mut rows = Assets::new();
        let mut size = 0;
        let mut cursor = query.query([trip])?;
        while let Some(row) = cursor.next()? {
            let id = row.get(0)?;
            let mut item = Asset::new(
                id,
                row.get::<_, String>(1)? == "photo",
                row.get(2)?,
                row.get(3)?,
                row.get(5)?,
                row.get(6)?,
                &mut size,
            )?;
            item.captured = row
                .get::<_, Option<String>>(4)?
                .and_then(|s| timestamp_ms(&s, offset));
            ensure!(rows.insert(id, item).is_none(), "duplicate asset");
        }
        let mut projects = tx.prepare("SELECT id,version,assets FROM projects WHERE trip=?")?;
        let mut cursor = projects.query([trip])?;
        while let Some(row) = cursor.next()? {
            let ids = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
            attach(&mut rows, row.get(0)?, row.get(1)?, ids);
        }
        Ok(rows)
    }
}

fn safe_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 80
        && label
            .chars()
            .all(|c| c.is_alphabetic() || c == ' ' || c == '-')
}

fn attach(rows: &mut Assets, project: i64, version: i64, ids: BTreeSet<i64>) {
    for id in ids {
        if let Some(item) = rows.get_mut(&id) {
            item.edits.push(format!("{project}@{version}"))
        }
    }
}

impl Asset {
    fn new(
        id: i64,
        jpeg: bool,
        export: Option<String>,
        bytes: i64,
        duration: i64,
        preview: Vec<u8>,
        size: &mut usize,
    ) -> Result<Self> {
        *size += preview.len();
        ensure!(
            id > 0
                && duration > 0
                && bytes > 0
                && *size <= 64 * 1024 * 1024
                && preview.len() <= 256 * 1024
                && preview.starts_with(&[255, 216])
                && preview.ends_with(&[255, 217]),
            "invalid cached preview"
        );
        let kind = match (jpeg, export.is_some()) {
            (true, true) => "lightroom",
            (true, false) => "jpeg",
            (false, false) => "video",
            _ => anyhow::bail!("unexpected video export"),
        };
        let revision = if let Some(hash) = export {
            ensure!(
                hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
                "invalid export digest"
            );
            hash.to_ascii_lowercase()
        } else {
            let mut context = ring::digest::Context::new(&SHA256);
            context.update(kind.as_bytes());
            context.update(&bytes.to_be_bytes());
            context.update(&duration.to_be_bytes());
            context.update(&preview);
            context
                .finish()
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        };
        Ok(Self {
            id,
            revision,
            kind,
            captured: None,
            duration,
            event: None,
            labels: vec![],
            edits: vec![],
            preview,
        })
    }
}
