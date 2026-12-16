use crate::{App, Error, config_dir};
use axum::{Json, extract::State};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{NaiveDate, Utc};
use ring::signature::Ed25519KeyPair;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::PermissionsExt,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reader {
    origin: String,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    day: NaiveDate,
    page: String,
    ig: u8,
    views: u32,
    clicks: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Window {
    as_of: NaiveDate,
    rows: Vec<Row>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Default)]
pub struct Totals {
    views: u64,
    instagram_views: u64,
    email_clicks: u64,
    instagram_email_clicks: u64,
}

impl Totals {
    fn add(&mut self, row: &Row) {
        self.views += u64::from(row.views);
        self.email_clicks += u64::from(row.clicks);
        if row.ig == 1 {
            self.instagram_views += u64::from(row.views);
            self.instagram_email_clicks += u64::from(row.clicks);
        }
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
pub struct Traffic {
    as_of: String,
    totals: Totals,
    sections: BTreeMap<String, Totals>,
}

fn aggregate(input: Window, today: NaiveDate) -> Result<Traffic, Error> {
    if input.as_of != today || input.rows.len() > 28 * 6 * 2 {
        return Err(Error::Invalid);
    }
    let mut totals = Totals::default();
    let mut sections = BTreeMap::<String, Totals>::new();
    let mut seen = BTreeSet::new();
    for row in input.rows {
        if row.ig > 1
            || !matches!(
                row.page.as_str(),
                "home" | "trips" | "work" | "blog" | "contact" | "other"
            )
            || !(0..28).contains(&(today - row.day).num_days())
            || !seen.insert((row.day, row.page.clone(), row.ig))
        {
            return Err(Error::Invalid);
        }
        totals.add(&row);
        sections.entry(row.page.clone()).or_default().add(&row);
    }
    Ok(Traffic {
        as_of: today.to_string(),
        totals,
        sections,
    })
}

async fn get() -> anyhow::Result<Traffic> {
    let path = config_dir()
        .ok_or_else(|| anyhow::anyhow!("no config"))?
        .join("portfolio-reader.json");
    let info = path.symlink_metadata()?;
    anyhow::ensure!(info.is_file() && info.permissions().mode() & 0o077 == 0 && info.len() <= 4096);
    let cfg: Reader = serde_json::from_slice(&std::fs::read(path)?)?;
    let origin = reqwest::Url::parse(&cfg.origin)?;
    anyhow::ensure!(
        origin.scheme() == "https" && origin.origin().ascii_serialization() == cfg.origin
    );
    let endpoint = origin.join("/_metrics")?;
    let pair = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&STANDARD.decode(cfg.key)?)
        .map_err(|_| anyhow::anyhow!("key"))?;
    let timestamp = Utc::now().timestamp().to_string();
    let signature = pair.sign(format!("{endpoint}\n{timestamp}").as_bytes());
    let mut response = crate::meta::client()?
        .get(endpoint)
        .header("X-Lightdesk-Time", timestamp)
        .header("X-Lightdesk-Signature", STANDARD.encode(signature.as_ref()))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(bytes.len() + chunk.len() <= 65536);
        bytes.extend_from_slice(&chunk);
    }
    aggregate(serde_json::from_slice(&bytes)?, Utc::now().date_naive())
        .map_err(|_| anyhow::anyhow!("invalid traffic"))
}

async fn sync(app: &App) -> Result<bool, Error> {
    let _guard = app.guard()?;
    let value = get()
        .await
        .ok()
        .and_then(|v| serde_json::to_string(&v).ok());
    app.connect().await?.execute(
        "INSERT INTO growth_feed (traffic,refreshed,failed) VALUES($1::text,CASE WHEN $1::text IS NOT NULL THEN now() END,$1 IS NULL)
        ON CONFLICT(owner) DO UPDATE SET failed=excluded.failed,traffic=coalesce(excluded.traffic,growth_feed.traffic),refreshed=coalesce(excluded.refreshed,growth_feed.refreshed)",
        &[&value]).await?;
    Ok(value.is_some())
}

pub async fn refresh(State(app): State<App>) -> Result<Json<bool>, Error> {
    sync(&app).await.map(Json)
}

pub async fn worker(app: App) {
    loop {
        let delay = if config_dir().is_some_and(|p| p.join("portfolio-reader.json").exists()) {
            match sync(&app).await {
                Ok(true) => 21600,
                Err(Error::Busy) => 120,
                _ => 3600,
            }
        } else {
            3600
        };
        tokio::time::sleep(std::time::Duration::from_secs(delay)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_email_actions_and_reject_duplicate_or_expired_buckets() {
        let today = Utc::now().date_naive();
        let row = |ig, day| Row {
            day,
            ig,
            page: "contact".into(),
            views: 5,
            clicks: 1,
        };
        let run = |rows| aggregate(Window { as_of: today, rows }, today);
        let got = run(vec![row(0, today), row(1, today)]).unwrap();
        assert_eq!(got.totals.instagram_views, 5);
        assert_eq!(got.totals.email_clicks, 2);
        assert_eq!(got.sections["contact"].views, 10);
        assert!(run(vec![row(0, today), row(0, today)]).is_err());
        assert!(run(vec![row(1, today - chrono::Days::new(28))]).is_err());
    }
}
