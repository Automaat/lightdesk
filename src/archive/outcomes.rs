use super::{App, Config, Error, Extension, Json, Reply, Scope, State, Value, json};
use crate::audit::median;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tokio_postgres::{Row, Transaction};

#[derive(Serialize, JsonSchema)]
pub(super) struct Group {
    dimension: &'static str,
    label: String,
    posts: usize,
    reach: Metric,
    saves: Metric,
    shares: Metric,
    avg_watch_ms: Metric,
    watch_ms: Metric,
    skip_pct: Metric,
}

#[derive(Serialize, JsonSchema)]
struct Metric {
    n: usize,
    median: Option<f64>,
}

fn metric(rows: &[&Row], column: &str) -> Metric {
    let values: Vec<_> = rows
        .iter()
        .filter_map(|row| row.get::<_, Option<f64>>(column))
        .collect();
    Metric {
        n: values.len(),
        median: median(values),
    }
}

fn trips(cfg: &Config) -> Vec<i64> {
    cfg.trips.iter().copied().collect()
}

pub(super) async fn groups(tx: &Transaction<'_>, cfg: &Config) -> Result<Vec<Group>, Error> {
    let rows = tx
        .query(
            "SELECT p.template,p.hook,p.typography,p.frames,s.reach::float8,s.saves::float8,
                s.shares::float8,s.avg_watch_ms::float8,s.watch_ms::float8,s.skip_pct
         FROM reel_publications p
         JOIN LATERAL (SELECT * FROM snapshots WHERE media_id=p.media_id
                       ORDER BY observed_at DESC LIMIT 1) s ON s.format='reel'
         WHERE p.library=$1 AND p.trip=ANY($2)",
            &[&cfg.library, &trips(cfg)],
        )
        .await?;
    let mut groups = BTreeMap::<_, Vec<&Row>>::new();
    for row in &rows {
        let length = match row.get::<_, i32>("frames") {
            ..=299 => "<10s",
            300..=899 => "10–<30s",
            _ => "30s+",
        };
        for (dimension, label) in [
            ("template", row.get::<_, &str>("template")),
            ("hook", row.get("hook")),
            ("length", length),
            (
                "typography",
                row.get::<_, Option<&str>>("typography")
                    .unwrap_or("unknown"),
            ),
        ] {
            groups.entry((dimension, label)).or_default().push(row);
        }
    }
    Ok(groups
        .into_iter()
        .map(|((dimension, label), rows)| Group {
            dimension,
            label: label.to_owned(),
            posts: rows.len(),
            reach: metric(&rows, "reach"),
            saves: metric(&rows, "saves"),
            shares: metric(&rows, "shares"),
            avg_watch_ms: metric(&rows, "avg_watch_ms"),
            watch_ms: metric(&rows, "watch_ms"),
            skip_pct: metric(&rows, "skip_pct"),
        })
        .collect())
}

fn context(row: &Row) -> Value {
    json!({"draft":row.get::<_,i64>("draft").to_string(),
           "revision":row.get::<_,i64>("draft_revision").to_string(),
           "studio":row.get::<_,i64>("studio_revision").to_string(),
           "template":row.get::<_,&str>("template"),"hook":row.get::<_,&str>("hook"),
           "typography":row.get::<_,Option<&str>>("typography"),"frames":row.get::<_,i32>("frames")})
}

