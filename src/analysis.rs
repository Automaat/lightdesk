use crate::{App, Error, Post, audit::median, data, history_in};
use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Datelike, Utc};
use schemars::JsonSchema;

mod history;
pub(crate) use history::{Args, Page, agent_page, label};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    sample: bool,
    year: Option<i32>,
    format: Option<String>,
    dimension: Dimension,
    metric: Metric,
}

#[derive(Default, Deserialize, JsonSchema, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Dimension {
    #[default]
    Format,
    Topic,
    Hook,
    Duration,
    Month,
    Caption,
}

#[derive(Default, Copy, Clone, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "lowercase")]
enum Metric {
    #[default]
    Reach,
    Views,
    Likes,
    Comments,
    Average,
    Skip,
    Saves,
    Shares,
    Follows,
    Rate,
    Watch,
}

impl Metric {
    fn value(self, p: &Post) -> Option<f64> {
        Some(match self {
            Self::Reach => p.reach? as f64,
            Self::Views => p.views? as f64,
            Self::Likes => p.likes? as f64,
            Self::Comments => p.comments? as f64,
            Self::Average => p.avg_watch_ms? as f64 / 1000.,
            Self::Skip => p.skip_pct?,
            Self::Saves => p.saves? as f64,
            Self::Shares => p.shares? as f64,
            Self::Follows => p.follows? as f64,
            Self::Rate => {
                (p.saves? + p.shares?) as f64 * 1000. / p.reach.filter(|v| *v > 0)? as f64
            }
            Self::Watch => p.watch_ms? as f64 / 1000. / p.reach.filter(|v| *v > 0)? as f64,
        })
    }
}

#[derive(Serialize)]
struct Row {
    media_id: String,
    title: String,
    format: String,
    published_at: DateTime<Utc>,
    observed_at: DateTime<Utc>,
    hook: Option<String>,
    duration_s: Option<i64>,
    reach: Option<i64>,
    saves: Option<i64>,
    shares: Option<i64>,
    follows: Option<i64>,
    avg_watch_ms: Option<i64>,
    skip_pct: Option<f64>,
    confirmed_video_ref: Option<String>,
    topic: Option<String>,
    local: Option<String>,
    group: Option<String>,
    value: Option<f64>,
}

#[derive(Serialize, JsonSchema, Clone)]
struct Stats {
    count: usize,
    n: usize,
    positive: usize,
    median: Option<f64>,
    trimmed: Option<f64>,
    sum: Option<f64>,
    top_three: Option<f64>,
}

fn stats(rows: &[&Row], metric: Metric) -> Stats {
    // Best first, with missing measurements at the end.
    let values: Vec<_> = rows.iter().filter_map(|row| row.value).collect();
    let n = values.len();
    let additive = matches!(
        metric,
        Metric::Saves
            | Metric::Shares
            | Metric::Follows
            | Metric::Likes
            | Metric::Comments
            | Metric::Views
    );
    Stats {
        count: rows.len(),
        n,
        positive: values.iter().filter(|v| **v > 0.).count(),
        sum: (additive && n > 0).then(|| values.iter().sum()),
        top_three: (additive && n >= 6).then(|| values[..3].iter().sum()),
        trimmed: (n >= 6).then(|| median(values[3..].to_vec())).flatten(),
        median: median(values),
    }
}

#[derive(Serialize, JsonSchema, Default)]
struct Coverage {
    first_publication: Option<String>,
    last_publication: Option<String>,
    topic: usize,
    hook: usize,
    duration_s: usize,
    avg_watch_ms: usize,
    skip_pct: usize,
}

#[derive(Serialize)]
pub struct Analysis {
    year: Option<i32>,
    years: BTreeSet<i32>,
    summary: Stats,
    coverage: Coverage,
    groups: Vec<(Option<String>, Stats)>,
    rows: Vec<Row>,
    unknown_promotion: usize,
    promoted: usize,
}

