pub(crate) mod agent;
mod copy;
mod curation;
mod editions;
mod outcomes;
mod partners;
mod planner;
mod portfolio;
pub(crate) mod publishing;
mod references;
pub(crate) mod renders;
mod source;
pub(crate) mod studio;
use crate::{App, Error};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post},
};

use serde::Deserialize;
use serde_json::{Value, json};
pub use source::Config;
use std::sync::Arc;

type Scope = Extension<Option<Arc<Config>>>;
type Reply = Result<Json<Value>, Error>;

pub fn routes(config: Option<Config>, renderer: Option<renders::Engine>) -> Router<App> {
    Router::new()
        .merge(renders::routes(renderer))
        .merge(copy::routes())
        .merge(editions::routes())
        .route(
            "/api/content/reels",
            get(outcomes::list).post(outcomes::change),
        )
        .route("/api/partners/example", get(partners::example))
        .route("/api/partners", get(partners::list).post(partners::change))
        .merge(publishing::routes())
        .route(
            "/api/portfolio",
            get(portfolio::list).post(portfolio::change),
        )
        .route("/api/archive", get(trips))
        .route("/api/plan/prepare", post(planner::prepare))
        .route("/api/agent/weekly-plan/{week}", get(agent::weekly))
        .route("/api/plan/{week}", get(planner::read).post(planner::update))
        .route("/api/shortlist", get(curation::shortlist))
        .route("/api/archive/{trip}/curate", post(curation::curate))
        .route("/api/archive/{trip}", get(list))
        .route("/api/archive/{trip}/sync", post(refresh))
        .route("/api/archive/{trip}/references", post(references::import))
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
    editions::invalidate(&tx, &library, trip).await?;
    tx.commit().await?;
    Ok(())
}

async fn list(State(app): State<App>, scope: Scope, Path(trip): Path<i64>) -> Reply {
    let options = curation::Options::library(trip);
    curation::shortlist(State(app), scope, axum::extract::Query(options)).await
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
        if target == "allowed" {
            let source = cfg.clone();
            let live = tokio::task::spawn_blocking(move || source.read(trip))
                .await
                .map_err(|_| Error::Offline)?
                .map_err(|_| Error::Offline)?;
            if live.get(&id).is_none_or(|a| a.revision != revision) {
                return Err(Error::Stale);
            }
        }
        tx.execute(
            "UPDATE archive_assets SET rights=$3,changed=false,rights_version=rights_version+1 WHERE library=$1 AND asset=$2",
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
    editions::invalidate(&tx, &cfg.library, trip).await?;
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
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    tx.execute(
        "DELETE FROM manual_posts WHERE library=$1 AND $2=ANY(trips)",
        &[&cfg.library, &trip],
    )
    .await?;
    tx.execute(
        "DELETE FROM publication_jobs WHERE library=$1 AND $2=ANY(trips)",
        &[&cfg.library, &trip],
    )
    .await?;
    tx.execute(
        "DELETE FROM post_reviews WHERE library=$1 AND $2=ANY(trips)",
        &[&cfg.library, &trip],
    )
    .await?;
    tx.execute(
        "DELETE FROM editorial_copy WHERE library=$1 AND $2=ANY(trips)",
        &[&cfg.library, &trip],
    )
    .await?;
    tx.execute(
        "DELETE FROM creative_versions WHERE library=$1 AND $2=ANY(trips)",
        &[&cfg.library, &trip],
    )
    .await?;
    tx.execute(
        "DELETE FROM weekly_plans WHERE library=$1 AND $2=ANY(trips)",
        &[&cfg.library, &trip],
    )
    .await?;
    tx.execute(
        "DELETE FROM archive_sync WHERE library=$1 AND trip=$2",
        &[&cfg.library, &trip],
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"forgotten":true})))
}

#[cfg(test)]
pub(crate) mod tests;
