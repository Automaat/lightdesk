mod auth;
pub(crate) mod history;
mod matching;
pub(crate) use matching::confirmed_videos;
pub(crate) mod planning;
mod reports;
#[cfg(test)]
mod tests;

use crate::{App, Error, archive::agent::label};
use auth::Google;
use axum::{
    Extension, Json, Router,
    extract::State,
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, Utc};
use reports::Reports;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio_postgres::{GenericClient, Row, Transaction};

#[derive(Clone, Default)]
pub(crate) struct Service(Option<Arc<Google>>);

impl Service {
    pub fn load() -> Self {
        Self(
            crate::config_dir()
                .and_then(|d| Google::load(&d).ok())
                .map(Arc::new),
        )
    }
    pub fn routes(&self) -> Router<App> {
        Router::new()
            .route("/api/youtube", get(status))
            .route("/api/youtube/history", get(history::panel))
            .route("/api/youtube/start", post(auth::start))
            .route("/api/youtube/sync", post(manual))
            .route("/api/youtube/disconnect", post(disconnect))
            .route("/api/youtube/link", post(link))
            .route("/api/youtube/match", post(matching::decide))
            .route("/api/youtube/agents", post(agents))
            .layer(Extension(self.clone()))
    }
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
struct Period {
    start: String,
    end: String,
}

impl Period {
    fn dates(self, today: NaiveDate) -> Result<Self, Error> {
        let start = self
            .start
            .parse::<NaiveDate>()
            .map_err(|_| Error::YoutubeDates)?;
        let end = self
            .end
            .parse::<NaiveDate>()
            .map_err(|_| Error::YoutubeDates)?;
        if self.start != start.to_string()
            || self.end != end.to_string()
            || end >= today
            || start > end
            || (end - start).num_days() >= 90
            || self.start.as_str() < "2019-01-01"
        {
            return Err(Error::YoutubeDates);
        }
        Ok(self)
    }
    fn recent(today: NaiveDate) -> Self {
        Self {
            start: (today - chrono::Duration::days(30)).to_string(),
            end: (today - chrono::Duration::days(3)).to_string(),
        }
    }
}

async fn today(db: &impl GenericClient) -> Result<NaiveDate, Error> {
    Ok(db
        .query_one(
            "SELECT (now() AT TIME ZONE 'America/Los_Angeles')::date",
            &[],
        )
        .await?
        .get(0))
}

// A transaction lock also exposes active refreshes to the separate read-only MCP process.
async fn lock(tx: &Transaction<'_>) -> Result<(), Error> {
    if !tx
        .query_one(
            "SELECT pg_try_advisory_xact_lock(hashtext(current_schema()),87904)",
            &[],
        )
        .await?
        .get::<_, bool>(0)
    {
        return Err(Error::Busy);
    }
    Ok(())
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct Snapshot {
    state: &'static str,
    stale: bool,
    problem: Option<String>,
    fetched_at: Option<String>,
    next_run: Option<String>,
    reports: Option<Reports>,
}

async fn snapshot(db: &impl GenericClient, agent: bool) -> Result<Snapshot, Error> {
    let row=db.query_one("SELECT channel IS NOT NULL,agents,y.problem,fetched,y.next_run,
        CASE WHEN fetched>now()-interval '28 days' AND verified>now()-interval '28 days'
             AND (NOT $1 OR agents) THEN report END,
        pending IS NOT NULL AND verified>now()-interval '5 minutes',
        EXISTS(SELECT FROM pg_locks WHERE locktype='advisory' AND classid=hashtext(current_schema())::oid
            AND objid=87904 AND objsubid=2 AND granted AND database=(SELECT oid FROM pg_database WHERE datname=current_database()))
        FROM instagram LEFT JOIN youtube y ON y.owner=instagram.one",&[&agent]).await?;
    let connected = row.get::<_, bool>(0);
    let hidden = agent && !row.get::<_, Option<bool>>(1).unwrap_or_default();
    let mut result = Snapshot {
        state: "disconnected",
        stale: false,
        problem: None,
        fetched_at: None,
        next_run: None,
        reports: None,
    };
    if hidden {
        if connected {
            result.state = "private"
        }
        return Ok(result);
    }
    let time = |i: usize| row.get::<_, Option<DateTime<Utc>>>(i);
    let reports: Option<Reports> = row
        .get::<_, Option<&str>>(5)
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| Error::Storage)?;
    result.problem = row.get(2);
    result.next_run = time(4).map(|d| d.to_rfc3339());
    if reports.is_some() {
        result.fetched_at = time(3).map(|d| d.to_rfc3339());
        result.stale = time(3).is_some_and(|d| Utc::now() - d >= chrono::Duration::hours(48));
    }
    result.state = if row.get::<_, bool>(7) {
        "busy"
    } else if row.get::<_, bool>(6) {
        "pending"
    } else if result.problem.is_some() {
        "error"
    } else if !connected {
        "disconnected"
    } else if result.stale {
        "stale"
    } else if let Some(r) = &reports {
        if !r.failed.is_empty() {
            "partial"
        } else if r.channel.is_none() && r.videos.is_empty() && r.traffic.is_empty() {
            "missing"
        } else if !r.missing.is_empty() {
            "partial"
        } else {
            "ready"
        }
    } else {
        "missing"
    };
    result.reports = reports;
    Ok(result)
}

async fn links(
    db: &impl GenericClient,
) -> Result<std::collections::BTreeMap<String, String>, Error> {
    Ok(db
        .query(
            "SELECT video,media_id FROM youtube_links WHERE verified>now()-interval '28 days'",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

async fn status(
    State(app): State<App>,
    Extension(service): Extension<Service>,
) -> Result<Json<Value>, Error> {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let data = snapshot(&tx, false).await?;
    let settings = tx
        .query_opt(
            "SELECT channel IS NOT NULL,agents,
        CASE WHEN verified>now()-interval '28 days' THEN title END,connected_at FROM youtube",
            &[],
        )
        .await?;
    let associations = if data.reports.is_some() {
        links(&tx).await?
    } else {
        Default::default()
    };
    Ok(Json(
        json!({"configured":service.0.is_some(),"connected":settings.as_ref().is_some_and(|r|r.get(0)),
        "agents":settings.as_ref().is_some_and(|r|r.get(1)),
        "connected_at":settings.as_ref().and_then(|r|r.get::<_,Option<DateTime<Utc>>>(3)),
        "untrusted_title":settings.as_ref().and_then(|r|r.get::<_,Option<String>>(2)),
        "recent":Period::recent(today(&tx).await?),"data":data,"links":associations,
        "history":history::overview(&tx).await?, "matches":matching::board(&tx).await?}),
    ))
}

struct VerifiedChannel {
    channel: reports::Channel,
    access: String,
    rotated: Option<Vec<u8>>,
}

async fn verify_channel(g: &Google, row: &Row) -> Result<VerifiedChannel, Error> {
    let old = g.open(row)?;
    let grant = g
        .token(&[("grant_type", "refresh_token"), ("refresh_token", &old)])
        .await?;
    let channel = g.channel(&grant.access).await?;
    if channel.id != row.get::<_, &str>("channel") {
        g.revoke(grant.refresh.as_deref().unwrap_or(&old)).await;
        return Err(Error::Revoked);
    }
    // History compares the claimed ciphertext before writing. A fresh nonce
    // for an unchanged token would invalidate a concurrent history batch.
    let rotated = grant
        .refresh
        .as_deref()
        .filter(|token| *token != old)
        .map(|token| g.seal(&channel.id, token))
        .transpose()?;
    Ok(VerifiedChannel {
        channel,
        access: grant.access,
        rotated,
    })
}

async fn fetch(tx: &Transaction<'_>, g: &Google, row: &Row, period: Period) -> Result<(), Error> {
    let VerifiedChannel {
        channel,
        access,
        rotated,
    } = verify_channel(g, row).await?;
    tx.execute(
        "UPDATE youtube SET credential=coalesce($1,credential),verified=now(),title=$2",
        &[&rotated, &label(&channel.snippet.title)],
    )
    .await?;
    let result = g.reports(&access, period, &channel.id).await?;
    let ids: Vec<_> = result
        .videos
        .iter()
        .filter(|v| v.kind == "SHORTS" && v.untrusted_title.is_some())
        .map(|v| v.video.as_str())
        .collect();
    matching::renew(tx, &ids).await?;
    let body = serde_json::to_string(&result).map_err(|_| Error::Storage)?;
    tx.execute(
        "UPDATE youtube SET report=$1,fetched=now(),problem=NULL,next_run=now()+interval '1 day'",
        &[&body],
    )
    .await?;
    Ok(())
}

async fn refresh(app: &App, service: &Service, manual: Option<Period>) -> Result<(), Error> {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    lock(&tx).await?;
    let now = today(&tx).await?;
    let period = match manual.clone() {
        Some(p) => p.dates(now)?,
        None => Period::recent(now),
    };
    let expired = tx.query_opt(
        "DELETE FROM youtube WHERE verified<=now()-interval '28 days' RETURNING channel,credential",
        &[],
    ).await?;
    if let Some(row) = expired
        && row.get::<_, Option<&str>>(0).is_some()
    {
        let problem = if revoke(service, &row).await {
            "expired"
        } else {
            "expired_revoke_failed"
        };
        tx.execute("INSERT INTO youtube(problem) VALUES ($1)", &[&problem])
            .await?;
    }
    tx.batch_execute(
        "DELETE FROM youtube_links WHERE verified<=now()-interval '28 days';
        DELETE FROM youtube_rejections WHERE verified<=now()-interval '28 days';
        UPDATE youtube SET report=NULL,fetched=NULL WHERE fetched<=now()-interval '28 days';",
    )
    .await?;
    let row=tx.query_opt("SELECT * FROM youtube WHERE channel IS NOT NULL AND ($1 OR next_run<=now()) FOR UPDATE",&[&manual.is_some()]).await?;
    let Some(row) = row else {
        tx.commit().await?;
        return if manual.is_some() {
            Err(Error::Revoked)
        } else {
            Ok(())
        };
    };
    let result = match &service.0 {
        Some(g) => fetch(&tx, g, &row, period).await,
        None => Err(Error::Storage),
    };
    match result {
        Err(Error::Revoked) => {
            tx.batch_execute(
                "DELETE FROM youtube; INSERT INTO youtube(problem) VALUES ('revoked')",
            )
            .await?;
        }
        Err(Error::Database) => return Err(Error::Database),
        Err(_) => {
            tx.batch_execute("UPDATE youtube SET problem='sync',next_run=now()+interval '1 hour'")
                .await?;
        }
        Ok(()) => (),
    }
    tx.commit().await?;
    result
}

pub(crate) async fn worker(app: App, service: Service) {
    tokio::spawn(history::worker(app.clone(), service.clone()));
    loop {
        let _ = refresh(&app, &service, None).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

async fn manual(
    State(app): State<App>,
    Extension(service): Extension<Service>,
    Json(period): Json<Period>,
) -> Result<Json<bool>, Error> {
    refresh(&app, &service, Some(period)).await?;
    Ok(Json(true))
}

async fn revoke(service: &Service, row: &Row) -> bool {
    if let Some(g) = &service.0
        && let Ok(token) = g.open(row)
    {
        return g.revoke(&token).await;
    }
    false
}

pub(crate) async fn forget(tx: &Transaction<'_>, service: &Service) -> Result<bool, Error> {
    lock(tx).await?;
    let row = tx
        .query_opt("DELETE FROM youtube RETURNING channel,credential", &[])
        .await?;
    if let Some(row) = row
        && row.get::<_, Option<&str>>(0).is_some()
    {
        return Ok(revoke(service, &row).await);
    }
    Ok(true)
}

async fn disconnect(
    State(app): State<App>,
    Extension(service): Extension<Service>,
) -> Result<Json<Value>, Error> {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let revoked = forget(&tx, &service).await?;
    tx.commit().await?;
    Ok(Json(json!({"revoked":revoked})))
}

#[derive(Deserialize)]
struct Permission {
    enabled: bool,
    connected_at: DateTime<Utc>,
}

async fn agents(State(app): State<App>, Json(p): Json<Permission>) -> Result<Json<bool>, Error> {
    let db = app.connect().await?;
    if db
        .execute(
            "UPDATE youtube SET agents=$1 WHERE channel IS NOT NULL AND connected_at=$2",
            &[&p.enabled, &p.connected_at],
        )
        .await?
        != 1
    {
        return Err(Error::YoutubeChanged);
    }
    Ok(Json(true))
}

#[derive(Deserialize)]
struct Link {
    video: String,
    media_id: Option<String>,
    expected: Option<String>,
    fetched: DateTime<Utc>,
}

async fn link(State(app): State<App>, Json(p): Json<Link>) -> Result<Json<bool>, Error> {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    lock(&tx).await?;
    let row=tx.query_opt("SELECT channel,report FROM youtube WHERE fetched=$1 AND fetched>now()-interval '28 days' AND verified>now()-interval '28 days' FOR UPDATE",&[&p.fetched]).await?.ok_or(Error::YoutubeLink)?;
    let reports: Reports = serde_json::from_str(row.get(1)).map_err(|_| Error::Storage)?;
    if links(&tx).await?.get(&p.video) != p.expected.as_ref() {
        return Err(Error::YoutubeLink);
    }
    if let Some(post) = &p.media_id {
        let eligible = reports
            .videos
            .iter()
            .any(|v| v.video == p.video && v.kind == "SHORTS" && v.untrusted_title.is_some());
        if !eligible
            || !matching::board(&tx)
                .await?
                .is_some_and(|b| b.allows_link(&p.video, post))
        {
            return Err(Error::YoutubeLink);
        }
    }
    matching::save(&tx, &p.video, p.expected.as_deref(), p.media_id.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(true))
}