pub(super) async fn list(State(app): State<App>, Extension(scope): Scope) -> Reply {
    let Some(cfg) = scope else {
        return Ok(Json(
            json!({"choices":[],"links":[],"groups":[],"reels":[]}),
        ));
    };
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let trips = trips(&cfg);
    let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&cfg.library, &trips];
    let choices: Vec<_> = tx.query(
        "SELECT * FROM accepted_reels WHERE library=$1 AND trip=ANY($2) ORDER BY day DESC,draft",params)
        .await?.iter().map(|r| json!({"cut":context(r),"choice":r.get::<_,&str>("choice"),
            "title":r.get::<_,&str>("title"),"day":r.get::<_,chrono::NaiveDate>("day")})).collect();
    let links: Vec<_> = tx
        .query(
            "SELECT p.*,s.format FROM reel_publications p
         LEFT JOIN LATERAL (SELECT format FROM snapshots WHERE media_id=p.media_id
                            ORDER BY observed_at DESC LIMIT 1) s ON true
         WHERE p.library=$1 AND p.trip=ANY($2) ORDER BY p.version DESC",
            params,
        )
        .await?
        .iter()
        .map(|r| {
            json!({"cut":context(r),"media":r.get::<_,&str>("media_id"),
            "version":r.get::<_,i64>("version").to_string(),
            "included":r.get::<_,Option<&str>>("format")==Some("reel")})
        })
        .collect();
    let groups = groups(&tx, &cfg).await?;
    let reels: Vec<_> = crate::latest_in(&tx).await?.into_iter()
        .filter(|post| post.format == "reel")
        .map(|post| json!({"id":post.media_id,"title":post.title,"day":post.published_at.date_naive()}))
        .collect();
    tx.commit().await?;
    Ok(Json(
        json!({"choices":choices,"links":links,"groups":groups,"reels":reels}),
    ))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Change {
    Link {
        media: String,
        draft: String,
        revision: String,
        choice: String,
        previous: Option<String>,
    },
    Unlink {
        media: String,
        previous: String,
    },
}

pub(super) async fn change(
    State(app): State<App>,
    Extension(scope): Scope,
    Json(req): Json<Change>,
) -> Reply {
    let cfg = scope.ok_or(Error::Archive)?;
    let _guard = app.guard()?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let trips = trips(&cfg);
    let (media, previous) = match &req {
        Change::Link {
            media, previous, ..
        } => (media, previous.as_deref()),
        Change::Unlink { media, previous } => (media, Some(previous.as_str())),
    };
    let existing = tx
        .query_opt(
            "SELECT version::text,choice,draft::text,draft_revision::text FROM reel_publications
         WHERE media_id=$1 AND library=$2 AND trip=ANY($3) FOR UPDATE",
            &[media, &cfg.library, &trips],
        )
        .await?;
    if let Some(row) = &existing {
        if let Change::Link {
            choice,
            draft,
            revision,
            ..
        } = &req
            && row.get::<_, &str>("choice") == choice
            && row.get::<_, &str>("draft") == draft
            && row.get::<_, &str>("draft_revision") == revision
        {
            return Ok(Json(json!({"changed":false})));
        }
        if previous != Some(row.get("version")) {
            return Err(Error::ReelLinkConflict);
        }
        tx.execute("DELETE FROM reel_publications WHERE media_id=$1", &[media])
            .await?;
    } else if previous.is_some() {
        return Err(Error::ReelLinkConflict);
    }
    if let Change::Link {
        draft,
        revision,
        choice,
        ..
    } = &req
    {
        let inserted = tx.execute(
            "INSERT INTO reel_publications(media_id,choice,draft,draft_revision,library,trip,project,
                studio_revision,plan_id,rendered_id,accepted_at,template,hook,typography,frames)
             SELECT $1,choice,draft,draft_revision,library,trip,project,studio_revision,plan_id,
                    rendered_id,accepted_at,template,hook,typography,frames
             FROM accepted_reels
             WHERE library=$2 AND trip=ANY($3) AND draft::text=$4 AND draft_revision::text=$5
               AND choice=$6 AND (SELECT format FROM snapshots WHERE media_id=$1
                                  ORDER BY observed_at DESC LIMIT 1)='reel'
             ON CONFLICT(media_id) DO NOTHING",
            &[media,&cfg.library,&trips,draft,revision,choice]).await?;
        if inserted != 1 {
            return Err(Error::ReelLinkConflict);
        }
    }
    tx.commit().await?;
    Ok(Json(json!({"changed":true})))
}
