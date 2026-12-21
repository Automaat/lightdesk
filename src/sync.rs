use crate::{
    App, Error, Report, dashboard, data,
    meta::Meta,
    oauth::{CALLBACK, Grant},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    response::Redirect,
    routing::{get, post},
};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::OwnedMutexGuard;
use tokio_postgres::{GenericClient, Row};

pub(crate) fn callbacks() -> Router<App> {
    Router::new().route(CALLBACK, get(callback))
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/instagram", get(status))
        .route("/api/instagram/start", post(start))
        .route("/api/instagram/manual", post(manual))
        .route("/api/instagram/disconnect", post(disconnect))
        .route("/api/instagram/schedule", post(schedule))
        .route(
            "/api/sync",
            post(|State(app): State<App>| run(app, Mode::Recent)),
        )
        .route(
            "/api/backfill",
            post(|State(app): State<App>| run(app, Mode::Older)),
        )
        .route("/api/export", get(export))
        .route("/api/erase", post(erase))
}

type Time = DateTime<Utc>;
async fn state(db: &impl GenericClient) -> Result<Row, Error> {
    Ok(db
        .query_one(
            "SELECT i.*,p.account_id FROM instagram i LEFT JOIN profile p USING(one)",
            &[],
        )
        .await?)
}

async fn store(db: &impl GenericClient, grant: &Grant, blob: Vec<u8>) -> Result<(), Error> {
    db.execute(
        "UPDATE instagram SET credential=$1,issued_at=now(),expires_at=$2,disabled=false",
        &[&blob, &grant.expires],
    )
    .await?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Recent,
    Older,
    Timer,
}

impl App {
    pub fn guard(&self) -> Result<OwnedMutexGuard<()>, Error> {
        self.sync.clone().try_lock_owned().map_err(|_| Error::Busy)
    }

    fn connected(&self, row: &Row) -> bool {
        if row.get::<_, bool>("disabled") {
            return false;
        }
        if row.get::<_, Option<Time>>("expires_at").is_some() {
            self.oauth.is_some()
        } else {
            self.meta.is_some()
        }
    }

    pub async fn ready(&self) -> Result<bool, Error> {
        Ok(self.connected(&state(&self.connect().await?).await?))
    }

    pub(crate) async fn publisher(&self) -> Result<Meta, Error> {
        self.source(&state(&self.connect().await?).await?).await
    }

    async fn source(&self, row: &Row) -> Result<Meta, Error> {
        if !self.connected(row) {
            return Err(Error::NotConnected);
        }
        let Some(expires) = row.get::<_, Option<Time>>("expires_at") else {
            return self.meta.as_deref().cloned().ok_or(Error::NotConnected);
        };
        let auth = self.oauth.as_ref().ok_or(Error::NotConnected)?;
        let now = Utc::now();
        if expires <= now {
            return Err(Error::Access);
        }
        let account = row
            .get::<_, Option<String>>("account_id")
            .ok_or(Error::Storage)?;
        let source = auth.open(account, row.get("credential"))?;
        if expires > now + Duration::days(7)
            || row.get::<_, Time>("issued_at") > now - Duration::days(1)
        {
            return Ok(source);
        }
        let grant = auth.refresh(source).await?;
        store(&self.connect().await?, &grant, auth.seal(&grant.source)?).await?;
        Ok(grant.source)
    }

