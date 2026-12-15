mod source;
use crate::{App, Error};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
pub use source::Config;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

type Scope = Extension<Option<Arc<Config>>>;
type Reply = Result<Json<Value>, Error>;

pub fn routes(config: Option<Config>) -> Router<App> {
    Router::new()
        .route("/api/archive", get(trips))
        .route("/api/archive/{trip}", get(list))
        .route("/api/archive/{trip}/sync", post(refresh))
        .route("/api/archive/{trip}/review", post(review))
        .route("/api/archive/{trip}/forget", post(forget))
        .route(
            "/api/archive/{trip}/preview/{asset}/{revision}",
            get(preview),
        )
        .layer(Extension(config.map(Arc::new)))
}

async fn trips(scope: Scope) -> Json<Value> {
    let ids = scope
        .0
        .as_ref()
        .map(|cfg| cfg.trips.iter().map(i64::to_string).collect::<Vec<_>>())
        .unwrap_or_default();
    Json(json!({"trips":ids}))
}

fn authorized(scope: Scope, trip: i64) -> Result<Arc<Config>, Error> {
    scope
        .0
        .filter(|cfg| cfg.trips.contains(&trip))
        .ok_or(Error::Archive)
}

async fn refresh(State(app): State<App>, scope: Scope, Path(trip): Path<i64>) -> Reply {
    let cfg = authorized(scope, trip)?;
    let task = app.clone();
    tokio::spawn(async move { sync(&task, cfg, trip).await })
        .await
        .map_err(|_| Error::Offline)??;
    Ok(Json(json!({"synced":true})))
}

