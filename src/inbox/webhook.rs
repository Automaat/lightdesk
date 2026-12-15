use super::{Settings, classify};
use crate::{App, Error, meta::id};
use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use chrono::{DateTime, Duration, Utc};
use ring::{digest, hmac};
use serde::Deserialize;
use serde_json::Value;

pub(super) fn routes(app: App) -> Router {
    Router::new()
        .route("/webhooks/instagram", get(verify).post(receive))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(app)
}

#[derive(Deserialize)]
struct Challenge {
    #[serde(rename = "hub.mode")]
    mode: String,
    #[serde(rename = "hub.verify_token")]
    token: String,
    #[serde(rename = "hub.challenge")]
    challenge: String,
}

fn config(app: &App) -> Option<&Settings> {
    app.oauth.as_ref()?.inbox()
}

async fn verify(State(app): State<App>, Query(q): Query<Challenge>) -> Result<String, StatusCode> {
    let cfg = config(&app).ok_or(StatusCode::FORBIDDEN)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, cfg.signing_secret.as_bytes());
    let expected = hmac::sign(&key, cfg.verify_token.as_bytes());
    if q.mode != "subscribe"
        || q.challenge.is_empty()
        || q.challenge.len() > 256
        || hmac::verify(&key, q.token.as_bytes(), expected.as_ref()).is_err()
    {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(q.challenge)
}

fn signature(headers: &HeaderMap) -> Option<[u8; 32]> {
    let mut values = headers.get_all("x-hub-signature-256").iter();
    let hex = values.next()?.to_str().ok()?.strip_prefix("sha256=")?;
    if values.next().is_some() || hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; 32];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(bytes)
}

async fn receive(State(app): State<App>, headers: HeaderMap, body: Bytes) -> StatusCode {
    let (Some(cfg), Some(tag)) = (config(&app), signature(&headers)) else {
        return StatusCode::FORBIDDEN;
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, cfg.signing_secret.as_bytes());
    if hmac::verify(&key, &body, &tag).is_err() {
        return StatusCode::FORBIDDEN;
    }
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        return StatusCode::BAD_REQUEST;
    };
    if payload["object"] != "instagram" || !payload["entry"].is_array() {
        return StatusCode::BAD_REQUEST;
    }
    match deliver(&app, cfg, &payload).await {
        Ok(()) => StatusCode::OK,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

fn timestamp(v: &Value) -> Option<DateTime<Utc>> {
    let t = v.as_i64()?;
    if t >= 1_000_000_000_000 {
        DateTime::from_timestamp_millis(t)
    } else {
        DateTime::from_timestamp(t, 0)
    }
}

struct Event<'a> {
    channel: &'static str,
    id: &'a str,
    root: &'a str,
    actor: &'a str,
    media: Option<&'a str>,
    text: &'a str,
    happened: DateTime<Utc>,
    deleted: bool,
}

fn numeric(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| id(s))
}

fn comment<'a>(v: &'a Value, owner: &str, at: DateTime<Utc>) -> Option<Event<'a>> {
    let author = numeric(&v["from"]["id"])?;
    if author == owner || v["from"]["self_ig_scoped_id"] == owner {
        return None;
    }
    let id = numeric(&v["id"])?;
    let actor = v["from"]["username"]
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
        })
        .unwrap_or(author);
    Some(Event {
        channel: "comment",
        id,
        root: numeric(&v["parent_id"]).unwrap_or(id),
        actor,
        media: numeric(&v["media"]["id"]),
        text: v["text"].as_str()?,
        happened: at,
        deleted: false,
    })
}

fn message<'a>(v: &'a Value, owner: &str, at: DateTime<Utc>) -> Option<Event<'a>> {
    let author = numeric(&v["sender"]["id"])?;
    let m = &v["message"];
    if author == owner
        || v["recipient"]["id"] != owner
        || m["is_echo"] == true
        || m["is_self"] == true
    {
        return None;
    }
    let mid = m["mid"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 1024)?;
    let deleted = m["is_deleted"] == true;
    Some(Event {
        channel: "message",
        id: mid,
        root: author,
        actor: author,
        media: None,
        text: if deleted { "" } else { m["text"].as_str()? },
        happened: if deleted {
            at
        } else {
            timestamp(&v["timestamp"]).unwrap_or(at)
        },
        deleted,
    })
}

fn hash(channel: &str, key: &str) -> Vec<u8> {
    digest::digest(&digest::SHA256, format!("{channel}:{key}").as_bytes())
        .as_ref()
        .to_vec()
}

async fn save(tx: &tokio_postgres::Transaction<'_>, e: Event<'_>) -> Result<(), Error> {
    let event = hash(e.channel, e.id);
    // Retain a short-lived receipt through manual deletion and unsends.
    let first = tx
        .execute(
            "INSERT INTO inbox_receipts(event) VALUES($1) ON CONFLICT DO NOTHING",
            &[&event],
        )
        .await?;
    if e.deleted {
        tx.execute("DELETE FROM inbox_items WHERE event=$1", &[&event])
            .await?;
        return Ok(());
    }
    let body = e.text.trim();
    if first == 0 || body.is_empty() || body.len() > 16384 || body.contains('\0') {
        return Ok(());
    }
    let thread = hash(e.channel, e.root)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let (category, deadline) = classify(body);
    tx.execute(
        "INSERT INTO inbox_items(event,thread,happened,channel,actor,media,body,category,deadline)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT(event) DO NOTHING",
        &[
            &event,
            &thread,
            &e.happened,
            &e.channel,
            &e.actor,
            &e.media,
            &body,
            &category,
            &deadline,
        ],
    )
    .await?;
    Ok(())
}

async fn deliver(app: &App, cfg: &Settings, payload: &Value) -> Result<(), Error> {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    // Serialize receipt writes with disconnect, erasure and thread actions.
    let Some((owner, since)) = super::active(&tx, app).await? else {
        return Ok(());
    };
    let now = Utc::now();
    let fresh = |t: DateTime<Utc>| {
        t >= since && t >= now - Duration::hours(24) && t <= now + Duration::minutes(5)
    };
    for entry in payload["entry"].as_array().into_iter().flatten() {
        if entry["id"] != owner {
            continue;
        }
        let Some(at) = timestamp(&entry["time"]).filter(|t| fresh(*t)) else {
            continue;
        };
        if cfg.comments {
            for change in entry["changes"].as_array().into_iter().flatten() {
                if change["field"] == "comments"
                    && let Some(e) = comment(&change["value"], &owner, at)
                {
                    save(&tx, e).await?;
                }
            }
        }
        if cfg.messages {
            for value in entry["messaging"].as_array().into_iter().flatten() {
                if let Some(e) = message(value, &owner, at)
                    && fresh(e.happened)
                {
                    save(&tx, e).await?;
                }
            }
        }
    }
    tx.commit().await?;
    Ok(())
}
