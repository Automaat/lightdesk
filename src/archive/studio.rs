mod contract;
#[cfg(test)]
mod tests;
mod timeline;

use super::{
    App, Config, Error, Extension, Json, Path, Reply, Router, Scope, State, Value, authorized,
    curation, get, json, post,
};
use anyhow::{Context, ensure};
use cinebase_catalog::Catalog;
use serde::Deserialize;
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Duration};
use timeline::{Action, Timeline};
use tokio_postgres::Transaction;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Studio {
    port: u16,
    cinebase: PathBuf,
    cache: PathBuf,
    projects: Vec<Selection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    trip: i64,
    project: i64,
    assets: Vec<i64>,
}

type Connection = Extension<Option<Arc<Studio>>>;

pub(crate) fn routes(studio: Option<Studio>) -> Router<App> {
    Router::new()
        .route("/api/content/{draft}/studio", get(options))
        .route("/api/content/{draft}/cut", post(edit))
        .layer(Extension(studio.map(Arc::new)))
}

impl Studio {
    pub(crate) fn load() -> anyhow::Result<Option<Self>> {
        let Some(dir) = crate::config_dir() else {
            return Ok(None);
        };
        let path = dir.join("studio.json");
        if !path.try_exists()? {
            return Ok(None);
        }
        let studio: Self = serde_json::from_str(&crate::oauth::private_file(&path)?)
            .context("invalid studio.json")?;
        let mut ids = BTreeSet::new();
        ensure!(
            studio.port > 0
                && studio.cinebase.is_absolute()
                && studio.cache.is_absolute()
                && studio.projects.iter().all(|p| p.trip > 0
                    && p.project > 0
                    && ids.insert(p.project)
                    && (1..=60).contains(&p.assets.len())
                    && p.assets.iter().all(|id| *id > 0)
                    && p.assets.iter().collect::<BTreeSet<_>>().len() == p.assets.len()),
            "invalid Studio selection"
        );
        Ok(Some(studio))
    }

    async fn render(&self, project: i64, revision: Value) -> Result<Value, Error> {
        let job = self
            .request(
                &format!("/api/projects/{project}/timeline/render"),
                Some(revision),
            )
            .await;
        if matches!(job, Err(Error::CutChanged))
            && let Ok(runs) = self.request("/api/direction/runs", None).await
            && runs["busy"] == true
        {
            return Err(Error::StudioBusy);
        }
        job
    }

    async fn request(&self, path: &str, body: Option<Value>) -> Result<Value, Error> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| Error::Studio)?;
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let req = match body {
            Some(data) => client.post(url).header("X-Cinebase", "1").json(&data),
            None => client.get(url),
        };
        let mut response = req.send().await.map_err(|_| Error::Studio)?;
        match response.status().as_u16() {
            200 => (),
            409 => return Err(Error::CutChanged),
            422 => return Err(Error::CutInput),
            _ => return Err(Error::Studio),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Studio)? {
            if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
                return Err(Error::Studio);
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| Error::Studio)
    }
}

