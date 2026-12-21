use crate::{App, Error, Post, audit::median, latest_in, traffic::Traffic};
use axum::{Json, extract::State};
use chrono::{Datelike, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[cfg(test)]
mod radar_tests;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Focus {
    Photography,
    Travel,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Trend {
    untrusted_title: String,
    untrusted_test: String,
    source: String,
    published: String,
    pub(crate) metric: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) focus: Option<Focus>,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct Item {
    #[serde(flatten)]
    pub trend: Trend,
    pub age_days: i64,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct Radar {
    pub trends: Vec<Item>,
    #[serde(flatten)]
    pub update: Update,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct Update {
    researched: Option<String>,
    radar_status: &'static str,
}

#[derive(Serialize, JsonSchema)]
struct Split {
    boundary_pct: f64,
    lower_n: usize,
    higher_n: usize,
    lower_reach: f64,
    higher_reach: f64,
}

#[derive(Serialize, JsonSchema)]
struct Growth {
    last_post: String,
    year: i32,
    reels: usize,
    promoted_excluded: usize,
    unknown_promotion: usize,
    reach_n: usize,
    median_reach: Option<f64>,
    carousel_reach: Option<f64>,
    carousel_n: usize,
    skip_pct: Option<f64>,
    skip_n: usize,
    top_three_save_pct: Option<f64>,
    saves_n: usize,
    after_top_three: Option<Split>,
    experiment: String,
}

#[derive(Serialize, JsonSchema)]
pub struct Brief {
    instagram: Option<Growth>,
    followers: Option<i64>,
    change_7d: Option<i64>,
    #[serde(flatten)]
    pub(crate) radar: Radar,
    traffic: Option<Traffic>,
    campaigns_28d: Vec<crate::traffic::Campaign>,
    refreshed: Option<String>,
    traffic_failed: bool,
    enquiries_28d: i64,
    orders_28d: i64,
}

pub(crate) fn signal(posts: &[Post]) -> Option<(&'static str, String)> {
    let g = analyze(posts)?;
    let detail = match g.experiment.as_str() {
        "opening" => {
            let s = g.after_top_three?;
            (
                "opening",
                format!(
                    "Po pominięciu trzech największych zasięgów mediana zasięgu rolek przy pominięciach do {:.1}% wyniosła {:.0} (n={}), powyżej {:.0} (n={}).",
                    s.boundary_pct, s.lower_reach, s.lower_n, s.higher_reach, s.higher_n
                ),
            )
        }
        "saves" => (
            "saves",
            format!(
                "Trzy rolki zebrały {:.1}% zapisów wśród {} rolek z pomiarem.",
                g.top_three_save_pct?, g.saves_n
            ),
        ),
        _ => return None,
    };
    Some((
        detail.0,
        format!(
            "Raport wzrostu · {} · {} Nieznana promocja wśród rolek i karuzel: {}.",
            g.year, detail.1, g.unknown_promotion
        ),
    ))
}

fn analyze(posts: &[Post]) -> Option<Growth> {
    let last = posts.iter().map(|p| p.published_at).max()?;
    let year = last.year();
    let cohort: Vec<_> = posts
        .iter()
        .filter(|p| {
            p.published_at.year() == year && matches!(p.format.as_str(), "reel" | "carousel")
        })
        .collect();
    let usable = cohort.iter().copied().filter(|p| p.boosted != Some(true));
    let carousels: Vec<_> = usable
        .clone()
        .filter(|p| p.format == "carousel")
        .filter_map(|p| p.reach.map(|n| n as f64))
        .collect();
    let reels: Vec<_> = usable.filter(|p| p.format == "reel").collect();
    let reach: Vec<_> = reels
        .iter()
        .filter_map(|p| p.reach.map(|v| v as f64))
        .collect();
    let skips: Vec<_> = reels.iter().filter_map(|p| p.skip_pct).collect();
    let mut saves: Vec<_> = reels.iter().filter_map(|p| p.saves).collect();
    saves.sort_unstable_by(|a, b| b.cmp(a));
    let total: i64 = saves.iter().sum();
    let skip_n = skips.len();
    let skip_pct = median(skips);
    let after_top_three = skip_pct.and_then(|boundary_pct| {
        let mut measured: Vec<_> = reels
            .iter()
            .filter_map(|p| Some((p.reach?, p.skip_pct?)))
            .collect();
        measured.sort_by_key(|r| std::cmp::Reverse(r.0));
        let mut lower = vec![];
        let mut higher = vec![];
        for (reach, skip) in measured.into_iter().skip(3) {
            if skip <= boundary_pct {
                lower.push(reach as f64)
            } else {
                higher.push(reach as f64)
            }
        }
        if lower.len() < 3 || higher.len() < 3 {
            return None;
        }
        Some(Split {
            boundary_pct,
            lower_n: lower.len(),
            higher_n: higher.len(),
            lower_reach: median(lower)?,
            higher_reach: median(higher)?,
        })
    });
    let experiment = match &after_top_three {
        Some(s) if s.lower_reach > s.higher_reach => "opening",
        _ if saves.len() >= 6 && total > 0 => "saves",
        _ => "baseline",
    }
    .into();
    Some(Growth {
        last_post: last.date_naive().to_string(),
        year,
        reels: reels.len(),
        promoted_excluded: cohort.iter().filter(|p| p.boosted == Some(true)).count(),
        unknown_promotion: cohort.iter().filter(|p| p.boosted.is_none()).count(),
        reach_n: reach.len(),
        median_reach: median(reach),
        carousel_n: carousels.len(),
        carousel_reach: median(carousels),
        skip_pct,
        skip_n,
        saves_n: saves.len(),
        top_three_save_pct: (total > 0 && saves.len() >= 6)
            .then(|| 100. * saves[..3].iter().sum::<i64>() as f64 / total as f64),
        after_top_three,
        experiment,
    })
}

fn validate(rows: &[Trend], today: NaiveDate) -> Result<(), Error> {
    if rows.is_empty() || rows.len() > 5 {
        return Err(Error::Invalid);
    }
    let mut titles = BTreeSet::new();
    let mut sources = BTreeSet::new();
    for row in rows {
        let url = reqwest::Url::parse(&row.source).map_err(|_| Error::Invalid)?;
        let date = row
            .published
            .parse::<NaiveDate>()
            .map_err(|_| Error::Invalid)?;
        if !matches!(
            row.metric.as_str(),
            "skip" | "saves" | "shares" | "reach" | "clicks"
        ) || !(0..=90).contains(&(today - date).num_days())
            || date.to_string() != row.published
            || !titles.insert(
                row.untrusted_title
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase(),
            )
            || !sources.insert(url.as_str().trim_end_matches('/').to_owned())
            || url.scheme() != "https"
            || !row.source.starts_with("https://")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.domain().is_none_or(|d| !d.contains('.'))
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || row.source.len() > 320
            || row.source.contains(['\\', '@'])
            || row.source.contains(char::is_whitespace)
            || [&row.untrusted_title, &row.untrusted_test, &row.source]
                .iter()
                .any(|s| {
                    s.contains(|c: char| {
                        c.is_control()
                            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    })
                })
            || [(&row.untrusted_title, 90), (&row.untrusted_test, 220)]
                .iter()
                .any(|(s, n)| s.trim().is_empty() || s.chars().count() > *n)
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

fn title_focus(title: &str) -> Option<Focus> {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .find_map(|word| {
            if ["fotograf", "photograph", "zdjęci", "obiektyw"]
                .iter()
                .any(|s| word.starts_with(s))
                || matches!(word, "zdjęć" | "photo" | "photos" | "portrait" | "exif")
            {
                Some(Focus::Photography)
            } else if ["podróż", "wypraw", "wyciecz"]
                .iter()
                .any(|s| word.starts_with(s))
                || matches!(
                    word,
                    "travel" | "travelling" | "traveling" | "trip" | "trips"
                )
            {
                Some(Focus::Travel)
            } else {
                None
            }
        })
}

fn radar(data: Option<&str>, researched: Option<NaiveDate>, today: NaiveDate) -> Radar {
    let mut result = Radar {
        trends: Vec::new(),
        update: Update {
            researched: researched.map(|d| d.to_string()),
            radar_status: "empty",
        },
    };
    let (Some(data), Some(date)) = (data, researched) else {
        return result;
    };
    if (today - date).num_days() >= 14 {
        result.update.radar_status = "stale";
        return result;
    }
    result.update.radar_status = "invalid";
    let Ok(rows) = serde_json::from_str::<Vec<Trend>>(data) else {
        return result;
    };
    if date > today || data.len() > 7800 || validate(&rows, date).is_err() {
        return result;
    }
    let total = rows.len();
    for mut trend in rows {
        let Ok(published) = trend.published.parse::<NaiveDate>() else {
            continue;
        };
        let age_days = (today - published).num_days();
        if age_days <= 90 {
            trend.focus = trend.focus.or_else(|| title_focus(&trend.untrusted_title));
            result.trends.push(Item { trend, age_days });
        }
    }
    result.update.radar_status = match result.trends.len() {
        0 => "stale",
        n if n == total => "fresh",
        _ => "partial",
    };
    result
}

pub(crate) async fn research(tx: &tokio_postgres::Transaction<'_>) -> Result<Radar, Error> {
    let row = tx
        .query_opt("SELECT trends, researched FROM growth_feed", &[])
        .await?;
    Ok(radar(
        row.as_ref().and_then(|r| r.get(0)),
        row.as_ref().and_then(|r| r.get(1)),
        Utc::now().date_naive(),
    ))
}

pub async fn update(
    State(app): State<App>,
    Json(rows): Json<Vec<Trend>>,
) -> Result<Json<usize>, Error> {
    let today = Utc::now().date_naive();
    validate(&rows, today)?;
    let _guard = app.guard()?;
    let data = serde_json::to_string(&rows).map_err(|_| Error::Invalid)?;
    if data.len() > 7800 {
        return Err(Error::Invalid);
    }
    app.connect().await?.execute(
      "INSERT INTO growth_feed(trends,researched) VALUES($1,$2) ON CONFLICT(owner) DO UPDATE SET trends=excluded.trends,researched=excluded.researched",
      &[&data,&today]).await?;
    Ok(Json(rows.len()))
}

pub async fn brief(app: &App) -> Result<Brief, Error> {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let instagram = analyze(&latest_in(&tx).await?);
    let today = Utc::now().date_naive();
    let row=tx.query_one("SELECT trends,researched,traffic,refreshed,coalesce(failed,false),
        (SELECT followers FROM account_history ORDER BY observed_at DESC LIMIT 1),
        (SELECT followers FROM account_history WHERE (observed_at AT TIME ZONE 'UTC')::date=$1::date-7 ORDER BY observed_at DESC LIMIT 1),
        (SELECT count(*) FROM portfolio_events WHERE kind='enquiry' AND day BETWEEN $1::date-27 AND $1),
        (SELECT count(*) FROM portfolio_events WHERE kind='order' AND day BETWEEN $1::date-27 AND $1),
        (SELECT (max(observed_at) AT TIME ZONE 'UTC')::date FROM account_history)
        FROM instagram LEFT JOIN growth_feed ON owner=one",&[&today]).await?;
    let mut campaigns_28d: Vec<_> = crate::traffic::campaigns(&tx, row.get(2))
        .await?
        .into_values()
        .collect();
    let rank = |c: &crate::traffic::Campaign| {
        (c.orders, c.qualified, c.enquiries, c.email_clicks, c.views)
    };
    campaigns_28d.sort_by(|a, b| rank(b).cmp(&rank(a)).then_with(|| a.slug.cmp(&b.slug)));
    campaigns_28d.truncate(5);
    tx.commit().await?;
    let followers = row.get::<_, Option<i64>>(5);
    let old = row.get::<_, Option<i64>>(6);
    let change_7d = if row.get::<_, Option<NaiveDate>>(9) == Some(today) {
        followers.zip(old).map(|(a, b)| a - b)
    } else {
        None
    };
    let radar = radar(row.get(0), row.get(1), today);
    Ok(Brief {
        instagram,
        followers,
        change_7d,
        radar,
        campaigns_28d,
        traffic: row
            .get::<_, Option<String>>(2)
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(|_| Error::Storage)?,
        refreshed: row
            .get::<_, Option<chrono::DateTime<Utc>>>(3)
            .map(|d| d.to_rfc3339()),
        traffic_failed: row.get(4),
        enquiries_28d: row.get(7),
        orders_28d: row.get(8),
    })
}

pub async fn read(State(app): State<App>) -> Result<Json<Brief>, Error> {
    brief(&app).await.map(Json)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn topic() -> Trend {
        Trend {
            focus: None,
            untrusted_title: "Test".into(),
            untrusted_test: "Compare openings".into(),
            metric: "skip".into(),
            source: "https://example.org/study".into(),
            published: Utc::now().date_naive().to_string(),
        }
    }

    #[test]
    fn promotion_and_outliers() {
        let mut rows = crate::data::parse(crate::EXAMPLE).unwrap();
        for (i, p) in rows.iter_mut().enumerate() {
            p.format = "reel".into();
            p.boosted = None;
            p.skip_pct = Some([0., 5., 10., 15., 20., 25., 30., 35., 40.][i]);
            p.reach = Some([400, 500, 450, 1100, 1200, 1000, 90, 110, 100][i]);
            p.saves = Some(0);
        }
        let result = analyze(&rows).unwrap();
        assert!(result.top_three_save_pct.is_none());
        assert_eq!(result.experiment, "opening");
        let split = result.after_top_three.unwrap();
        assert_eq!((split.lower_n, split.higher_n), (3, 3));
        assert_eq!((split.lower_reach, split.higher_reach), (450., 100.));
        rows[2].boosted = Some(true);
        assert!(analyze(&rows).unwrap().after_top_three.is_none());
        assert!(analyze(&[]).is_none());
    }

    #[tokio::test]
    async fn database_snapshots_growth() {
        if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
            return;
        }
        let (app, db, schema) = crate::archive::tests::db_fixture().await;
        let result = brief(&app).await.unwrap();
        assert!(result.traffic.is_none() && result.change_7d.is_none());
        let _ = update(State(app.clone()), Json(vec![topic()]))
            .await
            .unwrap();
        for url in [
            "http://example.org",
            "https://user@example.org",
            "https://example.org/?token=z",
            "javascript:bad",
        ] {
            let mut invalid = topic();
            invalid.source = url.into();
            assert!(
                update(State(app.clone()), Json(vec![invalid]))
                    .await
                    .is_err()
            );
        }
        db.batch_execute("INSERT INTO account_history(observed_at,followers) VALUES(now(),92),(now()-interval '7 days',94)").await.unwrap();
        let result = brief(&app).await.unwrap();
        assert_eq!(result.change_7d, Some(-2));
        assert_eq!(result.radar.trends.len(), 1);
        db.batch_execute("UPDATE growth_feed SET researched=researched-14")
            .await
            .unwrap();
        assert!(brief(&app).await.unwrap().radar.trends.is_empty());
        db.batch_execute("DELETE FROM instagram").await.unwrap();
        assert_eq!(
            db.query_one("SELECT count(*) FROM growth_feed", &[])
                .await
                .unwrap()
                .get::<_, i64>(0),
            0
        );
        db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
            .await
            .unwrap();
    }
}
