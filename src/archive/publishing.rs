pub(super) mod artifacts;
pub(super) mod channels;
mod manual;
pub(crate) mod measurements;
#[cfg(test)]
pub(super) mod tests;
mod worker;

use super::{
    App, Config, Error, Extension, Json, Path, Reply, Router, Scope, State, Value, copy, get, json,
    post,
};
use crate::meta::delivery::Delivery;
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use std::sync::Arc;
pub(crate) use worker::worker;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/api/channels/example.zip", get(channels::example))
        .route("/api/plan/{week}/channels", post(channels::handle))
        .route("/api/plan/{week}/manual", post(manual::handle))
        .route("/api/plan/{week}/results", get(measurements::list))
        .route("/api/publications", get(list).post(control))
        .route("/api/plan/{week}/queue", post(enqueue))
}

#[derive(Deserialize)]
struct Approved {
    day: i16,
    creative: String,
    channel: String,
    at: String,
    text: Copy,
}
#[derive(Deserialize)]
struct Copy {
    hook: String,
    caption: String,
    cta: String,
    alt: Vec<String>,
}

impl Approved {
    fn caption(&self) -> String {
        [&self.text.hook, &self.text.caption, &self.text.cta]
            .into_iter()
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn instant(&self) -> Result<DateTime<Utc>, Error> {
        DateTime::parse_from_rfc3339(&self.at)
            .map(|d| d.to_utc())
            .map_err(|_| Error::Publication)
    }
}

async fn approved(
    app: &App,
    cfg: Arc<Config>,
    week: NaiveDate,
    token: &str,
) -> Result<(String, Approved), Error> {
    let board = copy::reviewed(app, Extension(Some(cfg)), week).await?;
    let account = board["account"].as_str().ok_or(Error::Account)?;
    let card = board["cards"]
        .as_array()
        .and_then(|v| {
            v.iter()
                .find(|c| c["state"] == "approve" && c["ready"] == true && c["expected"] == token)
        })
        .ok_or(Error::PlanChanged)?;
    let item: Approved = serde_json::from_value(card.clone()).map_err(|_| Error::PlanChanged)?;
    Ok((account.to_owned(), item))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    expected: String,
    #[serde(default)]
    live: bool,
    confirm: Option<String>,
}

async fn enqueue(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
    Json(req): Json<Request>,
) -> Reply {
    let _guard = app.guard()?;
    let cfg = scope.0.ok_or(Error::Archive)?;
    let (account, item) = approved(&app, cfg.clone(), week, &req.expected).await?;
    let due = item.instant()?;
    if due <= Utc::now() {
        return Err(Error::Publication);
    }
    let db = app.connect().await?;
    artifacts::collect(&db, &item).await?;
    if req.live {
        if req.confirm.as_deref() != Some("PUBLISH") || Delivery::load().is_none() {
            return Err(Error::Publication);
        }
        app.publisher()
            .await?
            .preflight(&account, item.channel == "stories")
            .await?;
    }
    let sql="INSERT INTO publication_jobs(library,monday,day,trips,approval,live,local_time,due,next_run,account)
        SELECT c.library,c.monday,c.day,c.trips,$2,$3,$4,$5,$5,$6 FROM creative_versions c
        WHERE c.version=$1 AND c.chosen
        AND (NOT $3 OR NOT EXISTS(SELECT FROM manual_posts m WHERE (m.library,m.monday,m.day)=(c.library,c.monday,c.day))) AND NOT (SELECT publishing_paused FROM instagram)
        ON CONFLICT DO NOTHING RETURNING id::text";
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[
        &item.creative,
        &req.expected,
        &req.live,
        &item.at,
        &due,
        &account,
    ];
    let row = match db.query_opt(sql, args).await? {
        Some(v) => v,
        None => db
            .query_opt(
                "SELECT id::text FROM publication_jobs WHERE approval=$1 AND live=$2",
                &[&req.expected, &req.live],
            )
            .await?
            .ok_or(Error::Publication)?,
    };
    Ok(Json(json!({"id":row.get::<_,String>(0)})))
}

async fn list(State(app): State<App>, scope: Scope) -> Reply {
    let cfg = scope.0.ok_or(Error::Archive)?;
    let db = app.connect().await?;
    let paused: bool = db
        .query_one("SELECT publishing_paused FROM instagram", &[])
        .await?
        .get(0);
    let allowed: Vec<_> = cfg.trips.iter().copied().collect();
    let rows=db.query("SELECT id::text,monday,day,live,local_time,phase,problem,media,attempts,next_run,approval
        FROM publication_jobs WHERE library=$1 AND trips <@ $2 AND (account IS NULL OR account=(SELECT account_id FROM profile))
        ORDER BY (phase IN ('queued','processing','sending','uncertain')) DESC,publication_jobs.id DESC",
        &[&cfg.library,&allowed]).await?;
    let jobs:Vec<Value>=rows.iter().map(|r|json!({
        "id":r.get::<_,String>(0),"week":r.get::<_,NaiveDate>(1),"day":r.get::<_,i16>(2),
        "live":r.get::<_,bool>(3),"at":r.get::<_,String>(4),"phase":r.get::<_,String>(5),
        "problem":r.get::<_,Option<String>>(6),"media":r.get::<_,Option<String>>(7),
        "attempts":r.get::<_,i32>(8),"next":r.get::<_,DateTime<Utc>>(9),"approval":r.get::<_,String>(10)
    })).collect();
    Ok(Json(
        json!({"jobs":jobs,"paused":paused,"live":Delivery::load().is_some() && app.ready().await?}),
    ))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Control {
    Pause,
    Resume,
    Cancel { id: String },
}

// Keep the stop control usable during a long upload. The final send
// transition checks both switches atomically before making the request.
async fn control(State(app): State<App>, scope: Scope, Json(input): Json<Control>) -> Reply {
    let cfg = scope.0.ok_or(Error::Archive)?;
    let db = app.connect().await?;
    match input {
        Control::Pause | Control::Resume => {
            db.execute(
                "UPDATE instagram SET publishing_paused=$1",
                &[&matches!(input, Control::Pause)],
            )
            .await?;
        }
        Control::Cancel { id } => {
            let trips: Vec<_> = cfg.trips.iter().copied().collect();
            let sql="UPDATE publication_jobs SET phase='cancelled',problem=NULL
                WHERE library=$1 AND id::text=$2 AND trips <@ $3 AND phase IN ('queued','processing')";
            if db.execute(sql, &[&cfg.library, &id, &trips]).await? != 1 {
                return Err(Error::Publication);
            }
        }
    }
    Ok(Json(json!({"saved":true})))
}
