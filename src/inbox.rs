#[cfg(test)]
mod tests;
mod webhook;

use crate::{App, Error};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Transaction;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub comments: bool,
    pub messages: bool,
    verify_token: String,
    signing_secret: String,
}

impl Settings {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            (self.comments || self.messages)
                && self.verify_token.trim().len() >= 32
                && self.signing_secret.trim().len() >= 16
                && !self.signing_secret.starts_with("replace-")
                && !self.verify_token.starts_with("replace-")
                && self.signing_secret != self.verify_token,
            "check inbox subscriptions and separate verification and signing secrets"
        );
        Ok(())
    }
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/inbox", get(list).post(change))
}

pub async fn start(app: &App) -> anyhow::Result<()> {
    purge(app)
        .await
        .map_err(|_| anyhow::anyhow!("inbox cleanup failed"))?;
    if app.oauth.as_ref().and_then(|a| a.inbox()).is_some() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:8791").await?;
        let router = webhook::routes(app.clone());
        tokio::spawn(async move {
            if axum::serve(listener, router).await.is_err() {
                eprintln!("Inbox listener stopped");
            }
        });
    }
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(900)).await;
            if purge(&app).await.is_err() {
                eprintln!("Inbox cleanup failed");
            }
        }
    });
    Ok(())
}

async fn active(tx: &Transaction<'_>, app: &App) -> Result<Option<(String, DateTime<Utc>)>, Error> {
    let Some(binding) = app.oauth.as_ref().and_then(|a| a.inbox_binding()) else {
        return Ok(None);
    };
    let row = tx
        .query_opt(
            "SELECT p.account_id,i.inbox_since FROM instagram i JOIN profile p USING(one)
        WHERE NOT disabled AND credential IS NOT NULL AND expires_at>now() AND inbox_binding=$1
        AND inbox_since IS NOT NULL AND problem IS DISTINCT FROM 'access' FOR UPDATE OF i",
            &[&binding],
        )
        .await?;
    Ok(row.map(|r| (r.get(0), r.get(1))))
}

