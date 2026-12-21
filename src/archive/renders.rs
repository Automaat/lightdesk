mod audio;
mod engine;
#[cfg(test)]
mod tests;
use super::{
    App, Config, Error, Extension, Json, Path, Reply, Router, Scope, State, Value, get, json,
    planner, post,
};
use axum::{
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::NaiveDate;
pub(crate) use engine::Engine;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use tokio::sync::Mutex;

static RENDER: Mutex<()> = Mutex::const_new(());
type Files = BTreeMap<String, Vec<u8>>;
type Renderer = Extension<Option<Arc<Engine>>>;

pub(super) fn routes(engine: Option<Engine>) -> Router<App> {
    Router::new()
        .route("/api/plan/{week}/renders", get(list).post(create))
        .route("/api/plan/{week}/renders/{version}", post(select))
        .route("/api/plan/{week}/renders/{version}/{name}", get(file))
        .layer(Extension(engine.map(Arc::new)))
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Still,
    Carousel,
    Reel,
    Story,
    Makingof,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    asset: String,
    revision: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: String,
    day: u8,
    kind: Kind,
    focus: u8,
    order: Vec<Reference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio: Option<audio::Choice>,
}

#[derive(Serialize)]
struct Source {
    trip: i64,
    asset: i64,
    revision: String,
    kind: String,
    decisions: Value,
}

#[derive(Serialize)]
struct Job {
    week: NaiveDate,
    request: Request,
    sources: Vec<Source>,
}

pub(super) fn hash(data: &[u8]) -> String {
    digest(&SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Job {
    fn new(week: NaiveDate, plan: &Value, request: Request) -> Result<Self, Error> {
        if plan["approved"] != true || request.version != plan["version"] {
            return Err(Error::PlanChanged);
        }
        let card = plan["cards"]
            .as_array()
            .and_then(|v| v.iter().find(|c| c["slot"]["day"] == request.day))
            .ok_or(Error::Plan)?;
        if !(1..=10).contains(&request.order.len()) || request.focus > 100 {
            return Err(Error::Plan);
        }
        let mut sources = vec![];
        let mut unique = BTreeSet::new();
        for r in &request.order {
            if !unique.insert(&r.revision) {
                return Err(Error::Plan);
            }
            let a = plan["choices"]
                .as_array()
                .and_then(|v| {
                    v.iter().find(|a| {
                        a["asset"] == r.asset && a["revision"] == r.revision && a["ready"] == true
                    })
                })
                .ok_or(Error::PlanChanged)?;
            sources.push(Source {
                trip: a["trip"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or(Error::Plan)?,
                asset: r.asset.parse().map_err(|_| Error::Plan)?,
                revision: r.revision.clone(),
                kind: a["kind"].as_str().ok_or(Error::Plan)?.to_owned(),
                decisions: a["decisions"].clone(),
            });
        }
        let count = sources.len();
        let photos = sources.iter().filter(|s| s.kind != "video").count();
        let valid = match request.kind {
            Kind::Still => count == 1 && photos == 1,
            Kind::Carousel => count >= 2 && count == photos,
            Kind::Makingof => count >= 2 && photos == 1 && sources[count - 1].kind != "video",
            Kind::Story | Kind::Reel => true,
        };
        let album = matches!(request.kind, Kind::Still | Kind::Carousel);
        if album != request.audio.is_none()
            || request.cover.is_some_and(|index| album || index >= count)
            || !valid
            || !request
                .order
                .iter()
                .any(|r| r.asset == card["slot"]["asset"] && r.revision == card["slot"]["revision"])
        {
            return Err(Error::Plan);
        }
        Ok(Self {
            week,
            request,
            sources,
        })
    }

    fn key(&self, library: &str) -> String {
        hash(&serde_json::to_vec(&("cinebase-v1", library, self)).unwrap())
    }
}

async fn context(app: &App, scope: Scope, week: NaiveDate) -> Result<(Arc<Config>, Value), Error> {
    let cfg = scope.0.clone().ok_or(Error::Archive)?;
    let plan = planner::read(State(app.clone()), scope, Path(week))
        .await?
        .0;
    Ok((cfg, plan))
}

async fn versions(app: &App, scope: Scope, week: NaiveDate) -> Result<Vec<Value>, Error> {
    let (cfg, plan) = context(app, scope, week).await?;
    current_versions(app, &cfg, week, &plan).await
}

pub(super) async fn current_versions(
    app: &App,
    cfg: &Config,
    week: NaiveDate,
    plan: &Value,
) -> Result<Vec<Value>, Error> {
    if plan["approved"] != true {
        return Ok(vec![]);
    }
    let mut result = vec![];
    let sql = "SELECT job,version,request,chosen FROM creative_versions WHERE library=$1
        AND monday=$2 AND plan_version=$3 ORDER BY created_at DESC";
    let rows = app
        .connect()
        .await?
        .query(
            sql,
            &[
                &cfg.library,
                &week,
                &plan["version"].as_str().ok_or(Error::Plan)?,
            ],
        )
        .await?;
    for row in rows {
        let request: Request = serde_json::from_str(row.get(2)).map_err(|_| Error::Database)?;
        if let Ok(job) = Job::new(week, plan, request)
            && job.key(&cfg.library) == row.get::<_, String>(0)
        {
            result.push(json!({"version":row.get::<_,String>(1),"request":job.request,"chosen":row.get::<_,bool>(3)}));
        }
    }
    Ok(result)
}

async fn list(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
    engine: Renderer,
) -> Reply {
    let versions = versions(&app, scope, week).await?;
    Ok(Json(
        json!({"enabled":engine.0.is_some(),"versions":versions}),
    ))
}

async fn create(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
    engine: Renderer,
    Json(mut request): Json<Request>,
) -> Reply {
    let engine = engine.0.ok_or(Error::Render)?;
    let guard = RENDER.try_lock().map_err(|_| Error::Busy)?;
    let (cfg, plan) = context(&app, scope.clone(), week).await?;
    let music = audio::take_music(&mut request.audio)?;
    let job = Job::new(week, &plan, request.clone())?;
    let key = job.key(&cfg.library);
    if let Some(row) = app
        .connect()
        .await?
        .query_opt(
            "SELECT version FROM creative_versions WHERE job=$1",
            &[&key],
        )
        .await?
    {
        let version: String = row.get(0);
        if !intact(&app.connect().await?, &version).await? {
            return Err(Error::PlanChanged);
        }
        return Ok(Json(json!({"version":version,"reused":true})));
    }
    let inputs = cfg.clone();
    let files = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        engine.render(&inputs, &job, music.as_deref())
    })
    .await
    .map_err(|_| Error::Render)?
    .map_err(|_| Error::Render)?;
    let _guard = app.guard()?;
    let (_, updated) = context(&app, scope, week).await?;
    let job = Job::new(week, &updated, request)?;
    if job.key(&cfg.library) != key {
        return Err(Error::PlanChanged);
    }
    let id = store(&app, &cfg.library, &job, &key, files).await?;
    Ok(Json(json!({"version":id,"reused":false})))
}

pub(super) fn version_id(key: &str, files: &Files) -> String {
    let manifest: Vec<_> = files
        .iter()
        .map(|(name, data)| (name.as_str(), hash(data)))
        .collect();
    manifest_id(key, &manifest)
}

fn manifest_id(key: &str, manifest: &[(&str, String)]) -> String {
    hash(&serde_json::to_vec(&(key, manifest)).unwrap())
}

pub(super) async fn intact(db: &tokio_postgres::Client, version: &str) -> Result<bool, Error> {
    let rows = db.query("SELECT job,name,encode(sha256(bytes),'hex') FROM creative_versions JOIN creative_files USING(version) WHERE version=$1 ORDER BY name COLLATE \"C\"", &[&version]).await?;
    let Some(first) = rows.first() else {
        return Ok(false);
    };
    let manifest: Vec<_> = rows.iter().map(|r| (r.get(1), r.get(2))).collect();
    Ok(manifest_id(first.get(0), &manifest) == version)
}

async fn store(
    app: &App,
    library: &str,
    job: &Job,
    key: &str,
    files: Files,
) -> Result<String, Error> {
    let id = version_id(key, &files);
    let trips: Vec<_> = job.sources.iter().map(|s| s.trip).collect();
    let body = serde_json::to_string(&job.request).map_err(|_| Error::Plan)?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let sql =
        "INSERT INTO creative_versions(library,monday,day,plan_version,trips,job,version,request)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(job) DO NOTHING";
    if tx
        .execute(
            sql,
            &[
                &library,
                &job.week,
                &i16::from(job.request.day),
                &job.request.version,
                &trips,
                &key,
                &id,
                &body,
            ],
        )
        .await?
        == 0
    {
        return Ok(tx
            .query_one(
                "SELECT version FROM creative_versions WHERE job=$1",
                &[&key],
            )
            .await?
            .get(0));
    }
    for (name, data) in files {
        tx.execute(
            "INSERT INTO creative_files(version,name,bytes) VALUES($1,$2,$3)",
            &[&id, &name, &data],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    expected: String,
}

async fn select(
    State(app): State<App>,
    scope: Scope,
    Path((week, id)): Path<(NaiveDate, String)>,
    Json(pick): Json<Pick>,
) -> Reply {
    let _guard = app.guard()?;
    let cfg = scope.0.clone().ok_or(Error::Archive)?;
    let rows = versions(&app, scope, week).await?;
    let row = rows
        .iter()
        .find(|r| r["version"] == id)
        .ok_or(Error::PlanChanged)?;
    if !intact(&app.connect().await?, &id).await? {
        return Err(Error::PlanChanged);
    }
    let day = &row["request"]["day"];
    let chosen = rows
        .iter()
        .find(|r| r["request"]["day"] == *day && r["chosen"] == true)
        .and_then(|r| r["version"].as_str())
        .unwrap_or_default();
    if chosen != pick.expected {
        return Err(Error::PlanChanged);
    }
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let sql = "UPDATE creative_versions SET chosen=false WHERE library=$1 AND monday=$2 AND day=$3 AND chosen";
    tx.execute(
        sql,
        &[
            &cfg.library,
            &week,
            &(day.as_u64().ok_or(Error::Plan)? as i16),
        ],
    )
    .await?;
    if tx
        .execute(
            "UPDATE creative_versions SET chosen=true WHERE version=$1",
            &[&id],
        )
        .await?
        != 1
    {
        return Err(Error::PlanChanged);
    }
    tx.execute(
        "UPDATE editorial_copy SET approved=false,version=nextval('copy_versions') WHERE library=$1 AND monday=$2 AND day=$3",
        &[
            &cfg.library,
            &week,
            &(day.as_u64().ok_or(Error::Plan)? as i16),
        ],
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"chosen":id})))
}

fn interval(value: &str, size: i32) -> Option<(i32, i32)> {
    let (from, to) = value.strip_prefix("bytes=")?.split_once('-')?;
    if from.is_empty() {
        let len = to.parse::<i32>().ok()?.min(size);
        return (len > 0).then(|| (size - len, size - 1));
    }
    let start = from.parse::<i32>().ok()?;
    let end = if to.is_empty() {
        size - 1
    } else {
        to.parse::<i32>().ok()?.min(size - 1)
    };
    (start >= 0 && start <= end).then_some((start, end))
}

async fn file(
    State(app): State<App>,
    scope: Scope,
    Path((week, id, name)): Path<(NaiveDate, String, String)>,
    headers: HeaderMap,
) -> Result<Response, Error> {
    if !versions(&app, scope, week)
        .await?
        .iter()
        .any(|r| r["version"] == id)
    {
        return Err(Error::PlanChanged);
    }
    let db = app.connect().await?;
    let size: i32 = db
        .query_opt(
            "SELECT octet_length(bytes) FROM creative_files WHERE version=$1 AND name=$2",
            &[&id, &name],
        )
        .await?
        .ok_or(Error::Stale)?
        .get(0);
    let range = headers.get("range");
    let (start, end) = if let Some(value) = range {
        let Some(span) = value.to_str().ok().and_then(|s| interval(s, size)) else {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [("content-range", format!("bytes */{size}"))],
            )
                .into_response());
        };
        span
    } else {
        (0, size - 1)
    };
    let sql =
        "SELECT substring(bytes FROM $3 FOR $4) FROM creative_files WHERE version=$1 AND name=$2";
    let data: Vec<u8> = db
        .query_opt(sql, &[&id, &name, &(start + 1), &(end - start + 1)])
        .await?
        .ok_or(Error::Stale)?
        .get(0);
    let mime = if name.ends_with(".mp4") {
        "video/mp4"
    } else {
        "image/jpeg"
    };
    let mut res = ([("content-type", mime), ("accept-ranges", "bytes")], data).into_response();
    if range.is_some() {
        *res.status_mut() = StatusCode::PARTIAL_CONTENT;
        res.headers_mut().insert(
            "content-range",
            format!("bytes {start}-{end}/{size}").parse().unwrap(),
        );
    }
    Ok(res)
}
