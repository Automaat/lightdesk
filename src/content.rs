mod covers;
mod insights;
#[cfg(test)]
mod tests;

use crate::{App, Error, latest_in, meta};
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{NaiveDate, NaiveTime};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

type Reply = Result<Json<Value>, Error>;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/content", get(board).post(change))
        .route("/api/content/covers", post(covers::refresh))
        .route("/api/content/cover/{kind}/{id}", get(covers::read))
}

async fn board(State(app): State<App>) -> Reply {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let query =
        "SELECT id::text,revision::text,day,slot,kind,title,caption,source,stage,cover IS NOT NULL
        FROM content_drafts ORDER BY day,slot";
    let drafts=tx.query(query,&[]).await?
        .into_iter().map(|r|json!({
            "id":r.get::<_,&str>(0),"revision":r.get::<_,&str>(1),"day":r.get::<_,NaiveDate>(2),
            "slot":r.get::<_,&str>(3),"kind":r.get::<_,&str>(4),"title":r.get::<_,&str>(5),
            "caption":r.get::<_,&str>(6),"source":r.get::<_,Option<&str>>(7),"stage":r.get::<_,&str>(8),
            "cover":r.get::<_,bool>(9)
        })).collect::<Vec<_>>();
    let posts = latest_in(&tx).await?;
    let topics: BTreeMap<String, String> = tx
        .query("SELECT media_id,topic FROM post_topics", &[])
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let covers: BTreeMap<String, chrono::DateTime<chrono::Utc>> = tx
        .query("SELECT media_id,fetched FROM content_covers", &[])
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    tx.commit().await?;
    let history:Vec<_>=posts.iter().map(|p|json!({
        "id":p.media_id,"kind":p.format,"title":p.title,"at":p.published_at,"cover":covers.get(&p.media_id),
        "reach":p.reach,"skip":p.skip_pct,"saves":p.saves,"shares":p.shares
    })).collect();
    Ok(Json(
        json!({"drafts":drafts,"history":history,"analysis":insights::analyze(&posts,&topics)}),
    ))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Add {
        drafts: Vec<Draft>,
    },
    Edit {
        id: String,
        revision: String,
        draft: Draft,
    },
    Remove {
        id: String,
        revision: String,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    day: NaiveDate,
    slot: String,
    kind: String,
    title: String,
    caption: String,
    source: Option<String>,
    stage: String,
    // Omitted keeps an existing cover. An empty string clears it.
    jpeg: Option<String>,
}
impl Draft {
    async fn validate(&self) -> Result<Option<Vec<u8>>, Error> {
        if !matches!(self.stage.as_str(), "draft" | "ready" | "done")
            || !matches!(self.kind.as_str(), "reel" | "image" | "carousel" | "story")
            || self.title.trim().is_empty()
            || self.title.chars().count() > 120
            || self.title.contains(char::is_control)
            || self.caption.chars().count() > 2200
            || self.caption.contains('\0')
            || self.source.as_deref().is_some_and(|s| !meta::id(s))
            || !(2000..=2100).contains(&chrono::Datelike::year(&self.day))
            || self.slot.len() != 5
            || !self.slot.bytes().enumerate().all(|(i, c)| {
                if i == 2 {
                    c == b':'
                } else {
                    c.is_ascii_digit()
                }
            })
            || NaiveTime::parse_from_str(&self.slot, "%H:%M").is_err()
        {
            return Err(Error::Content);
        }
        let Some(raw) = self.jpeg.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        if raw.len() > 1_500_000 {
            return Err(Error::Content);
        }
        let data = STANDARD.decode(raw).map_err(|_| Error::Content)?;
        Ok(Some(covers::preview(data).await.ok_or(Error::Content)?))
    }
}

async fn change(State(app): State<App>, Json(change): Json<Change>) -> Reply {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    // Match erasure's lock order. A replaced account invalidates a waiting save.
    tx.query_opt("SELECT one FROM instagram FOR UPDATE", &[])
        .await?
        .ok_or(Error::ContentChanged)?;
    tx.batch_execute("LOCK TABLE weekly_plans IN SHARE ROW EXCLUSIVE MODE")
        .await?;
    let (drafts, edit) = match change {
        Change::Add { drafts } => {
            let count: i64 = tx
                .query_one("SELECT count(*) FROM content_drafts", &[])
                .await?
                .get(0);
            if !(1..=7).contains(&drafts.len()) || count + drafts.len() as i64 > 365 {
                return Err(Error::Content);
            }
            (drafts, None)
        }
        Change::Edit {
            id,
            revision,
            draft,
        } => (vec![draft], Some((id, revision))),
        Change::Remove { id, revision } => {
            if tx
                .execute(
                    "DELETE FROM content_drafts WHERE id::text=$1 AND revision::text=$2",
                    &[&id, &revision],
                )
                .await?
                != 1
            {
                return Err(Error::ContentChanged);
            }
            tx.commit().await?;
            return Ok(Json(json!({"removed":true})));
        }
    };
    for d in drafts {
        let cover = d.validate().await?;
        if tx
            .query_opt(
                "SELECT 1 FROM editorial_slots WHERE day=$1 AND slot=$2 LIMIT 1",
                &[&d.day, &d.slot],
            )
            .await?
            .is_some()
        {
            return Err(Error::ContentChanged);
        }
        if let Some(id) = &d.source
            && tx
                .query_opt("SELECT 1 FROM snapshots WHERE media_id=$1 LIMIT 1", &[id])
                .await?
                .is_none()
        {
            return Err(Error::Content);
        }
        let mut args: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = vec![
            &d.day, &d.slot, &d.kind, &d.title, &d.caption, &d.source, &d.stage, &cover,
        ];
        let replace = d.jpeg.is_some();
        let sql = if let Some((id, rev)) = &edit {
            args.extend_from_slice(&[id, rev, &replace]);
            "UPDATE content_drafts SET day=$1,slot=$2,kind=$3,title=$4,caption=$5,source=$6,stage=$7,
            cover=CASE WHEN $11 THEN $8 ELSE cover END,revision=revision+1 WHERE id::text=$9 AND revision::text=$10"
        } else {
            "INSERT INTO content_drafts(day,slot,kind,title,caption,source,stage,cover) VALUES($1,$2,$3,$4,$5,$6,$7,$8)"
        };
        match tx.execute(sql, &args).await {
            Ok(1) => (),
            Ok(_) => return Err(Error::ContentChanged),
            Err(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) => {
                return Err(Error::ContentChanged);
            }
            Err(e) => return Err(e.into()),
        }
    }
    tx.commit().await?;
    Ok(Json(json!({"saved":true})))
}