async fn sync(app: &App, cfg: Arc<Config>, trip: i64) -> Result<(), Error> {
    let _guard = app.guard()?;
    if !cfg.trips.contains(&trip) {
        return Err(Error::Archive);
    }
    let library = cfg.library.clone();
    let mut db = app.connect().await?;
    let result = tokio::task::spawn_blocking(move || cfg.read(trip)).await;
    let Ok(Ok(items)) = result else {
        db.execute(
            "INSERT INTO archive_sync(library,trip) VALUES($1,$2)
            ON CONFLICT(library,trip) DO UPDATE SET offline=true",
            &[&library, &trip],
        )
        .await?;
        return Err(Error::Offline);
    };
    let tx = db.transaction().await?;
    tx.execute(
        "INSERT INTO archive_sync(library,trip,refreshed,offline) VALUES($1,$2,now(),false)
        ON CONFLICT(library,trip) DO UPDATE SET refreshed=now(),offline=false",
        &[&library, &trip],
    )
    .await?;
    let ids: Vec<_> = items.keys().copied().collect();
    tx.execute(
        "UPDATE archive_assets SET present=false,preview=NULL,rights=CASE WHEN rights='blocked'
        THEN 'blocked' ELSE 'unknown' END WHERE library=$1 AND trip=$2 AND NOT(asset=ANY($3))",
        &[&library, &trip, &ids],
    )
    .await?;
    let sql = "INSERT INTO archive_assets AS old(library,trip,asset,revision,kind,captured,duration_ms,event_id,labels,edits,preview)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
        ON CONFLICT(library,asset) DO UPDATE SET
          trip=excluded.trip,revision=excluded.revision,kind=excluded.kind,captured=excluded.captured,
          duration_ms=excluded.duration_ms,event_id=excluded.event_id,labels=excluded.labels,
          edits=excluded.edits,preview=excluded.preview,present=true,
          changed=old.changed OR old.revision<>excluded.revision,
          rights=CASE WHEN old.rights='blocked' OR old.revision=excluded.revision
            THEN old.rights ELSE 'unknown' END";
    let upsert = tx.prepare(sql).await?;
    for a in items.values() {
        tx.execute(
            &upsert,
            &[
                &library,
                &trip,
                &a.id,
                &a.revision,
                &a.kind,
                &a.captured,
                &a.duration,
                &a.event,
                &a.labels,
                &a.edits,
                &a.preview,
            ],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn list(State(app): State<App>, scope: Scope, Path(trip): Path<i64>) -> Reply {
    let cfg = authorized(scope, trip)?;
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&cfg.library, &trip];
    let status = tx
        .query_opt(
            "SELECT refreshed,offline FROM archive_sync WHERE library=$1 AND trip=$2",
            args,
        )
        .await?;
    let refreshed = status
        .as_ref()
        .and_then(|r| r.get::<_, Option<DateTime<Utc>>>(0));
    let offline = status.is_some_and(|r| r.get::<_, bool>(1));
    let mut links = BTreeMap::<i64, Vec<Value>>::new();
    let mut used = BTreeMap::<i64, BTreeSet<String>>::new();
    let mut by_revision = BTreeMap::<String, BTreeSet<String>>::new();
    let allowed: Vec<_> = cfg.trips.iter().copied().collect();
    let rows = tx
        .query(
            "SELECT l.asset,l.revision,l.kind,l.target,l.state,a.trip FROM archive_links l
         JOIN archive_assets a USING(library,asset)
         WHERE a.library=$1 AND (a.trip=$2 OR
            (a.trip=ANY($3) AND l.kind='publication' AND l.state='confirmed'))
         ORDER BY l.asset,l.kind,l.target,l.revision",
            &[&cfg.library, &trip, &allowed],
        )
        .await?;
    for row in rows {
        let id: i64 = row.get(0);
        let revision: String = row.get(1);
        let kind: String = row.get(2);
        let target: String = row.get(3);
        let state: String = row.get(4);
        if state == "confirmed" && kind == "publication" {
            if row.get::<_, i64>(5) == trip {
                used.entry(id).or_default().insert(target.clone());
            }
            by_revision
                .entry(revision.clone())
                .or_default()
                .insert(target.clone());
        }
        if row.get::<_, i64>(5) != trip {
            continue;
        }
        links
            .entry(id)
            .or_default()
            .push(json!({"revision":revision,"kind":kind,"target":target,"state":state}));
    }
    let sql="SELECT asset,revision,kind,captured,duration_ms,event_id,labels,edits,present,rights,changed
        FROM archive_assets WHERE library=$1 AND trip=$2 ORDER BY present DESC,kind,asset";
    let rows = tx.query(sql, args).await?;
    let mut assets = Vec::new();
    for row in rows {
        let id: i64 = row.get(0);
        let revision: String = row.get(1);
        let mut publications = used.remove(&id).unwrap_or_default();
        let kind: String = row.get(2);
        if kind == "lightroom"
            && let Some(same) = by_revision.get(&revision)
        {
            publications.extend(same.iter().cloned());
        }
        let present: bool = row.get(8);
        let rights: String = row.get(9);
        let history = links.remove(&id).unwrap_or_default();
        let pending = history
            .iter()
            .any(|l| l["state"] == "suggested" && l["kind"] == "publication");
        assets.push(json!({
            "asset":id.to_string(),"revision":revision,"kind":kind,
            "captured_ms":row.get::<_,Option<i64>>(3),"duration_ms":row.get::<_,i64>(4),
            "event":row.get::<_,Option<i64>>(5).map(|v|v.to_string()),
            "labels":row.get::<_,Vec<String>>(6),"edits":row.get::<_,Vec<String>>(7),
            "present":present,"rights":rights,"changed":row.get::<_,bool>(10),
            "eligible":present && !offline && rights=="allowed" && !pending,
            "uses":publications.len(),"unpublished":publications.is_empty() && !pending,
            "repeat":publications.len()>1,"publications":publications,"links":history
        }));
    }
    Ok(Json(
        json!({"trip":trip.to_string(),"refreshed":refreshed,"offline":offline,"assets":assets}),
    ))
}

async fn preview(
    State(app): State<App>,
    scope: Scope,
    Path((trip, asset, rev)): Path<(i64, i64, String)>,
) -> Result<impl axum::response::IntoResponse, Error> {
    let cfg = authorized(scope, trip)?;
    let sql = "SELECT preview FROM archive_assets
        WHERE library=$1 AND trip=$2 AND asset=$3 AND revision=$4
        AND present AND preview IS NOT NULL";
    let row = app
        .connect()
        .await?
        .query_opt(sql, &[&cfg.library, &trip, &asset, &rev])
        .await?
        .ok_or(Error::Stale)?;
    Ok(([("content-type", "image/jpeg")], row.get::<_, Vec<u8>>(0)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    asset: String,
    revision: String,
    action: String,
    kind: Option<String>,
    target: String,
    expected: String,
}

async fn review(
    State(app): State<App>,
    scope: Scope,
    Path(trip): Path<i64>,
    Json(change): Json<Review>,
) -> Reply {
    let cfg = authorized(scope, trip)?;
    let _guard = app.guard()?;
    let id = change.asset.parse::<i64>().map_err(|_| Error::Archive)?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let row = tx
        .query_opt(
            "SELECT revision,rights,present,offline FROM archive_assets
        JOIN archive_sync USING(library,trip) WHERE library=$1 AND trip=$2 AND asset=$3 FOR UPDATE",
            &[&cfg.library, &trip, &id],
        )
        .await?
        .ok_or(Error::Stale)?;
    let revision: String = row.get(0);
    let current = revision == change.revision;
    let available = row.get::<_, bool>(2) && !row.get::<_, bool>(3);
    let target = &change.target;
    if change.action == "rights" {
        if !matches!(target.as_str(), "allowed" | "blocked" | "unknown") || change.kind.is_some() {
            return Err(Error::Archive);
        }
        if !current
            || change.expected != row.get::<_, String>(1)
            || (!available && target == "allowed")
        {
            return Err(Error::Stale);
        }
        tx.execute(
            "UPDATE archive_assets SET rights=$3,changed=false WHERE library=$1 AND asset=$2",
            &[&cfg.library, &id, &target],
        )
        .await?;
    } else {
        let kind = change.kind.ok_or(Error::Archive)?;
        let state = match change.action.as_str() {
            "suggest" => "suggested",
            "confirm" => "confirmed",
            "reject" => "rejected",
            _ => return Err(Error::Archive),
        };
        if state != "rejected" && (!current || !available) {
            return Err(Error::Stale);
        }
        match kind.as_str() {
            "publication" if crate::meta::id(target) => {
                if tx
                    .query_opt(
                        "SELECT 1 FROM snapshots WHERE media_id=$1 LIMIT 1",
                        &[target],
                    )
                    .await?
                    .is_none()
                {
                    return Err(Error::Archive);
                }
            }
            "portfolio"
                if (1..=80).contains(&target.len())
                    && target
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) => {}
            _ => return Err(Error::Archive),
        }
        let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
            &[&cfg.library, &id, &change.revision, &kind, target];
        let sql = "SELECT state FROM archive_links WHERE library=$1 AND asset=$2
          AND revision=$3 AND kind=$4 AND target=$5";
        let old = tx
            .query_opt(sql, args)
            .await?
            .map(|r| r.get::<_, String>(0))
            .unwrap_or_default();
        if old != change.expected
            || !matches!(
                (old.as_str(), state),
                ("", "suggested")
                    | ("suggested", "confirmed" | "rejected")
                    | ("confirmed", "rejected")
                    | ("rejected", "suggested")
            )
        {
            return Err(Error::Stale);
        }
        let sql = "INSERT INTO archive_links(library,asset,revision,kind,target,state)
            VALUES($1,$2,$3,$4,$5,$6)
            ON CONFLICT(library,asset,revision,kind,target) DO UPDATE SET state=excluded.state";
        tx.execute(
            sql,
            &[&cfg.library, &id, &change.revision, &kind, target, &state],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"saved":true})))
}

async fn forget(
    State(app): State<App>,
    scope: Scope,
    Path(trip): Path<i64>,
    body: String,
) -> Reply {
    let cfg = authorized(scope, trip)?;
    let _guard = app.guard()?;
    if body != "FORGET" {
        return Err(Error::Confirm);
    }
    app.connect()
        .await?
        .execute(
            "DELETE FROM archive_sync WHERE library=$1 AND trip=$2",
            &[&cfg.library, &trip],
        )
        .await?;
    Ok(Json(json!({"forgotten":true})))
}

#[cfg(test)]
mod tests;
