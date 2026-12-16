mod events;
mod interest;
#[cfg(test)]
mod interest_tests;
#[cfg(test)]
mod tests;

use super::{App, Error, Json, Reply, Scope, State, Value, json};
use axum::extract::Query;
use reqwest::Url;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use tokio_postgres::Transaction;

const MAX_GR: i64 = 1_000_000_000;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Options {
    page: u16,
    interest: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Destination {
        key: String,
        kind: String,
        url: String,
    },
    Campaign {
        slug: String,
        destination: String,
        post: Option<String>,
        minutes: Option<i32>,
        cost_gr: i64,
    },
    Effort {
        tag: String,
        version: String,
        minutes: Option<i32>,
        cost_gr: i64,
    },
    Interest {
        tag: String,
        version: String,
        kind: String,
        target: i32,
        fulfilment_minutes: i32,
        disclosed: bool,
    },
    Validate {
        tag: String,
        version: String,
        qualified: i64,
        confirmed: bool,
    },
    Detach {
        tag: String,
        version: String,
    },
    Preview {
        events: Vec<events::Event>,
    },
    Import {
        events: Vec<events::Event>,
        consent: bool,
    },
    Remove {
        event_id: String,
        version: String,
    },
    Retire {
        tag: String,
        version: String,
    },
    Unlink {
        key: String,
        url: String,
    },
}

pub(super) fn public_url(raw: &str) -> Result<Url, Error> {
    let url = Url::parse(raw).map_err(|_| Error::Portfolio)?;
    let domain = url.domain().ok_or(Error::Portfolio)?;
    if raw.len() > 512
        || !raw.is_ascii()
        || raw.trim() != raw
        || url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !domain.contains('.')
        || domain.ends_with(".localhost")
        || domain.ends_with(".local")
        || !domain.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        || !(raw == url.as_str() || format!("{raw}/") == url.as_str())
        || !url
            .path()
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'-' | b'_' | b'.' | b'~'))
    {
        return Err(Error::Portfolio);
    }
    Ok(url)
}

fn tagged(raw: &str, slug: &str, tag: &str) -> Result<String, Error> {
    let mut url = public_url(raw)?;
    url.query_pairs_mut().extend_pairs([
        ("utm_source", "instagram"),
        ("utm_medium", "social"),
        ("utm_campaign", slug),
        ("utm_content", tag),
    ]);
    Ok(url.into())
}

fn key_valid(s: &str) -> bool {
    (1..=80).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn effort(cost: i64, minutes: Option<i32>) -> Result<(), Error> {
    if !(0..=MAX_GR).contains(&cost) || minutes.is_some_and(|m| !(1..=1_000_000).contains(&m)) {
        return Err(Error::Portfolio);
    }
    Ok(())
}

async fn edit(tx: &Transaction<'_>, change: Change) -> Result<Value, Error> {
    let n = match change {
        Change::Destination { key, kind, url } => {
            if !key_valid(&key) || !matches!(kind.as_str(), "gallery" | "product" | "contact") {
                return Err(Error::Portfolio);
            }
            let url = public_url(&url)?;
            tx.execute(
                "INSERT INTO portfolio_destinations(key,kind,url)
                SELECT $1,$2,$3 WHERE (SELECT count(*) FROM portfolio_destinations)<500
                ON CONFLICT DO NOTHING",
                &[&key, &kind, &url.as_str()],
            )
            .await?
        }
        Change::Campaign {
            slug,
            destination,
            post,
            minutes,
            cost_gr,
        } => {
            effort(cost_gr, minutes)?;
            if !key_valid(&slug)
                || !slug.starts_with(|c: char| c.is_ascii_lowercase())
                || slug != slug.to_ascii_lowercase()
                || !key_valid(&destination)
            {
                return Err(Error::Portfolio);
            }
            let mut bytes = [0u8; 16];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| Error::Storage)?;
            let tag = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
            tx.execute(
                "INSERT INTO portfolio_campaigns(tag,slug,destination,post,minutes,cost_gr)
                SELECT $1,$2,key,$4,$5,$6 FROM portfolio_destinations WHERE key=$3
                AND ($4::text IS NULL OR EXISTS (SELECT 1 FROM snapshots WHERE media_id=$4))
                AND (SELECT count(*) FROM portfolio_campaigns)<1000 ON CONFLICT DO NOTHING",
                &[&tag, &slug, &destination, &post, &minutes, &cost_gr],
            )
            .await?
        }
        Change::Effort {
            tag,
            version,
            minutes,
            cost_gr,
        } => {
            effort(cost_gr, minutes)?;
            tx.execute(
                "UPDATE portfolio_campaigns SET minutes=$3,cost_gr=$4,version=version+1
                WHERE tag=$1 AND version::text=$2",
                &[&tag, &version, &minutes, &cost_gr],
            )
            .await?
        }
        Change::Interest { .. } | Change::Validate { .. } | Change::Detach { .. } => {
            interest::edit(tx, change).await?
        }
        Change::Remove { event_id, version } => {
            let removed = tx.query_opt(
                "DELETE FROM portfolio_events WHERE event_id=$1 AND seq::text=$2 RETURNING tag,qualified",
                &[&event_id, &version],
            ).await?.ok_or(Error::PortfolioConflict)?;
            if removed.get::<_, Option<bool>>(1) == Some(true)
                && let Some(tag) = removed.get::<_, Option<String>>(0)
            {
                interest::recheck(tx, &tag).await?;
            }
            1
        }
        Change::Retire { tag, version } => {
            tx.execute(
                "DELETE FROM portfolio_campaigns WHERE tag=$1 AND version::text=$2
                AND NOT EXISTS(SELECT 1 FROM portfolio_events WHERE tag=$1)
                AND NOT EXISTS(SELECT 1 FROM interest_offers WHERE tag=$1)",
                &[&tag, &version],
            )
            .await?
        }
        Change::Unlink { key, url } => {
            tx.execute(
                "DELETE FROM portfolio_destinations WHERE key=$1 AND url=$2
                AND NOT EXISTS(SELECT 1 FROM portfolio_campaigns WHERE destination=$1)
                AND NOT EXISTS(SELECT 1 FROM editions WHERE destination=$1)",
                &[&key, &url],
            )
            .await?
        }
        Change::Preview { events } => return events::batch(tx, events, false).await,
        Change::Import {
            events,
            consent: true,
        } => return events::batch(tx, events, true).await,
        Change::Import { .. } => return Err(Error::Portfolio),
    };
    if n != 1 {
        return Err(Error::PortfolioConflict);
    }
    Ok(json!({"saved":true}))
}