fn analyze(
    posts: Vec<Post>,
    mut topics: BTreeMap<String, String>,
    opts: Options,
) -> Result<Analysis, Error> {
    let years: BTreeSet<_> = posts.iter().map(|p| p.published_at.year()).collect();
    let year = opts
        .year
        .or_else(|| years.last().copied())
        .filter(|y| *y != 0);
    if year.is_some_and(|y| !(1970..=9999).contains(&y))
        || opts
            .format
            .as_deref()
            .is_some_and(|f| !matches!(f, "reel" | "image" | "carousel" | "video"))
    {
        return Err(Error::Invalid);
    }
    let mut rows = vec![];
    let mut promoted = 0;
    let mut unknown_promotion = 0;
    for p in posts {
        if year.is_some_and(|y| p.published_at.year() != y)
            || opts.format.as_ref().is_some_and(|f| *f != p.format)
        {
            continue;
        }
        promoted += usize::from(p.boosted == Some(true));
        unknown_promotion += usize::from(p.boosted.is_none());
        let local = topics.remove(&p.media_id);
        let topic = local.clone().or_else(|| p.subject.clone());
        let group = match opts.dimension {
            Dimension::Format => Some(p.format.clone()),
            Dimension::Topic => topic.clone(),
            Dimension::Hook => p.hook.clone(),
            Dimension::Duration => p.duration_s.map(|seconds| {
                match seconds {
                    ..=15 => "1–15 s",
                    16..=30 => "16–30 s",
                    _ => "31+ s",
                }
                .to_owned()
            }),
            Dimension::Month => Some(p.published_at.format("%Y-%m").to_string()),
            Dimension::Caption => p.caption_chars.map(|n| {
                match n {
                    0 => "Bez opisu",
                    1..=100 => "1–100 znaków",
                    101..=300 => "101–300 znaków",
                    _ => "Ponad 300 znaków",
                }
                .to_owned()
            }),
        };
        rows.push(Row {
            value: opts.metric.value(&p),
            media_id: p.media_id,
            format: p.format,
            title: p.title,
            published_at: p.published_at,
            observed_at: p.observed_at,
            hook: p.hook,
            duration_s: p.duration_s,
            reach: p.reach,
            saves: p.saves,
            shares: p.shares,
            follows: p.follows,
            avg_watch_ms: p.avg_watch_ms,
            skip_pct: p.skip_pct,
            confirmed_video_ref: None,
            topic,
            local,
            group,
        });
    }
    rows.sort_by(|a, b| match (opts.metric, a.value, b.value) {
        (Metric::Skip, Some(x), Some(y)) => x.total_cmp(&y),
        _ => b
            .value
            .partial_cmp(&a.value)
            .unwrap_or(std::cmp::Ordering::Equal),
    });
    let mut grouped = BTreeMap::<_, Vec<_>>::new();
    for row in &rows {
        grouped.entry(row.group.clone()).or_default().push(row);
    }
    let groups = grouped
        .into_iter()
        .map(|(k, r)| (k, stats(&r, opts.metric)))
        .collect();
    let summary = stats(&rows.iter().collect::<Vec<_>>(), opts.metric);
    let dates = rows.iter().map(|r| r.published_at);
    let coverage = Coverage {
        first_publication: dates.clone().min().map(|d| d.to_rfc3339()),
        last_publication: dates.max().map(|d| d.to_rfc3339()),
        topic: rows.iter().filter(|r| r.topic.is_some()).count(),
        hook: rows.iter().filter(|r| r.hook.is_some()).count(),
        duration_s: rows.iter().filter(|r| r.duration_s.is_some()).count(),
        avg_watch_ms: rows.iter().filter(|r| r.avg_watch_ms.is_some()).count(),
        skip_pct: rows.iter().filter(|r| r.skip_pct.is_some()).count(),
    };
    Ok(Analysis {
        coverage,
        year,
        years,
        summary,
        groups,
        rows,
        unknown_promotion,
        promoted,
    })
}

