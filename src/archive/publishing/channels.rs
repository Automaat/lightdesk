mod bundle;
#[cfg(test)]
pub(in crate::archive) mod tests;

use super::{App, Error, Json, NaiveDate, Path, Scope, State, approved, artifacts, json};
use crate::archive::{portfolio, renders};
use axum::response::{IntoResponse, Response};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Channel {
    Youtube,
    Tiktok,
    Pinterest,
    Newsletter,
}

impl Channel {
    fn key(self) -> &'static str {
        match self {
            Self::Youtube => "youtube",
            Self::Tiktok => "tiktok",
            Self::Pinterest => "pinterest",
            Self::Newsletter => "newsletter",
        }
    }
    fn video(self) -> bool {
        matches!(self, Self::Youtube | Self::Tiktok)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Variant {
    expected: String,
    channel: Channel,
    target: String,
    title: String,
    body: String,
    credit: String,
    alt: String,
    slide: usize,
    focus: u8,
    destination: Option<String>,
}

fn line(s: &str, n: usize) -> bool {
    !s.is_empty() && s.trim() == s && s.chars().count() <= n && !s.contains(char::is_control)
}
impl Variant {
    fn valid(&self) -> bool {
        let (title, body) = match self.channel {
            Channel::Youtube => (100, 4500),
            Channel::Tiktok => (90, 1700),
            Channel::Pinterest => (100, 360),
            Channel::Newsletter => (120, 8000),
        };
        line(&self.target, 80)
            && !self.target.contains('@')
            && line(&self.title, title)
            && line(&self.credit, 120)
            && line(&self.alt, 500)
            && self.focus <= 100
            && (1..=10).contains(&self.slide)
            && !self.body.trim().is_empty()
            && self.body.chars().count() <= body
            && !self.body.chars().any(|c| c.is_control() && c != '\n')
            && (self.channel != Channel::Youtube
                || ![&self.title, &self.body, &self.credit]
                    .iter()
                    .any(|s| s.contains(['<', '>'])))
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Action {
    Preview {
        variant: Variant,
    },
    Export {
        variant: Variant,
        proof: String,
        rights: bool,
        consent: bool,
        subscribers: bool,
    },
}

async fn link(db: &tokio_postgres::Client, v: &Variant) -> Result<Option<String>, Error> {
    let Some(key) = &v.destination else {
        return Ok(None);
    };
    let row = db
        .query_opt(
            "SELECT url FROM portfolio_destinations WHERE key=$1",
            &[key],
        )
        .await?
        .ok_or(Error::Channel)?;
    let mut url = portfolio::public_url(row.get(0))?;
    url.query_pairs_mut().extend_pairs([
        ("utm_source", v.channel.key()),
        (
            "utm_medium",
            if v.channel == Channel::Newsletter {
                "email"
            } else {
                "social"
            },
        ),
    ]);
    Ok(Some(url.into()))
}

pub(super) async fn handle(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
    Json(action): Json<Action>,
) -> Result<Response, Error> {
    let (variant, proof) = match action {
        Action::Preview { variant } => (variant, None),
        Action::Export {
            variant,
            proof,
            rights: true,
            consent: true,
            subscribers,
        } if subscribers == (variant.channel == Channel::Newsletter) => (variant, Some(proof)),
        _ => return Err(Error::Channel),
    };
    if !variant.valid() {
        return Err(Error::Channel);
    }
    let _guard = app.guard()?;
    let cfg = scope.0.ok_or(Error::Archive)?;
    let (_, item) = approved(&app, cfg.clone(), week, &variant.expected).await?;
    let feed = item.channel == "feed";
    let slides = if feed { item.text.alt.len() } else { 1 };
    if variant.slide > slides {
        return Err(Error::Channel);
    }
    let db = app.connect().await?;
    let files = artifacts::verified(&db, &item).await?;
    let url = link(&db, &variant).await?;
    let channel = variant.channel.key();
    let sql = "SELECT revision FROM channel_exports
        WHERE library=$1 AND monday=$2 AND day=$3 AND channel=$4";
    let row = db
        .query_opt(sql, &[&cfg.library, &week, &item.day, &channel])
        .await?;
    let revision = row.map_or(0, |r| r.get::<_, i64>(0));
    let (bundle, receipt) = tokio::task::spawn_blocking(move || {
        let bundle = bundle::build(files, feed, &variant, url)?;
        let receipt = renders::hash(
            json!(["channels-v1", revision, variant, bundle.manifest])
                .to_string()
                .as_bytes(),
        );
        Ok::<_, Error>((bundle, receipt))
    })
    .await
    .map_err(|_| Error::Channel)??;
    let Some(proof) = proof else {
        return Ok(Json(json!({
            "manifest": bundle.manifest,
            "proof": receipt,
            "image": STANDARD.encode(&bundle.image)
        }))
        .into_response());
    };
    if receipt != proof {
        return Err(Error::PlanChanged);
    }
    let bytes = tokio::task::spawn_blocking(move || bundle.archive())
        .await
        .map_err(|_| Error::Channel)??;
    // A second tab exporting this channel must review again. Other channels keep their own revision.
    let sql = "INSERT INTO channel_exports AS old(library,monday,day,channel,receipt)
        VALUES($1,$2,$3,$4,$5) ON CONFLICT(library,monday,day,channel) DO UPDATE SET
        revision=old.revision+1,receipt=excluded.receipt,exported_at=now() WHERE old.revision=$6";
    if db
        .execute(
            sql,
            &[
                &cfg.library,
                &week,
                &item.day,
                &channel,
                &receipt,
                &revision,
            ],
        )
        .await?
        != 1
    {
        return Err(Error::PlanChanged);
    }
    Ok(download(channel, bytes))
}

pub(super) async fn example() -> Result<Response, Error> {
    static SAMPLE: tokio::sync::OnceCell<Vec<u8>> = tokio::sync::OnceCell::const_new();
    let bytes = SAMPLE
        .get_or_try_init(|| async {
            tokio::task::spawn_blocking(bundle::example)
                .await
                .map_err(|_| Error::Channel)?
        })
        .await?;
    Ok(download("newsletter-demo", bytes.clone()))
}

pub(super) fn download(channel: &str, bytes: Vec<u8>) -> Response {
    (
        [
            ("content-type", "application/zip".to_string()),
            (
                "content-disposition",
                format!("attachment; filename=lightdesk-{channel}.zip"),
            ),
        ],
        bytes,
    )
        .into_response()
}
