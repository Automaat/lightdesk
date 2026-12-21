use crate::{
    App, EXAMPLE, Error,
    data::{self, Post},
    post_row,
};
use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, Timelike, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    week: Option<NaiveDate>,
    #[serde(default)]
    sample: bool,
}

#[derive(Serialize)]
pub struct Weekly {
    sample: bool,
    week: NaiveDate,
    latest: NaiveDate,
    baseline: NaiveDate,
    unmatched: usize,
    groups: Vec<Group>,
    evidence: Vec<Post>,
    account: [Trend; 2],
}

#[derive(Default, Serialize)]
struct Trend {
    reach_days: usize,
    median_daily_reach: Option<f64>,
    followers: Option<i64>,
    measured_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
struct Group {
    distribution: &'static str,
    dimension: &'static str,
    label: Option<String>,
    current: Summary,
    baseline: Summary,
}

#[derive(Serialize)]
struct Summary {
    ids: Vec<String>,
    saves: Metric,
    shares: Metric,
    follows: Metric,
    watch_seconds: Metric,
}

#[derive(Serialize)]
struct Metric {
    n: usize,
    median: Option<f64>,
    sparse: bool,
}

pub(crate) fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (n > 0).then(|| (values[(n - 1) / 2] + values[n / 2]) / 2.)
}

fn summarize(posts: &[&Post]) -> Summary {
    let metric = |field: fn(&Post) -> Option<i64>, scale: f64| {
        let values: Vec<_> = posts
            .iter()
            .filter_map(|p| {
                let reach = p.reach.filter(|v| *v > 0)?;
                Some(field(p)? as f64 * scale / reach as f64)
            })
            .collect();
        Metric {
            n: values.len(),
            sparse: values.len() < 3,
            median: median(values),
        }
    };
    Summary {
        ids: posts.iter().map(|p| p.media_id.clone()).collect(),
        saves: metric(|p| p.saves, 1000.),
        shares: metric(|p| p.shares, 1000.),
        follows: metric(|p| p.follows, 1000.),
        watch_seconds: metric(|p| p.watch_ms, 0.001),
    }
}

