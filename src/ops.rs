pub(crate) mod access;
pub(crate) mod backup;
#[cfg(test)]
mod tests;

use crate::{App, Error, archive::Config};
use axum::{Extension, Json, extract::State, http::StatusCode};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

type Time = Option<DateTime<Utc>>;

pub(crate) async fn meter(
    app: &App,
    cost: Option<i32>,
    call: impl Future<Output = Result<usize, Error>>,
) -> Result<usize, Error> {
    let db = app.connect().await?;
    db.execute(
        "DELETE FROM provider_calls WHERE started < now()-interval '30 days'",
        &[],
    )
    .await?;
    let id: i64 = db
        .query_one(
            "INSERT INTO provider_calls(estimate_gr) VALUES($1) RETURNING id",
            &[&cost],
        )
        .await?
        .get(0);
    let result = call.await;
    db.execute(
        "UPDATE provider_calls SET succeeded=$1 WHERE id=$2",
        &[&result.is_ok(), &id],
    )
    .await?;
    result
}

pub(crate) async fn health(State(app): State<App>) -> StatusCode {
    let check = async {
        app.connect()
            .await?
            .query_one("SELECT one FROM instagram", &[])
            .await
    };
    if matches!(
        tokio::time::timeout(Duration::from_secs(3), check).await,
        Ok(Ok(_))
    ) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

pub(crate) async fn status(
    State(app): State<App>,
    Extension(cfg): Extension<Option<Arc<Config>>>,
) -> Result<Json<Value>, Error> {
    tokio::time::timeout(Duration::from_secs(4), snapshot(&app, cfg.as_deref()))
        .await
        .map_err(|_| Error::Database)?
}

async fn snapshot(app: &App, cfg: Option<&Config>) -> Result<Json<Value>, Error> {
    let db = app.connect().await?;
    let library = cfg.map(|c| &c.library);
    let trips: Vec<_> = cfg
        .into_iter()
        .flat_map(|c| c.trips.iter().copied())
        .collect();
    let state = db
        .query_one(
            "SELECT scheduled, last_success, next_run, failures, publishing_paused,
        CASE WHEN problem IN ('quota','temporary','access','invalid') THEN problem
          WHEN problem IS NOT NULL THEN 'unknown' END FROM instagram",
            &[],
        )
        .await?;
    let jobs = db
        .query_one(
            "SELECT count(*) FILTER(WHERE phase='queued'),
        count(*) FILTER(WHERE phase IN ('processing','sending')),
        count(*) FILTER(WHERE phase='blocked'),count(*) FILTER(WHERE phase='uncertain'),
        min(next_run) FILTER(WHERE phase IN ('queued','processing','sending')),
        count(*) FILTER(WHERE phase IN ('queued','processing','sending') AND live)
        FROM publication_jobs WHERE library=$1 AND trips <@ $2",
            &[&library, &trips],
        )
        .await?;
    let sync = db
        .query_one(
            "SELECT count(*) FILTER(WHERE offline), count(refreshed),min(refreshed)
        FROM archive_sync WHERE library=$1 AND trip=ANY($2)",
            &[&library, &trips],
        )
        .await?;
    let usage = db.query_one(
        "SELECT count(*),count(*) FILTER(WHERE succeeded=false),
        count(*) FILTER(WHERE succeeded IS NULL),count(*)-count(estimate_gr),sum(estimate_gr),
        (SELECT succeeded FROM provider_calls WHERE started>=now()-interval '30 days' ORDER BY id DESC LIMIT 1)
        FROM provider_calls WHERE started>=now()-interval '30 days'",
        &[],
    ).await?;
    Ok(Json(json!({
        "backup":backup::latest(),
        "sync":{"enabled":state.get::<_,bool>(0),"last":state.get::<_,Time>(1),"next":state.get::<_,Time>(2),
            "failures":state.get::<_,i32>(3),"problem":state.get::<_,Option<String>>(5)},
        "jobs":{"paused":state.get::<_,bool>(4),"queued":jobs.get::<_,i64>(0),
            "processing":jobs.get::<_,i64>(1),"blocked":jobs.get::<_,i64>(2),
            "uncertain":jobs.get::<_,i64>(3),"next":jobs.get::<_,Time>(4),"live":jobs.get::<_,i64>(5)},
        "archive":{"configured":trips.len(),"offline":sync.get::<_,i64>(0),"cached":sync.get::<_,i64>(1),"oldest":sync.get::<_,Time>(2)},
        "model":{"calls":usage.get::<_,i64>(0),"failed":usage.get::<_,i64>(1),"pending":usage.get::<_,i64>(2),
            "unpriced":usage.get::<_,i64>(3),"estimate":usage.get::<_,Option<i64>>(4),"last":usage.get::<_,Option<bool>>(5)}
    })))
}
