use crate::{App, Error, audit::median, data::Post, post_row};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use tokio_postgres::Transaction;

pub(crate) mod strategy;

#[cfg(test)]
mod tests;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/experiments", get(list).post(change))
        .route("/api/experiments/strategy", get(strategy::panel))
}

#[derive(Deserialize, Serialize, schemars::JsonSchema, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Factor {
    Opening,
    Exif,
    Series,
    Presence,
    Timing,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Metric {
    Saves,
    Shares,
    Follows,
    Watch,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Design {
    hypothesis: String,
    factor: Factor,
    metric: Metric,
    format: String,
    variants: [String; 2],
}

#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
struct Cohorts {
    groups: [Vec<String>; 2],
    #[serde(default)]
    organic: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Create {
        design: Design,
        cohorts: Cohorts,
    },
    Assign {
        id: String,
        version: String,
        cohorts: Cohorts,
    },
    Remove {
        id: String,
        version: String,
    },
}

struct Test {
    id: String,
    version: String,
    created: DateTime<Utc>,
    updated: DateTime<Utc>,
    design: Design,
    cohorts: Cohorts,
}

fn valid(s: &str, limit: usize) -> bool {
    !s.is_empty() && s.trim() == s && s.chars().count() <= limit && !s.contains(char::is_control)
}

impl Design {
    fn check(&self) -> Result<(), Error> {
        if !valid(&self.hypothesis, 240)
            || self.variants.iter().any(|s| !valid(s, 80))
            || self.variants[0].to_lowercase() == self.variants[1].to_lowercase()
            || !matches!(
                self.format.as_str(),
                "reel" | "image" | "video" | "carousel"
            )
            || (matches!(self.metric, Metric::Watch)
                && !matches!(self.format.as_str(), "video" | "reel"))
        {
            return Err(Error::Experiment);
        }
        Ok(())
    }
}

type History = BTreeMap<String, Post>;

async fn history(tx: &Transaction<'_>, ids: &[String]) -> Result<History, Error> {
    if ids.is_empty() {
        return Ok(History::new());
    }
    // Select whole observations. Never fill gaps from a different measurement.
    let rows=tx.query("SELECT DISTINCT ON(media_id) s.*,p.account_id,
        bool_or(boosted) OVER (PARTITION BY media_id) AS promoted,
        min(format) OVER (PARTITION BY media_id)=max(format) OVER (PARTITION BY media_id)
        AND min(published_at) OVER (PARTITION BY media_id)=max(published_at) OVER (PARTITION BY media_id) AS consistent
        FROM snapshots s CROSS JOIN profile p WHERE media_id=ANY($1)
        ORDER BY media_id,abs(extract(epoch FROM observed_at-published_at)-604800),observed_at",&[&ids]).await?;
    let mut result = History::new();
    for row in rows {
        if !row.get::<_, bool>("consistent") {
            continue;
        }
        let promoted = row.get("promoted");
        let mut post = post_row(row);
        post.boosted = promoted;
        result.insert(post.media_id.clone(), post);
    }
    Ok(result)
}

impl Cohorts {
    async fn encode(&self, tx: &Transaction<'_>, design: &Design) -> Result<String, Error> {
        let ids = self.groups.iter().flatten().cloned().collect::<Vec<_>>();
        let unique = ids.iter().collect::<BTreeSet<_>>();
        if ids.len() > 200
            || unique.len() != ids.len()
            || ids.iter().any(|id| !crate::meta::id(id))
            || self.organic.len() > ids.len()
            || self.organic.iter().any(|s| !unique.contains(s))
            || self.organic.iter().collect::<BTreeSet<_>>().len() != self.organic.len()
        {
            return Err(Error::Experiment);
        }
        let posts = history(tx, &ids).await?;
        if posts.len() != ids.len()
            || posts
                .values()
                .any(|p| p.format != design.format || p.boosted == Some(true))
        {
            return Err(Error::Experiment);
        }
        serde_json::to_string(self).map_err(|_| Error::Experiment)
    }
}

fn measure(p: &Post, design: &Design, organic: &[String]) -> Result<f64, &'static str> {
    if p.format != design.format {
        return Err("format");
    }
    match p.boosted {
        Some(true) => return Err("paid"),
        None if !organic.contains(&p.media_id) => return Err("unknown"),
        _ => {}
    }
    if (p.observed_at - p.published_at - Duration::days(7)).abs() > Duration::hours(12) {
        return Err("window");
    }
    let reach = p.reach.filter(|v| *v > 0).ok_or("reach")?;
    let (value, scale) = match design.metric {
        Metric::Saves => (p.saves, 1000.),
        Metric::Shares => (p.shares, 1000.),
        Metric::Follows => (p.follows, 1000.),
        Metric::Watch => (p.watch_ms, 0.001),
    };
    Ok(value.ok_or("metric")? as f64 * scale / reach as f64)
}

#[derive(Serialize)]
struct Arm {
    n: usize,
    median: Option<f64>,
    min: Option<f64>,
    max: Option<f64>,
    observations: Vec<Value>,
}

impl Test {
    fn arm(&self, ids: &[String], posts: &History) -> Arm {
        let mut scores = Vec::new();
        let mut observations = Vec::new();
        for id in ids {
            let post = posts.get(id);
            let result = post
                .ok_or("missing")
                .and_then(|p| measure(p, &self.design, &self.cohorts.organic));
            if let Ok(value) = result {
                scores.push(value)
            }
            observations.push(json!({"id":id,"published":post.map(|p|p.published_at),
                "observed":post.map(|p|p.observed_at),"value":result.ok(),"reason":result.err()}));
        }
        Arm {
            n: scores.len(),
            min: scores.iter().copied().reduce(f64::min),
            max: scores.iter().copied().reduce(f64::max),
            median: median(scores),
            observations,
        }
    }

    fn result(&self, posts: &History) -> Value {
        let arms = self
            .cohorts
            .groups
            .each_ref()
            .map(|ids| self.arm(ids, posts));
        // A conservative descriptive rule for suggesting a repeat, not a significance test.
        let repeat = if arms.iter().any(|a| a.n < 3 || a.n != a.observations.len()) {
            None
        } else if arms[0].min > arms[1].max {
            Some(0)
        } else if arms[1].min > arms[0].max {
            Some(1)
        } else {
            None
        };
        json!({"id":self.id,"version":self.version,"created":self.created,"updated":self.updated,
            "design":self.design,"cohorts":self.cohorts,"arms":arms,"repeat":repeat})
    }
}

async fn results(tx: &Transaction<'_>) -> Result<Vec<Value>, Error> {
    let rows=tx.query("SELECT id::text,version::text,created,updated,design,cohorts FROM experiments ORDER BY updated DESC,experiments.id DESC",&[]).await?;
    let mut tests = Vec::new();
    let mut ids = BTreeSet::new();
    for row in rows {
        let test = Test {
            id: row.get(0),
            version: row.get(1),
            created: row.get(2),
            updated: row.get(3),
            design: serde_json::from_str(row.get(4)).map_err(|_| Error::Database)?,
            cohorts: serde_json::from_str(row.get(5)).map_err(|_| Error::Database)?,
        };
        ids.extend(test.cohorts.groups.iter().flatten().cloned());
        tests.push(test);
    }
    let posts = history(tx, &ids.into_iter().collect::<Vec<_>>()).await?;
    Ok(tests.iter().map(|t| t.result(&posts)).collect())
}

pub(crate) async fn hints(tx: &Transaction<'_>) -> Result<Vec<Value>, Error> {
    Ok(results(tx)
        .await?
        .iter()
        .filter_map(|test| {
            let i = test["repeat"].as_u64()? as usize;
            let design = &test["design"];
            Some(
                json!({"id":test["id"],"format":design["format"],"metric":design["metric"],
            "factor":design["factor"],"variant":design["variants"][i],"n":test["arms"][i]["n"],
            "otherN":test["arms"][1-i]["n"],"median":test["arms"][i]["median"],
            "other":test["arms"][1-i]["median"]}),
            )
        })
        .collect())
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Options {
    #[serde(default)]
    sample: bool,
}

type Reply = Result<Json<Value>, Error>;

async fn list(State(app): State<App>, Query(opts): Query<Options>) -> Reply {
    if opts.sample {
        let posts = crate::data::parse(crate::EXAMPLE)?
            .into_iter()
            .map(|p| (p.media_id.clone(), p))
            .collect::<History>();
        let stamp = posts["108"].observed_at;
        let test = Test {
            id: "demo".into(),
            version: "0".into(),
            created: stamp,
            updated: stamp,
            design: Design {
                hypothesis: "Czy pytanie na początku rolki zwiększa liczbę udostępnień?".into(),
                factor: Factor::Opening,
                metric: Metric::Shares,
                format: "reel".into(),
                variants: ["Pytanie".into(), "Scena".into()],
            },
            cohorts: Cohorts {
                groups: [vec!["101".into(), "104".into()], vec!["108".into()]],
                organic: vec![],
            },
        };
        return Ok(Json(json!({"sample":true,"tests":[test.result(&posts)]})));
    }
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let tests = results(&tx).await?;
    let bound = tx
        .query_opt("SELECT one FROM profile", &[])
        .await?
        .is_some();
    tx.commit().await?;
    Ok(Json(json!({"sample":false,"bound":bound,"tests":tests})))
}

async fn change(State(app): State<App>, Json(input): Json<Change>) -> Reply {
    let _guard = app.guard()?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    match input {
        Change::Create { design, cohorts } => {
            design.check()?;
            let body = cohorts.encode(&tx, &design).await?;
            let design = serde_json::to_string(&design).map_err(|_| Error::Experiment)?;
            let sql = "INSERT INTO experiments(design,cohorts) SELECT $1,$2 FROM profile
                WHERE (SELECT count(*) FROM experiments)<100";
            if tx.execute(sql, &[&design, &body]).await? != 1 {
                return Err(Error::Experiment);
            }
        }
        Change::Assign {
            id,
            version,
            cohorts,
        } => {
            let row=tx.query_opt("SELECT design FROM experiments WHERE id::text=$1 AND version::text=$2 FOR UPDATE",&[&id,&version]).await?.ok_or(Error::TestChanged)?;
            let design = serde_json::from_str(row.get(0)).map_err(|_| Error::Database)?;
            let body = cohorts.encode(&tx, &design).await?;
            tx.execute("UPDATE experiments SET cohorts=$1,version=version+1,updated=now() WHERE id::text=$2",&[&body,&id]).await?;
        }
        Change::Remove { id, version } => {
            if tx
                .execute(
                    "DELETE FROM experiments WHERE id::text=$1 AND version::text=$2",
                    &[&id, &version],
                )
                .await?
                != 1
            {
                return Err(Error::TestChanged);
            }
        }
    }
    tx.commit().await?;
    Ok(Json(json!({"saved":true})))
}