fn dimensions(p: &Post) -> [(&'static str, Option<&str>); 8] {
    [
        ("format", Some(&p.format)),
        ("audience", p.audience.as_deref()),
        ("language", p.language.as_deref()),
        ("subject", p.subject.as_deref()),
        (
            "caption",
            p.caption_chars.map(|n| match n {
                0 => "none",
                1..=100 => "short",
                101..=300 => "medium",
                _ => "long",
            }),
        ),
        ("hook", p.hook.as_deref()),
        (
            "length",
            p.duration_s.map(|n| match n {
                ..=15 => "short",
                16..=30 => "medium",
                _ => "long",
            }),
        ),
        (
            "schedule",
            Some(match p.published_at.hour() {
                0..=5 => "00–06",
                6..=11 => "06–12",
                12..=17 => "12–18",
                _ => "18–24",
            }),
        ),
    ]
}

fn groups(posts: &[Post], week: NaiveDate) -> Vec<Group> {
    let mut cohorts = BTreeMap::new();
    for p in posts {
        let distribution = match p.boosted {
            Some(false) => "organic",
            Some(true) => "boosted",
            None => "unknown",
        };
        for (dimension, label) in dimensions(p) {
            let bucket = cohorts
                .entry((distribution, dimension, label))
                .or_insert_with(|| [Vec::new(), Vec::new()]);
            bucket[usize::from(p.published_at.date_naive() < week)].push(p);
        }
    }
    cohorts
        .into_iter()
        .map(
            |((distribution, dimension, label), [current, baseline])| Group {
                distribution,
                dimension,
                label: label.map(str::to_owned),
                current: summarize(&current),
                baseline: summarize(&baseline),
            },
        )
        .collect()
}

fn monday(date: NaiveDate) -> NaiveDate {
    date - Days::new(date.weekday().num_days_from_monday() as u64)
}

fn midnight(date: NaiveDate) -> DateTime<Utc> {
    date.and_hms_opt(0, 0, 0).unwrap().and_utc()
}

fn analyze(
    rows: Vec<Post>,
    week: NaiveDate,
    latest: NaiveDate,
    sample: bool,
    account: [Trend; 2],
) -> Weekly {
    let baseline = week - Days::new(28);
    let until = week + Days::new(7);
    let mut chosen = BTreeMap::new();
    for row in rows {
        if !(baseline..until).contains(&row.published_at.date_naive()) {
            continue;
        }
        let distance = (row.observed_at - row.published_at - Duration::days(7)).abs();
        let rank = (distance, row.observed_at);
        let slot = chosen.entry(row.media_id.clone()).or_insert(None);
        if distance <= Duration::hours(12) && slot.as_ref().is_none_or(|(old, _)| rank < *old) {
            *slot = Some((rank, row));
        }
    }
    let count = chosen.len();
    let mut evidence: Vec<Post> = chosen.into_values().flatten().map(|(_, p)| p).collect();
    evidence.sort_by_key(|p| std::cmp::Reverse(p.published_at));
    Weekly {
        sample,
        week,
        latest,
        baseline,
        unmatched: count - evidence.len(),
        groups: groups(&evidence, week),
        evidence,
        account,
    }
}

async fn trend(db: &tokio_postgres::Transaction<'_>, week: NaiveDate) -> Result<Trend, Error> {
    let dates: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
        &[&midnight(week), &midnight(week + Days::new(7))];
    let reaches: Vec<_> = db
        .query(
            "SELECT reach FROM daily_reach WHERE period_end > $1 AND period_end <= $2",
            dates,
        )
        .await?
        .iter()
        .map(|r| r.get::<_, i64>(0) as f64)
        .collect();
    let query = "SELECT followers,observed_at FROM account_history
        WHERE followers IS NOT NULL AND observed_at >= $1 AND observed_at < $2
        ORDER BY observed_at DESC LIMIT 1";
    let follower = db.query_opt(query, dates).await?;
    Ok(Trend {
        reach_days: reaches.len(),
        median_daily_reach: median(reaches),
        followers: follower.as_ref().map(|r| r.get(0)),
        measured_at: follower.map(|r| r.get(1)),
    })
}

fn latest_week() -> NaiveDate {
    // Allow every Sunday post the full observation window before closing the week.
    monday((Utc::now() - Duration::hours(180)).date_naive()) - Days::new(7)
}

async fn observations(
    tx: &tokio_postgres::Transaction<'_>,
    week: NaiveDate,
) -> Result<Vec<Post>, Error> {
    let query = "SELECT * FROM snapshots CROSS JOIN profile
        WHERE published_at >= $1 AND published_at < $2";
    Ok(tx
        .query(
            query,
            &[
                &midnight(week - Days::new(28)),
                &midnight(week + Days::new(7)),
            ],
        )
        .await?
        .into_iter()
        .map(post_row)
        .collect())
}

pub(crate) async fn saves_signal(
    tx: &tokio_postgres::Transaction<'_>,
) -> Result<Option<(String, bool, String)>, Error> {
    let week = latest_week();
    let audit = analyze(
        observations(tx, week).await?,
        week,
        week,
        false,
        Default::default(),
    );
    Ok(audit.groups.into_iter()
        .filter(|g| g.distribution == "organic" && g.dimension == "format")
        .find_map(|g| {
            let (now, before) = (g.current.saves, g.baseline.saves);
            let (a, b) = (now.median?, before.median?);
            if now.sparse || before.sparse || a == b {
                return None;
            }
            let note = format!(
                "Audyt · tydzień od {week} UTC · mediana zapisów na 1000 odbiorców po 7 dniach: {a:.2} (n={}) wobec {b:.2} (n={}) w poprzednich 28 dniach. Tylko publikacje organiczne.",
                now.n, before.n
            );
            Some((g.label?, a > b, note))
        }))
}

pub async fn weekly(
    State(app): State<App>,
    Query(opts): Query<Options>,
) -> Result<Json<Weekly>, Error> {
    let latest = latest_week();
    let demo_week = NaiveDate::from_ymd_opt(2025, 11, 24).unwrap();
    let week = opts
        .week
        .unwrap_or(if opts.sample { demo_week } else { latest });
    if week.year() < 1970 || week > latest || monday(week) != week {
        return Err(Error::Week);
    }
    if opts.sample {
        let account = if week == demo_week {
            [
                Trend {
                    reach_days: 7,
                    median_daily_reach: Some(1830.),
                    followers: Some(1510),
                    measured_at: Some(midnight(week + Days::new(6))),
                },
                Trend {
                    reach_days: 7,
                    median_daily_reach: Some(1620.),
                    followers: Some(1490),
                    measured_at: Some(midnight(week - Days::new(1))),
                },
            ]
        } else {
            Default::default()
        };
        return Ok(Json(analyze(
            data::parse(EXAMPLE)?,
            week,
            latest,
            true,
            account,
        )));
    }
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let rows = observations(&tx, week).await?;
    let account = [
        trend(&tx, week).await?,
        trend(&tx, week - Days::new(7)).await?,
    ];
    tx.commit().await?;
    Ok(Json(analyze(rows, week, latest, false, account)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn week() -> NaiveDate {
        NaiveDate::from_ymd_opt(2025, 11, 24).unwrap()
    }
    fn calculate(rows: Vec<Post>) -> Weekly {
        analyze(rows, week(), week(), true, Default::default())
    }
    #[test]
    fn one_nearest_measurement_with_earlier_tie_break() {
        let mut rows = data::parse(EXAMPLE).unwrap();
        let mut after = rows[0].clone();
        after.observed_at += Duration::hours(12);
        after.saves = Some(1);
        rows[0].observed_at -= Duration::hours(12);
        rows[1].observed_at += Duration::hours(12) + Duration::seconds(1);
        rows[2].observed_at -= Duration::days(4);
        rows.insert(0, after);
        let audit = calculate(rows);
        assert_eq!(audit.unmatched, 2);
        assert_eq!(audit.evidence.len(), 7);
        assert_eq!(audit.evidence[0].saves, Some(92));
    }

    #[test]
    fn medians_use_independent_denominators_and_separate_paid_posts() {
        let mut rows = data::parse(EXAMPLE).unwrap();
        for (i, p) in rows.iter_mut().enumerate() {
            p.format = "image".into();
            p.reach = Some(1000);
            p.saves = Some(i as i64 * 2);
        }
        rows[0].shares = None;
        rows[0].saves = Some(0);
        rows[3].reach = Some(0);
        let report = calculate(rows);
        let group = |kind: &str| {
            report
                .groups
                .iter()
                .find(|g| g.dimension == "format" && g.distribution == kind)
                .unwrap()
        };
        let organic = group("organic");
        assert_eq!(organic.current.saves.median, Some(2.));
        assert_eq!(organic.current.saves.n, 3);
        assert!(!organic.current.saves.sparse);
        assert!(organic.current.shares.sparse);
        assert_eq!(organic.current.follows.n, 2);
        assert_eq!(organic.current.watch_seconds.median, Some(57.04));
        assert_eq!(organic.baseline.saves.n, 3);
        assert_eq!(group("boosted").baseline.ids, ["105"]);
        assert_eq!(group("unknown").baseline.ids, ["102"]);
        for dimension in [
            "format", "audience", "language", "subject", "caption", "hook", "length", "schedule",
        ] {
            let count: usize = report
                .groups
                .iter()
                .filter(|g| g.dimension == dimension)
                .map(|g| g.current.ids.len() + g.baseline.ids.len())
                .sum();
            assert_eq!(count, 9);
        }
    }

    #[test]
    fn legacy_rows_and_optional_labels() {
        let csv = "account_id,media_id,published_at,observed_at,format,title,reach,saves,shares\n42,1,2025-11-24T00:00:00Z,2025-12-01T00:00:00Z,image,Sea,10,1,0";
        let mut rows = data::parse(csv).unwrap();
        assert_eq!(rows[0].boosted, None);
        assert_eq!(rows[0].watch_ms, None);
        rows[0].duration_s = Some(0);
        assert!(data::validate(&rows).is_err());
        rows[0].duration_s = None;
        rows[0].subject = Some(" ".into());
        assert!(data::validate(&rows).is_err());
    }

    #[test]
    fn cohort_boundaries() {
        let mut rows = data::parse(EXAMPLE).unwrap();
        for (p, offset) in rows.iter_mut().zip([-29, -28, -1, 0, 6, 7, 8, 9, 10]) {
            p.published_at = midnight(week()) + Duration::days(offset);
            p.observed_at = p.published_at + Duration::days(7);
        }
        let report = calculate(rows);
        assert_eq!(
            report
                .evidence
                .iter()
                .map(|p| p.media_id.as_str())
                .collect::<Vec<_>>(),
            ["105", "106", "107", "108"]
        );
    }

    #[tokio::test]
    async fn database_snapshots_weekly() {
        if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
            return;
        }
        let mut db = crate::database().unwrap();
        let schema = format!("audit_{}", Utc::now().timestamp_micros());
        db.options(format!("-c search_path={schema}"));
        let app = App {
            db,
            oauth: None,
            meta: None,
            sync: Default::default(),
        };
        let client = app.connect().await.unwrap();
        client
            .batch_execute(&format!("CREATE SCHEMA {schema}"))
            .await
            .unwrap();
        client
            .batch_execute(include_str!("schema.sql"))
            .await
            .unwrap();
        let mut rows = data::parse(EXAMPLE).unwrap();
        for row in &mut rows {
            row.account_id = "42".into()
        }
        app.save(&rows).await.unwrap();
        let mut newer = rows[0].clone();
        newer.observed_at += Duration::days(5);
        newer.saves = Some(500);
        app.save(&[newer]).await.unwrap();
        client.batch_execute("INSERT INTO account_history VALUES ('2025-11-24T00:00:00Z',300),('2025-11-26T14:00:00Z',320),('2025-12-01T00:00:00Z',350);
        INSERT INTO daily_reach VALUES ('2025-11-24T00:00:00Z',400),('2025-11-25T00:00:00Z',200),('2025-11-26T00:00:00Z',300);").await.unwrap();
        let result = weekly(
            State(app.clone()),
            Query(Options {
                week: Some(week()),
                sample: false,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(result.evidence.len(), 9);
        assert_eq!(result.evidence[0].saves, Some(92));
        assert_eq!(result.evidence[1].watch_ms, Some(57040000));
        assert_eq!(result.account[0].followers, Some(320));
        assert_eq!(result.account[1].followers, None);
        assert_eq!(result.account[0].median_daily_reach, Some(250.));
        assert_eq!(result.account[1].median_daily_reach, Some(400.));
        assert!(
            weekly(
                State(app),
                Query(Options {
                    week: Some(week() + Days::new(1)),
                    sample: false
                })
            )
            .await
            .is_err()
        );
        client
            .batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
            .await
            .unwrap();
    }
}