pub(super) async fn change(State(app): State<App>, body: String) -> Reply {
    // Do not echo rejected fields from an accidental customer export.
    let change = serde_json::from_str(&body).map_err(|_| Error::Portfolio)?;
    let _guard = app.guard()?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    tx.query_one("SELECT one FROM instagram FOR UPDATE", &[])
        .await?;
    let result = edit(&tx, change).await?;
    tx.commit().await?;
    Ok(Json(result))
}

pub(super) async fn list(
    State(app): State<App>,
    scope: Scope,
    Query(opts): Query<Options>,
) -> Reply {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let mut destinations = Vec::new();
    let (library, trips) = scope
        .0
        .as_ref()
        .map(|cfg| {
            (
                cfg.library.as_str(),
                cfg.trips.iter().copied().collect::<Vec<_>>(),
            )
        })
        .unwrap_or_default();
    let rows=tx.query("WITH links AS (
        SELECT l.target,count(*) AS matched FROM archive_links l JOIN archive_assets a USING(library,asset,revision)
        JOIN archive_sync s USING(library,trip)
        WHERE l.library=$1 AND a.trip=ANY($2) AND a.present AND NOT s.offline AND l.kind='portfolio'
        AND l.state='confirmed' GROUP BY l.target)
        SELECT key,kind,url,coalesce(matched,0),
            EXISTS(SELECT 1 FROM editions e WHERE e.destination=d.key AND e.library=$1 AND e.trip=ANY($2))
        FROM portfolio_destinations d LEFT JOIN links ON target=d.key ORDER BY key",
        &[&library,&trips]).await?;
    for row in rows {
        destinations.push(
            json!({"key":row.get::<_,&str>(0),"kind":row.get::<_,&str>(1),
            "url":row.get::<_,&str>(2),"matches":row.get::<_,i64>(3),"has_offers":row.get::<_,bool>(4)}),
        );
    }
    let mut stats = events::totals(&tx).await?;
    let unknown = stats.remove(&None).unwrap_or_default();
    let mut total = unknown;
    let feed = tx
        .query_one(
            "SELECT traffic,failed,refreshed FROM instagram LEFT JOIN growth_feed ON one=owner",
            &[],
        )
        .await?;
    let cached: Option<&str> = feed.get(0);
    let mut attributed = crate::traffic::campaigns(&tx, cached).await?;
    let traffic = cached
        .map(serde_json::from_str::<crate::traffic::Traffic>)
        .transpose()
        .map_err(|_| Error::Storage)?;
    let mut campaigns = Vec::new();
    let rows = tx
        .query(
            "SELECT tag,slug,destination,post,minutes,cost_gr,version::text,url,created,
            i.kind,i.target,i.fulfilment_minutes,i.validated_at,c.affiliate
        FROM portfolio_campaigns c JOIN portfolio_destinations d ON c.destination=d.key
        LEFT JOIN interest_offers i USING(tag) ORDER BY created DESC",
            &[],
        )
        .await?;
    for row in rows {
        let tag: String = row.get(0);
        let slug: &str = row.get(1);
        let url = tagged(row.get(7), slug, &tag)?;
        let mut results = stats.remove(&Some(tag.clone())).unwrap_or_default();
        let minutes: Option<i32> = row.get(4);
        let cost: i64 = row.get(5);
        results.cost_gr += cost;
        total.add(results);
        let (interest, share) = interest::describe(&row, &url);
        campaigns.push(json!({
            "last_28d":attributed.remove(&tag),
            "interest":interest,"share":share,"affiliate":row.get::<_,bool>("affiliate"),
            "tag":tag, "slug":slug, "destination":row.get::<_,&str>(2), "post":row.get::<_,Option<&str>>(3),
            "minutes":minutes, "cost_gr":cost, "version":row.get::<_,&str>(6), "url":url,
            "created":row.get::<_,chrono::DateTime<chrono::Utc>>(8),
            "results":results, "hourly_gr":results.hourly(minutes)
        }));
    }
    let (events, more) = events::page(&tx, opts.page, opts.interest.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"destinations":destinations,"campaigns":campaigns,"unknown":unknown,
        "traffic_failed":feed.get::<_,Option<bool>>(1).unwrap_or_default(),
        "refreshed":feed.get::<_,Option<chrono::DateTime<chrono::Utc>>>(2),
        "campaigns_partial":traffic.and_then(|t|t.campaigns_partial),
        "total":total,"events":events,"more":more}),
    ))
}