async fn prune(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.batch_execute("DELETE FROM inbox_items WHERE happened <= now()-(SELECT inbox_days FROM instagram)*interval '1 day';
        DELETE FROM inbox_receipts WHERE received <= now()-interval '26 hours'").await?;
    Ok(())
}

async fn purge(app: &App) -> Result<(), Error> {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    tx.query_one("SELECT one FROM instagram FOR UPDATE", &[])
        .await?;
    prune(&tx).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn fixture() -> Settings {
    Settings {
        comments: true,
        messages: true,
        verify_token: "synthetic-verification-for-tests-only".into(),
        signing_secret: "synthetic-signing-secret".into(),
    }
}

fn classify(text: &str) -> (&'static str, bool) {
    let lower = text.to_lowercase();
    let words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
    let has = |prefixes: &[&str]| {
        words
            .iter()
            .any(|w| prefixes.iter().any(|s| w.starts_with(s)))
    };
    let lead = has(&[
        "odbit",
        "wydruk",
        "zamów",
        "zamow",
        "kupi",
        "licenc",
        "wycen",
        "cena",
        "cenę",
        "ceny",
        "koszt",
        "współprac",
        "wspolprac",
        "warsztat",
        "print",
        "licens",
        "buy",
        "price",
        "pricing",
        "purchase",
        "order",
        "commission",
        "collab",
        "workshop",
        "quote",
        "cost",
        "booking",
    ]) || lower.contains("how much")
        || lower.contains("za ile");
    let deadline = has(&[
        "piln", "jutr", "dzis", "dziś", "termin", "weekend", "urgent", "today", "tomorrow", "asap",
        "deadline", "tonight",
    ]) || lower.contains("by friday")
        || lower.contains("do piątku");
    let category = if lead {
        "lead"
    } else if lower.contains('?')
        || has(&[
            "gdzie", "kiedy", "czym", "jakie", "where", "when", "what", "how",
        ])
    {
        "question"
    } else {
        "other"
    };
    (category, deadline)
}

fn drafts(category: &str) -> Value {
    let (pl, en) = match category {
        "lead" => (
            "Dziękuję za zainteresowanie! Który kadr masz na myśli, do czego chcesz go użyć i na kiedy go potrzebujesz?",
            "Thanks for your interest! Which image do you have in mind, how would you like to use it and when do you need it?",
        ),
        "question" => (
            "Dzięki za pytanie! Daj znać, o który szczegół chodzi.",
            "Thanks for asking! Which detail would you like to know more about?",
        ),
        _ => ("Dzięki za wiadomość!", "Thanks for reaching out!"),
    };
    json!({"pl":pl,"en":en})
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    summary: bool,
    sample: bool,
    done: bool,
    page: u16,
    category: String,
}

type Reply = Result<Json<Value>, Error>;

fn demo() -> Value {
    let examples = [
        ("message", "101", "Czy kupię wydruk na prezent do jutra?"),
        (
            "comment",
            "demo_2",
            "Jakie ustawienia aparatu sprawdziły się o świcie?",
        ),
        ("comment", "demo_3", "Piękne światło!"),
    ];
    let mut threads = Vec::new();
    for (channel, actor, text) in examples {
        let (category, deadline) = classify(text);
        threads.push(json!({
            "id":actor, "version":"0", "channel":channel, "category":category,
            "urgent":category=="lead" && deadline, "count":1, "drafts":drafts(category),
            "messages":[{"actor":actor, "text":text, "at":"2026-01-03T10:00:00Z"}]
        }));
    }
    json!({"sample":true,"threads":threads,"urgent":1,"open":3,"more":false})
}

async fn list(State(app): State<App>, Query(opts): Query<Options>) -> Reply {
    if opts.sample {
        return Ok(Json(demo()));
    }
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let row = tx
        .query_one("SELECT inbox_days FROM instagram FOR UPDATE", &[])
        .await?;
    let days: i32 = row.get(0);
    let cutoff = Utc::now() - chrono::Duration::days(days.into());
    let counts = tx
        .query_one(
            "SELECT count(*),count(*) FILTER (WHERE priority) FROM (
            SELECT bool_or(category='lead') AND bool_or(deadline AND NOT done) AS priority
            FROM inbox_items WHERE happened>$1 GROUP BY thread HAVING NOT bool_and(done)
        ) open_threads",
            &[&cutoff],
        )
        .await?;
    let mut result = json!({"open":counts.get::<_,i64>(0),"urgent":counts.get::<_,i64>(1)});
    if !opts.summary {
        let cfg = app.oauth.as_ref().and_then(|a| a.inbox());
        result["configured"] = json!(cfg.is_some());
        result["active"] = json!(active(&tx, &app).await?.is_some());
        result["days"] = json!(days);
        result["comments"] = json!(cfg.is_some_and(|c| c.comments));
        result["messages"] = json!(cfg.is_some_and(|c| c.messages));
        let offset = i64::from(opts.page) * 20;
        let sql = "WITH grouped AS (
            SELECT thread,max(id) AS version,count(*) AS total,max(happened) AS latest,min(channel) AS channel,
                bool_or(category='lead') AND bool_or(deadline AND NOT done) AS priority,
                CASE WHEN bool_or(category='lead') THEN 'lead' WHEN bool_or(category='question') THEN 'question' ELSE 'other' END AS category
            FROM inbox_items WHERE happened>$1 GROUP BY thread HAVING bool_and(done)=$2
            ), selected AS (
                SELECT * FROM grouped WHERE $4='' OR category=$4
                ORDER BY priority DESC,latest DESC,version DESC LIMIT 21 OFFSET $3)
            SELECT g.*,(SELECT json_agg(m ORDER BY m.at,m.seq::bigint)::text FROM (
                SELECT actor,media,body AS text,happened AS at,id::text AS seq FROM inbox_items
                WHERE thread=g.thread AND happened>$1 ORDER BY happened DESC,id DESC LIMIT 40
            ) m) AS messages FROM selected g ORDER BY priority DESC,latest DESC,version DESC";
        let rows = tx
            .query(sql, &[&cutoff, &opts.done, &offset, &opts.category])
            .await?;
        result["more"] = json!(rows.len() > 20);
        let mut threads = Vec::new();
        for row in rows.iter().take(20) {
            let category: &str = row.get("category");
            let messages: Value =
                serde_json::from_str(row.get("messages")).map_err(|_| Error::Database)?;
            let latest: i64 = row.get("version");
            let count: i64 = row.get("total");
            threads.push(json!({
                "id":row.get::<_,&str>("thread"), "version":format!("{latest}-{count}-{}",opts.done),
                "channel":row.get::<_,&str>("channel"), "category":category,
                "urgent":row.get::<_,bool>("priority"), "count":count,
                "messages":messages, "drafts":drafts(category)
            }));
        }
        result["threads"] = Value::Array(threads);
    }
    tx.commit().await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Retention { days: i32, previous: i32 },
    Resolve { id: String, version: String },
    Reopen { id: String, version: String },
    Delete { id: String, version: String },
}

async fn change(State(app): State<App>, Json(input): Json<Change>) -> Reply {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let days: i32 = tx
        .query_one("SELECT inbox_days FROM instagram FOR UPDATE", &[])
        .await?
        .get(0);
    prune(&tx).await?;
    match &input {
        Change::Retention {
            days: next,
            previous,
        } => {
            if days != *previous || !matches!(next, 1 | 7 | 30 | 90) {
                return Err(Error::Inbox);
            }
            tx.execute("UPDATE instagram SET inbox_days=$1", &[next])
                .await?;
            prune(&tx).await?;
        }
        Change::Resolve { id, version }
        | Change::Reopen { id, version }
        | Change::Delete { id, version } => {
            let row = tx
                .query_one(
                    "SELECT max(id)::text || '-' || count(*)::text || '-' || bool_and(done)::text,bool_and(done)
                     FROM inbox_items WHERE thread=$1",
                    &[id],
                )
                .await?;
            if row.get::<_, Option<&str>>(0) != Some(version) {
                return Err(Error::Inbox);
            }
            if matches!(input, Change::Delete { .. }) {
                tx.execute("DELETE FROM inbox_items WHERE thread=$1", &[id])
                    .await?;
            } else {
                let done = matches!(input, Change::Resolve { .. });
                if row.get::<_, bool>(1) == done {
                    return Err(Error::Inbox);
                }
                tx.execute(
                    "UPDATE inbox_items SET done=$1 WHERE thread=$2",
                    &[&done, id],
                )
                .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(Json(json!({"saved":true})))
}
