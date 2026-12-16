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
    campaigns: Option<Breakdown>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Breakdown {
    partial: bool,
    rows: Vec<Bucket>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bucket {
    digest: String,
    views: u64,
    clicks: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Counts {
    views: u64,
    email_clicks: u64,
}

#[derive(Serialize, Deserialize)]
struct Cache {
    #[serde(flatten)]
    traffic: Traffic,
    // Only the local cache contains keys. Growth returns a bounded projection.
    by_tag: Option<BTreeMap<String, Counts>>,
}

#[derive(Serialize, schemars::JsonSchema)]
pub struct Campaign {
    pub slug: String,
    pub untrusted_title: Option<String>,
    pub views: u64,
    pub email_clicks: u64,
    pub enquiries: i64,
    pub qualified: i64,
    pub orders: i64,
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
    pub campaigns_partial: Option<bool>,
    totals: Totals,
    sections: BTreeMap<String, Totals>,
}

fn aggregate(
    input: Window,
    today: NaiveDate,
) -> Result<(Traffic, BTreeMap<String, Counts>), Error> {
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
    let mut buckets = BTreeMap::new();
    let partial = input.campaigns.as_ref().map(|b| b.partial);
    if let Some(b) = input.campaigns {
        if b.rows.len() > 28 * 64 {
            return Err(Error::Invalid);
        }
        let mut views = totals.instagram_views;
        let mut clicks = totals.instagram_email_clicks;
        for row in b.rows {
            if row.digest.len() != 64
                || !row
                    .digest
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                || buckets.contains_key(&row.digest)
            {
                return Err(Error::Invalid);
            }
            views = views.checked_sub(row.views).ok_or(Error::Invalid)?;
            clicks = clicks.checked_sub(row.clicks).ok_or(Error::Invalid)?;
            buckets.insert(
                row.digest,
                Counts {
                    views: row.views,
                    email_clicks: row.clicks,
                },
            );
        }
    }
    Ok((
        Traffic {
            as_of: today.to_string(),
            campaigns_partial: partial,
            totals,
            sections,
        },
        buckets,
    ))
}

async fn get() -> anyhow::Result<(String, Window)> {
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
        anyhow::ensure!(bytes.len() + chunk.len() <= 320 * 1024);
        bytes.extend_from_slice(&chunk);
    }
    Ok((cfg.origin, serde_json::from_slice(&bytes)?))
}

async fn cache(app: &App, origin: String, input: Window) -> Result<String, Error> {
    let (traffic, mut buckets) = aggregate(input, Utc::now().date_naive())?;
    let mut by_tag = None;
    if traffic.campaigns_partial.is_some() {
        let mut matches = BTreeMap::new();
        let db = app.connect().await?;
        for row in db
            .query(
                "SELECT tag,encode(sha256(convert_to(tag,'UTF8')),'hex')
            FROM portfolio_campaigns c JOIN portfolio_destinations d ON c.destination=d.key
            WHERE starts_with(d.url,$1)",
                &[&format!("{origin}/")],
            )
            .await?
        {
            let hash: &str = row.get(1);
            // A missing bucket on a truncated report is unknown, not zero.
            if let Some(counts) = buckets.remove(hash) {
                matches.insert(row.get::<_, String>(0), counts);
            } else if traffic.campaigns_partial == Some(false) {
                matches.insert(row.get(0), Counts::default());
            }
        }
        by_tag = Some(matches);
    }
    serde_json::to_string(&Cache { traffic, by_tag }).map_err(|_| Error::Storage)
}

pub async fn campaigns(
    tx: &tokio_postgres::Transaction<'_>,
    value: Option<&str>,
) -> Result<BTreeMap<String, Campaign>, Error> {
    let mut out = BTreeMap::new();
    let Some(value) = value else { return Ok(out) };
    let cached: Cache = serde_json::from_str(value).map_err(|_| Error::Storage)?;
    let Some(mut map) = cached.by_tag else {
        return Ok(out);
    };
    let date = cached
        .traffic
        .as_of
        .parse::<NaiveDate>()
        .map_err(|_| Error::Storage)?;
    let sql = "SELECT c.tag,c.slug,
        (SELECT title FROM snapshots WHERE media_id=c.post ORDER BY observed_at DESC LIMIT 1),
        count(*) FILTER(WHERE kind='enquiry'), count(*) FILTER(WHERE qualified),
        count(*) FILTER(WHERE kind='order')
        FROM portfolio_campaigns c LEFT JOIN portfolio_events e
        ON c.tag=e.tag AND e.day BETWEEN $1::date-27 AND $1
        GROUP BY c.tag";
    for row in tx.query(sql, &[&date]).await? {
        let tag: String = row.get(0);
        if let Some(counts) = map.remove(&tag) {
            let campaign = Campaign {
                slug: row.get(1),
                untrusted_title: row
                    .get::<_, Option<&str>>(2)
                    .map(crate::archive::agent::label),
                views: counts.views,
                email_clicks: counts.email_clicks,
                enquiries: row.get(3),
                qualified: row.get(4),
                orders: row.get(5),
            };
            out.insert(tag, campaign);
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) async fn test_cache(app: &App, body: serde_json::Value) -> Result<String, Error> {
    cache(
        app,
        "https://example.org".into(),
        serde_json::from_value(body).unwrap(),
    )
    .await
}

async fn sync(app: &App) -> Result<bool, Error> {
    let _guard = app.guard()?;
    let value = match get().await {
        Ok((origin, window)) => cache(app, origin, window).await.ok(),
        Err(_) => None,
    };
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
    fn campaigns_are_a_bounded_subset_of_instagram() {
        let today = Utc::now().date_naive();
        let bucket = serde_json::json!({"digest":"a".repeat(64),"views":4,"clicks":1});
        let run = |rows| {
            aggregate(
                serde_json::from_value(serde_json::json!({"as_of":today,"rows":[
            {"day":today,"ig":1,"page":"home","views":4,"clicks":1},
            {"day":today,"ig":0,"page":"home","views":12,"clicks":2}
        ],"campaigns":{"partial":false,"rows":rows}}))
                .unwrap(),
                today,
            )
        };
        let (traffic, groups) = run(vec![bucket.clone()]).unwrap();
        assert_eq!(traffic.totals.views, 16);
        assert_eq!(groups.len(), 1);
        assert!(run(vec![bucket.clone(), bucket.clone()]).is_err());
        for (field, bad) in [
            ("digest", serde_json::json!("foo")),
            ("views", serde_json::json!(5)),
            ("clicks", serde_json::json!(2)),
        ] {
            let mut item = bucket.clone();
            item[field] = bad;
            assert!(run(vec![item]).is_err());
        }
    }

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
        let run = |rows| {
            aggregate(
                Window {
                    as_of: today,
                    rows,
                    campaigns: None,
                },
                today,
            )
        };
        let (got, _) = run(vec![row(0, today), row(1, today)]).unwrap();
        assert_eq!(got.totals.instagram_views, 5);
        assert_eq!(got.totals.email_clicks, 2);
        assert_eq!(got.sections["contact"].views, 10);
        assert!(run(vec![row(0, today), row(0, today)]).is_err());
        assert!(run(vec![row(1, today - chrono::Days::new(28))]).is_err());
    }
}