async fn options(
    State(app): State<App>,
    Path(id): Path<i64>,
    Extension(scope): Scope,
    Extension(studio): Connection,
) -> Reply {
    let mut projects = vec![];
    if let (Some(cfg), Some(studio)) = (scope, studio) {
        let last = app
            .connect()
            .await?
            .query_opt(
                "SELECT project FROM reel_projects WHERE draft=$1 AND library=$2",
                &[&id, &cfg.library],
            )
            .await?
            .map(|r| r.get::<_, i64>(0));
        for p in &studio.projects {
            if cfg.trips.contains(&p.trip) && !cfg.library.starts_with("L-") {
                projects.push(json!({"trip":p.trip.to_string(),"project":p.project.to_string(),"count":p.assets.len(),"last":last==Some(p.project)}));
            }
        }
    }
    Ok(Json(json!({"projects":projects})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    revision: String,
    trip: String,
    project: String,
    action: Action,
}

struct Clip {
    id: i64,
    video: bool,
    frames: i64,
}

impl Selection {
    async fn check(
        &self,
        cfg: Arc<Config>,
        tx: &Transaction<'_>,
        version: i64,
    ) -> Result<Vec<Clip>, Error> {
        let trip = self.trip;
        let ready = curation::candidates(
            tx,
            &cfg.library,
            &cfg.trips.iter().copied().collect::<Vec<_>>(),
        )
        .await?;
        let project = self.project;
        let ids = self.assets.clone();
        tokio::task::spawn_blocking(move || {
            let db = Catalog::read_view(&cfg.catalog).map_err(|_| Error::Studio)?;
            let projects = db.projects(trip).map_err(|_| Error::Studio)?;
            if cfg.library.starts_with("L-")
                || !projects.iter().any(|p| {
                    p.id == project
                        && p.kind == "reel"
                        && p.trip == trip
                        && p.version == version
                        && p.assets == ids.iter().copied().collect()
                })
            {
                return Err(Error::CutChanged);
            }
            let live = cfg.read(trip).map_err(|_| Error::CutChanged)?;
            ids.into_iter()
                .map(|id| {
                    let item = live.get(&id).ok_or(Error::CutChanged)?;
                    if !item.edits.contains(&format!("{project}@{version}"))
                        || !ready.iter().any(|a| {
                            a.ready
                                && a.trip == trip.to_string()
                                && a.asset == id.to_string()
                                && a.revision == item.revision
                        })
                    {
                        return Err(Error::CutChanged);
                    }
                    let video = item.kind == "video";
                    Ok(Clip {
                        id,
                        video,
                        frames: if video {
                            (item.duration.clamp(0, 4000) * 30) / 1000
                        } else {
                            90
                        },
                    })
                })
                .collect()
        })
        .await
        .map_err(|_| Error::Studio)?
    }
}

async fn edit(
    State(app): State<App>,
    scope: Scope,
    Extension(studio): Connection,
    Path(id): Path<i64>,
    Json(req): Json<Request>,
) -> Reply {
    let cfg = authorized(scope, req.trip.parse().map_err(|_| Error::Archive)?)?;
    let studio = studio.ok_or(Error::Studio)?;
    let selection = studio
        .projects
        .iter()
        .find(|p| p.trip.to_string() == req.trip && p.project.to_string() == req.project)
        .ok_or(Error::Archive)?;
    let _guard = app.guard()?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let draft=tx.query_opt("SELECT revision FROM content_drafts WHERE id=$1 AND revision::text=$2 AND kind='reel' FOR UPDATE",
        &[&id,&req.revision]).await?.ok_or(Error::ContentChanged)?;
    let mut cut = Cut {
        studio: &studio,
        selection,
        cfg: &cfg,
        id,
        revision: draft.get(0),
        timeline: Timeline::read(&studio, selection.project, &cfg.library).await?,
    };
    let clips = selection
        .check(cfg.clone(), &tx, cut.timeline.version)
        .await?;
    let writing = !matches!(req.action, Action::Open);
    cut.apply(&tx, req.action, &clips).await?;
    if writing {
        tx.execute("INSERT INTO reel_projects(draft,library,trip,project) VALUES($1,$2,$3,$4)
              ON CONFLICT(draft) DO UPDATE SET library=excluded.library,trip=excluded.trip,project=excluded.project",
              &[&id,&cfg.library,&selection.trip,&selection.project]).await?;
    }
    let result = cut.view(&tx).await?;
    tx.commit().await?;
    Ok(Json(result))
}

struct Cut<'a> {
    studio: &'a Studio,
    selection: &'a Selection,
    cfg: &'a Config,
    id: i64,
    revision: i64,
    timeline: Timeline,
}

impl Cut<'_> {
    async fn view(&self, tx: &Transaction<'_>) -> Result<Value, Error> {
        let p = self.selection;
        let rows = tx
            .query(
                "SELECT studio_revision,plan_id,job,template,audio,captions,frames,
            accepted_at IS NOT NULL,draft_revision FROM reel_cuts
            WHERE draft=$1 AND library=$2 AND trip=$3 AND project=$4 AND source=$5
            ORDER BY accepted_at DESC NULLS LAST,studio_revision DESC LIMIT 30",
                &[
                    &self.id,
                    &self.cfg.library,
                    &p.trip,
                    &p.project,
                    &self.timeline.source,
                ],
            )
            .await?;
        let mut variants = vec![];
        if !rows.is_empty() {
            let runs = self.studio.request("/api/direction/runs", None).await?;
            let cuts = self.studio.request("/api/cuts", None).await?;
            for row in rows {
                let job: &str = row.get(2);
                let state = progress(&runs, &cuts, job)?;
                let link = (state == "ready").then(|| {
                    format!(
                        "http://127.0.0.1:{}/cut/{job}/vertical.mp4",
                        self.studio.port
                    )
                });
                variants.push(json!({"version":row.get::<_,i64>(0),"id":row.get::<_,&str>(1),
                    "template":row.get::<_,&str>(3),"audio":row.get::<_,bool>(4),"captions":row.get::<_,bool>(5),
                    "frames":row.get::<_,i32>(6),"accepted":row.get::<_,bool>(7),"draftRevision":row.get::<_,i64>(8).to_string(),
                    "state":state,"link":link}));
            }
        }
        Ok(
            json!({"version":self.timeline.version,"snapshot":self.timeline.snapshot(),
            "binding":self.timeline.binding(),"template":self.timeline.template(),
            "variants":variants,"studio":format!("http://127.0.0.1:{}/#trip-{}/projects",self.studio.port,p.trip)}),
        )
    }
}

fn validate_job(job: &str) -> Result<(), Error> {
    if !job
        .strip_prefix("timeline-")
        .is_some_and(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(Error::Studio);
    }
    Ok(())
}

fn progress(runs: &Value, cuts: &Value, job: &str) -> Result<&'static str, Error> {
    validate_job(job)?;
    if runs["running"] == job {
        Ok("rendering")
    } else if runs["failed"] == job {
        Ok("failed")
    } else if cuts
        .as_array()
        .ok_or(Error::Studio)?
        .iter()
        .any(|c| c["slug"] == job)
    {
        Ok("ready")
    } else {
        Ok("missing")
    }
}