    async fn snapshot(&self, row: &Row, older: bool) -> Result<(), Error> {
        let cursor = if older {
            Some(
                row.get::<_, Option<String>>("older_cursor")
                    .ok_or(Error::History)?,
            )
        } else {
            None
        };
        let mut source = self.source(row).await?;
        let followers = source.identity().await?;
        if row
            .get::<_, Option<String>>("account_id")
            .is_some_and(|id| id != source.account)
        {
            return Err(Error::Account);
        }
        let days = source.daily(28).await?;
        let (posts, next) = source.fetch(cursor).await?;
        let audience = if older {
            None
        } else {
            Some((
                source.demographic("country").await?,
                source.demographic("city").await?,
            ))
        };
        if !posts.is_empty() {
            data::validate(&posts)?
        }
        let mut db = self.connect().await?;
        let tx = db.transaction().await?;
        Self::bind(&tx, &source.account).await?;
        Self::insert(&tx, &posts).await?;
        if let Some((countries, cities)) = audience {
            tx.execute(
                "INSERT INTO account_history(observed_at,followers,countries,cities) VALUES(now(),$1,$2::text::jsonb,$3::text::jsonb)",
                &[&followers,&countries,&cities],
            ).await?;
        }
        for (end, reach) in days {
            let sql = "INSERT INTO daily_reach VALUES($1,$2)
                ON CONFLICT(period_end) DO UPDATE SET reach=excluded.reach";
            tx.execute(sql, &[&end, &reach]).await?;
        }
        tx.execute(
            "UPDATE instagram SET
            older_cursor=CASE WHEN $1 OR last_success IS NULL OR (NOT extended_insights AND older_cursor IS NULL) THEN $2 ELSE older_cursor END,
            extended_insights=extended_insights OR NOT $1,
            last_success=CASE WHEN $1 THEN last_success ELSE now() END,
            failures=0,problem=NULL,retry_at=NULL,
            next_run=CASE WHEN scheduled AND NOT $1 THEN now()+interval '1 day' ELSE next_run END",
            &[&older, &next],
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn attempt(&self, mode: Mode) -> Result<(), Error> {
        let _guard = self.guard()?;
        let db = self.connect().await?;
        let row = state(&db).await?;
        let now = Utc::now();
        if mode == Mode::Timer
            && (!row.get::<_, bool>("scheduled")
                || row
                    .get::<_, Option<Time>>("next_run")
                    .is_none_or(|t| t > now))
        {
            return Ok(());
        }
        if let Some(retry) = row.get::<_, Option<Time>>("retry_at")
            && retry > now
        {
            return Err(Error::Quota((retry - now).num_seconds()));
        }
        let result = self.snapshot(&row, mode == Mode::Older).await;
        if let Err(ref err) = result {
            if matches!(err, Error::History) {
                return result;
            }
            let failures = row.get::<_, i32>("failures");
            let (reason, delay) = retry(err, failures);
            let quota = if matches!(err, Error::Quota(_)) {
                delay
            } else {
                None
            };
            let pause = delay.is_none()
                && (mode != Mode::Older
                    || matches!(
                        err,
                        Error::Access | Error::Account | Error::Storage | Error::NotConnected
                    ));
            let next = delay.map(|n| now + Duration::seconds(n));
            let blocked = quota.map(|n| Utc::now() + Duration::seconds(n));
            db.execute(
                "UPDATE instagram SET problem=$1,failures=failures+1,retry_at=$2,
                inbox_binding=CASE WHEN $1='access' THEN NULL ELSE inbox_binding END,
                scheduled=scheduled AND NOT $3,
                next_run=CASE WHEN $3 OR NOT scheduled THEN NULL WHEN $4 THEN next_run ELSE $5 END",
                &[&reason, &blocked, &pause, &(mode == Mode::Older), &next],
            )
            .await?;
        }
        result
    }
}

fn retry(err: &Error, failures: i32) -> (&'static str, Option<i64>) {
    match err {
        Error::Quota(n) => ("quota", Some(*n)),
        Error::Temporary | Error::Database => (
            "temporary",
            Some((300_i64 << failures.clamp(0, 7)).min(21600)),
        ),
        Error::Account | Error::Access | Error::NotConnected | Error::Storage => ("access", None),
        _ => ("invalid", None),
    }
}

pub async fn worker(app: App) {
    if app.oauth.is_none() && app.meta.is_none() {
        return;
    }
    loop {
        let _ = app.attempt(Mode::Timer).await;
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    }
}

async fn run(app: App, mode: Mode) -> Result<Json<Report>, Error> {
    let job = app.clone();
    tokio::spawn(async move { job.attempt(mode).await })
        .await
        .map_err(|_| Error::Temporary)??;
    dashboard(State(app)).await
}

async fn status(State(app): State<App>) -> Result<Json<Value>, Error> {
    let db = app.connect().await?;
    let row = state(&db).await?;
    let latest = db
        .query_one(
            "SELECT (SELECT followers FROM account_history ORDER BY observed_at DESC LIMIT 1),
        (SELECT reach FROM daily_reach ORDER BY period_end DESC LIMIT 1),
        (SELECT max(period_end) FROM daily_reach)",
            &[],
        )
        .await?;
    Ok(Json(json!({
        "can_login":app.oauth.is_some(),"manual":app.meta.is_some(),"stored":row.get::<_,Option<Time>>("expires_at").is_some(),"connected":app.connected(&row),
        "has_data":row.get::<_,Option<String>>("account_id").is_some(),
        "scheduled":row.get::<_,bool>("scheduled"),
        "last_success":row.get::<_,Option<Time>>("last_success"),
        "next_run":row.get::<_,Option<Time>>("next_run"),
        "retry_at":row.get::<_,Option<Time>>("retry_at"),
        "problem":row.get::<_,Option<String>>("problem"),
        "expires":row.get::<_,Option<Time>>("expires_at"),
        "older":row.get::<_,Option<String>>("older_cursor").is_some(),
        "followers":latest.get::<_,Option<i64>>(0),"reach":latest.get::<_,Option<i64>>(1),
        "period_end":latest.get::<_,Option<Time>>(2),
    })))
}

async fn start(State(app): State<App>) -> Result<Json<String>, Error> {
    let _guard = app.guard()?;
    Ok(Json(
        app.oauth
            .as_ref()
            .ok_or(Error::NotConnected)?
            .start()
            .await?,
    ))
}

#[derive(Deserialize)]
struct Callback {
    state: String,
    code: Option<String>,
}

async fn authorize(app: &App, query: Callback) -> Result<(), Error> {
    let _guard = app.guard()?;
    let oauth = app.oauth.as_ref().ok_or(Error::NotConnected)?;
    let grant = oauth.exchange(&query.state, query.code.as_deref()).await?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    App::bind(&tx, &grant.source.account).await?;
    store(&tx, &grant, oauth.seal(&grant.source)?).await?;
    tx.execute(
        "UPDATE instagram SET inbox_binding=$1, inbox_since=now()",
        &[&oauth.inbox_binding()],
    )
    .await?;
    tx.execute(
        "UPDATE instagram SET problem=NULL,failures=0 WHERE retry_at IS NULL OR retry_at<=now()",
        &[],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn callback(State(app): State<App>, Query(query): Query<Callback>) -> Redirect {
    let result = match authorize(&app, query).await {
        Ok(()) => "connected",
        Err(Error::Account) => "account",
        _ => "failed",
    };
    Redirect::to(&format!("http://127.0.0.1:8790/?instagram={result}"))
}

async fn manual(State(app): State<App>) -> Result<Json<Value>, Error> {
    let _guard = app.guard()?;
    let mut source = app.meta.as_deref().cloned().ok_or(Error::NotConnected)?;
    let mut db = app.connect().await?;
    let row = state(&db).await?;
    if !row.get::<_, bool>("disabled") {
        return Err(Error::Busy);
    }
    if let Some(t) = row.get::<_, Option<Time>>("retry_at")
        && t > Utc::now()
    {
        return Err(Error::Quota((t - Utc::now()).num_seconds()));
    }
    source.identity().await?;
    source.check_access().await?;
    let tx = db.transaction().await?;
    App::bind(&tx, &source.account).await?;
    tx.execute(
        "UPDATE instagram SET disabled=false,problem=NULL,failures=0",
        &[],
    )
    .await?;
    tx.commit().await?;
    status(State(app)).await
}

async fn schedule(State(app): State<App>, body: String) -> Result<Json<Value>, Error> {
    let _guard = app.guard()?;
    let enabled = match body.as_str() {
        "on" => true,
        "off" => false,
        _ => return Err(Error::Invalid),
    };
    if enabled && !app.ready().await? {
        return Err(Error::NotConnected);
    }
    let sql = "UPDATE instagram SET scheduled=$1,
        next_run=CASE WHEN $1 THEN greatest(now(),retry_at) END";
    app.connect().await?.execute(sql, &[&enabled]).await?;
    status(State(app)).await
}

async fn clear(app: &App, erase: bool, youtube: &crate::youtube::Service) -> Result<bool, Error> {
    let _guard = app.guard()?;
    if let Some(oauth) = &app.oauth {
        oauth.cancel().await
    }
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let mut revoked = true;
    if erase {
        revoked = crate::youtube::forget(&tx, youtube).await?;
        tx.query_one("SELECT one FROM instagram FOR UPDATE", &[])
            .await?;
        tx.batch_execute("DELETE FROM weekly_plans;DELETE FROM archive_sync;DELETE FROM snapshots;DELETE FROM profile;DELETE FROM daily_reach;
            DELETE FROM account_history;DELETE FROM instagram;INSERT INTO instagram(disabled) VALUES(true);").await?;
    } else {
        tx.batch_execute(
            "DELETE FROM content_covers;
            UPDATE publication_jobs SET phase='cancelled' WHERE phase IN ('queued','processing');
            UPDATE publication_jobs SET phase='uncertain' WHERE phase='sending';",
        )
        .await?;
        tx.execute("DELETE FROM post_reviews WHERE decision='approve'", &[])
            .await?;
        tx.execute(
            "UPDATE instagram SET credential=NULL,issued_at=NULL,expires_at=NULL,disabled=true,
            inbox_binding=NULL,inbox_since=NULL,
            scheduled=false,next_run=NULL,problem=NULL,failures=0",
            &[],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(revoked)
}

async fn disconnect(State(app): State<App>) -> Result<Json<Value>, Error> {
    clear(&app, false, &Default::default()).await?;
    status(State(app)).await
}

async fn erase(
    State(app): State<App>,
    youtube: Option<axum::Extension<crate::youtube::Service>>,
    body: String,
) -> Result<Json<Value>, Error> {
    if body != "ERASE" {
        return Err(Error::Confirm);
    }
    let revoked = clear(&app, true, &youtube.map(|v| v.0).unwrap_or_default()).await?;
    let Json(mut data) = status(State(app)).await?;
    data["youtube_revoked"] = json!(revoked);
    Ok(Json(data))
}

async fn export(State(app): State<App>) -> Result<impl axum::response::IntoResponse, Error> {
    let db = app.connect().await?;
    let query = "SELECT json_build_object(
        'topics',ARRAY(SELECT json_build_object('media_id',media_id,'topic',topic) FROM post_topics ORDER BY media_id),
        'agent_reads',ARRAY(SELECT json_build_object('time',recorded_at,'tool',tool,'count',result_count) FROM agent_reads ORDER BY id),
        'experiments',ARRAY(SELECT json_build_object('id',id::text,'created',created,'updated',updated,'design',design::json,'cohorts',cohorts::json) FROM experiments ORDER BY id),
        'posts',ARRAY(SELECT row_to_json(s) FROM (SELECT p.account_id,m.* FROM snapshots m CROSS JOIN profile p ORDER BY observed_at,media_id) s),
        'followers',ARRAY(SELECT row_to_json(h) FROM account_history h ORDER BY observed_at),
        'daily_reach',ARRAY(SELECT row_to_json(d) FROM daily_reach d ORDER BY period_end))::text";
    let body: String = db.query_one(query, &[]).await?.get(0);
    Ok((
        [
            ("content-type", "application/json"),
            (
                "content-disposition",
                "attachment; filename=lightdesk-history.json",
            ),
        ],
        body,
    ))
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