pub async fn read(
    State(app): State<App>,
    Query(opts): Query<Options>,
) -> Result<Json<Analysis>, Error> {
    if opts.sample {
        return analyze(data::parse(crate::EXAMPLE)?, BTreeMap::new(), opts).map(Json);
    }
    load(&app, opts, false).await.map(Json)
}

async fn load(app: &App, opts: Options, agent: bool) -> Result<Analysis, Error> {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let posts = history_in(&tx, None).await?;
    let topics = tx
        .query("SELECT media_id,topic FROM post_topics", &[])
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let mut links = crate::youtube::confirmed_videos(&tx, agent).await?;
    tx.commit().await?;
    let mut data = analyze(posts, topics, opts)?;
    for row in &mut data.rows {
        row.confirmed_video_ref = links.remove(&row.media_id);
    }
    Ok(data)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    media_id: String,
    expected: String,
    topic: String,
}

pub async fn save(
    State(app): State<App>,
    Json(edits): Json<Vec<Edit>>,
) -> Result<Json<usize>, Error> {
    let mut seen = BTreeSet::new();
    if !(1..=2000).contains(&edits.len())
        || edits.iter().any(|e| {
            !crate::meta::id(&e.media_id)
                || !seen.insert(&e.media_id)
                || e.topic.trim() != e.topic
                || e.topic.chars().count() > 80
                || e.topic.chars().any(char::is_control)
        })
    {
        return Err(Error::Invalid);
    }
    let _guard = app.guard()?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    if tx
        .query_opt("SELECT one FROM profile FOR UPDATE", &[])
        .await?
        .is_none()
    {
        return Err(Error::TopicChanged);
    }
    let check = tx
        .prepare(
            "SELECT coalesce((SELECT topic FROM post_topics WHERE media_id=$1),'')
        WHERE EXISTS(SELECT 1 FROM snapshots WHERE media_id=$1)",
        )
        .await?;
    let write = tx
        .prepare(
            "INSERT INTO post_topics(media_id,topic) VALUES($1,$2)
        ON CONFLICT(media_id) DO UPDATE SET topic=excluded.topic",
        )
        .await?;
    for edit in &edits {
        let old = tx
            .query_opt(&check, &[&edit.media_id])
            .await?
            .ok_or(Error::TopicChanged)?;
        if old.get::<_, String>(0) != edit.expected {
            return Err(Error::TopicChanged);
        }
        if edit.topic.is_empty() {
            tx.execute(
                "DELETE FROM post_topics WHERE media_id=$1",
                &[&edit.media_id],
            )
            .await?;
        } else {
            tx.execute(&write, &[&edit.media_id, &edit.topic]).await?;
        }
    }
    tx.commit().await?;
    Ok(Json(edits.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::db_fixture;

    #[test]
    fn lower_skips_rank_first_and_average_is_per_initial_play() {
        let mut posts = data::parse(crate::EXAMPLE).unwrap();
        posts.truncate(3);
        posts[0].skip_pct = Some(100.1);
        assert!(data::validate(&posts).is_err());
        posts[0].skip_pct = Some(34.5);
        posts[1].skip_pct = Some(0.);
        posts[1].avg_watch_ms = Some(9250);
        assert_eq!(Metric::Average.value(&posts[1]), Some(9.25));
        let result = analyze(
            posts,
            BTreeMap::new(),
            Options {
                metric: Metric::Skip,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.summary.n, 2);
        assert_eq!(result.summary.median, Some(17.25));
        assert_eq!(result.rows[0].value, Some(0.));
        assert!(result.rows[2].value.is_none());
    }

    #[test]
    fn ranking_preserves_zeros_and_limits_the_outlier_check() {
        let mut posts = data::parse(crate::EXAMPLE).unwrap();
        for (i, p) in posts.iter_mut().enumerate() {
            p.saves = [
                Some(0),
                None,
                Some(12),
                Some(1),
                Some(25),
                Some(2),
                Some(9),
                None,
                None,
            ][i];
            p.format = "reel".into();
        }
        let report = analyze(
            posts,
            BTreeMap::new(),
            Options {
                metric: Metric::Saves,
                ..Default::default()
            },
        )
        .unwrap();
        let s = report.summary;
        assert_eq!((s.count, s.n, s.positive), (9, 6, 5));
        assert_eq!(s.median, Some(5.5));
        assert_eq!(s.trimmed, Some(1.));
        assert_eq!(s.sum, Some(49.));
        assert_eq!(s.top_three, Some(46.));
        assert_eq!(report.rows[0].value, Some(25.));
        assert_eq!(report.rows[6].value, None);
        assert_eq!(report.groups[0].1.trimmed, Some(1.));
    }

    #[test]
    fn newest_year_before_format_filter_and_unknown_rates() {
        let mut posts = data::parse(crate::EXAMPLE).unwrap();
        posts.truncate(2);
        posts[0].published_at -= chrono::Duration::days(366);
        posts[1].reach = Some(0);
        let mut opts = Options {
            format: Some("carousel".into()),
            ..Default::default()
        };
        let recent = analyze(posts.clone(), BTreeMap::new(), opts).unwrap();
        assert_eq!(recent.year, Some(2025));
        assert!(recent.rows.is_empty());
        opts = Options {
            year: Some(0),
            dimension: Dimension::Topic,
            metric: Metric::Rate,
            ..Default::default()
        };
        assert_eq!(Metric::Rate.value(&posts[1]), None);
        assert_eq!(Metric::Watch.value(&posts[1]), None);
        posts[0].shares = None;
        let analysis = analyze(posts, BTreeMap::new(), opts).unwrap();
        assert_eq!(analysis.summary.n, 0);
        assert!(analysis.summary.median.is_none());
        assert_eq!(analysis.groups.len(), 2);
        assert!(analysis.summary.trimmed.is_none());
    }

    #[tokio::test]
    async fn database_snapshots_topic_overrides_are_atomic_and_local() {
        if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
            return;
        }
        let (app, db, schema) = db_fixture().await;
        let mut posts = data::parse(crate::EXAMPLE).unwrap();
        posts.truncate(2);
        for p in &mut posts {
            p.account_id = "101".into();
        }
        app.save(&posts).await.unwrap();
        let edit = |i: usize, expected: &str, topic: &str| Edit {
            media_id: posts[i].media_id.clone(),
            expected: expected.into(),
            topic: topic.into(),
        };
        let state = || State(app.clone());
        let opts = || {
            Query(Options {
                dimension: Dimension::Topic,
                ..Default::default()
            })
        };
        assert_eq!(
            save(state(), Json(vec![edit(0, "", "Sea")]))
                .await
                .unwrap()
                .0,
            1
        );
        assert!(matches!(
            save(
                state(),
                Json(vec![edit(1, "", "Sky"), edit(0, "", "Beach")])
            )
            .await,
            Err(Error::TopicChanged)
        ));
        let mut later = posts[0].clone();
        later.observed_at += chrono::Duration::days(1);
        later.subject = None;
        app.save(&[later]).await.unwrap();
        let report = read(state(), opts()).await.unwrap().0;
        assert_eq!(report.rows.len(), 2);
        assert_eq!(report.rows[0].local, None);
        assert_eq!(report.rows[1].group.as_deref(), Some("Sea"));
        assert_eq!(
            save(state(), Json(vec![edit(0, "Sea", "")]))
                .await
                .unwrap()
                .0,
            1
        );
        assert!(
            read(state(), opts()).await.unwrap().0.rows[1]
                .topic
                .is_none()
        );
        assert_eq!(
            save(state(), Json(vec![edit(0, "", "Sea")]))
                .await
                .unwrap()
                .0,
            1
        );
        db.batch_execute("DELETE FROM profile").await.unwrap();
        assert!(
            db.query("SELECT * FROM post_topics", &[])
                .await
                .unwrap()
                .is_empty()
        );
        db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
            .await
            .unwrap();
    }
}
