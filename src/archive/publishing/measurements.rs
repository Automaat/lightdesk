use super::*;
use chrono::Duration;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
pub(crate) struct ResultRow {
    day: i16,
    platform: &'static str,
    published_at: String,
    windows: Vec<Window>,
}

#[derive(Serialize, JsonSchema)]
struct Window {
    hours: i64,
    due: String,
    status: &'static str,
    observed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instagram: Option<Instagram>,
    #[serde(skip_serializing_if = "Option::is_none")]
    youtube: Option<Youtube>,
}

#[derive(Serialize, JsonSchema)]
struct Instagram {
    reach: Option<i64>,
    saves: Option<i64>,
    shares: Option<i64>,
}
#[derive(Serialize, JsonSchema)]
struct Youtube {
    views: Option<i64>,
}

fn windows(
    published: DateTime<Utc>,
    now: DateTime<Utc>,
    rows: &[tokio_postgres::Row],
    youtube: bool,
) -> Vec<Window> {
    // Disjoint intervals keep a late sample from filling multiple checkpoints.
    [24, 168, 672]
        .into_iter()
        .zip([Some(168), Some(672), None])
        .map(|(hours, next)| {
            let due = published + Duration::hours(hours);
            let sample = rows.iter().find(|r| {
                let at = r.get::<_, DateTime<Utc>>(0);
                at >= due
                    && at <= now
                    && next.is_none_or(|end| at < published + Duration::hours(end))
            });
            let at = sample.map(|r| r.get::<_, DateTime<Utc>>(0));
            let status = match at {
                None if due > now => "pending",
                None => "missing",
                Some(t) if t > due + Duration::hours(12) => "late",
                Some(_) => "observed",
            };
            Window {
                hours,
                due: due.to_rfc3339(),
                status,
                observed_at: at.map(|t| t.to_rfc3339()),
                instagram: sample.filter(|_| !youtube).map(|r| Instagram {
                    reach: r.get(1),
                    saves: r.get(2),
                    shares: r.get(3),
                }),
                youtube: sample
                    .filter(|_| youtube)
                    .map(|r| Youtube { views: r.get(1) }),
            }
        })
        .collect()
}

pub(crate) async fn read(
    app: &App,
    cfg: &Config,
    week: NaiveDate,
    agent: bool,
) -> Result<Vec<ResultRow>, Error> {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let trips: Vec<_> = cfg.trips.iter().copied().collect();
    let mut results = Vec::new();
    let now = Utc::now();
    for post in tx
        .query(
            "SELECT day,media,published_at FROM confirmed_posts
        WHERE library=$1 AND monday=$2 AND trips <@ $3 ORDER BY day",
            &[&cfg.library, &week, &trips],
        )
        .await?
    {
        let day = post.get(0);
        let media = post.get::<_, &str>(1);
        let published: DateTime<Utc> = post.get(2);
        let rows = tx
            .query(
                "SELECT observed_at,reach,saves,shares FROM snapshots WHERE media_id=$1
            AND published_at=$2 AND num_nonnulls(reach,saves,shares)>0 ORDER BY observed_at",
                &[&media, &published],
            )
            .await?;
        results.push(ResultRow {
            day,
            platform: "instagram",
            published_at: published.to_rfc3339(),
            windows: windows(published, now, &rows, false),
        });
        let rows=tx.query("WITH current AS (
            SELECT l.video,j.fetched,(items[1]::jsonb->>'published_at')::timestamptz AS published,
                (items[1]::jsonb->>'viewCount')::bigint AS views
            FROM youtube_links l JOIN youtube y USING(channel)
            JOIN youtube_history_jobs j USING(channel,video)
            JOIN youtube_uploads u USING(channel,video)
            WHERE l.media_id=$1 AND (NOT $2 OR y.agents) AND j.section='catalog'
            AND least(y.verified,l.verified,u.seen)>now()-interval '28 days'
            AND j.fetched>now()-interval '28 days' AND j.fetched<=now())
            SELECT o.observed_at,o.views,c.published FROM current c JOIN youtube_observations o USING(video)
            WHERE o.observed_at>now()-interval '28 days' AND o.observed_at<=now() AND o.published_at=c.published AND c.published<=now()
            UNION SELECT fetched,views,published FROM current WHERE published<=now() ORDER BY 1",&[&media,&agent]).await?;
        if let Some(first) = rows.first() {
            let published: DateTime<Utc> = first.get(2);
            let rows = rows
                .into_iter()
                .filter(|r| r.get::<_, Option<i64>>(1).is_some())
                .collect::<Vec<_>>();
            results.push(ResultRow {
                day,
                platform: "youtube",
                published_at: published.to_rfc3339(),
                windows: windows(published, now, &rows, true),
            });
        }
    }
    tx.commit().await?;
    Ok(results)
}

pub(super) async fn list(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
) -> Reply {
    let cfg = scope.0.ok_or(Error::Archive)?;
    let results = read(&app, &cfg, week, false).await?;
    let db = app.connect().await?;
    let trips: Vec<_> = cfg.trips.iter().copied().collect();
    let pending=db.query("SELECT m.day,m.receipt,m.approval,m.format,m.exported_at FROM manual_posts m
        JOIN profile p ON p.account_id=m.account JOIN instagram i ON i.one=p.one
        WHERE NOT i.disabled AND m.library=$1 AND m.monday=$2 AND m.trips <@ $3 AND m.media IS NULL",
        &[&cfg.library,&week,&trips]).await?;
    let mut exports = Vec::new();
    for row in pending {
        let format = row.get::<_, &str>(3);
        let start = row.get::<_, DateTime<Utc>>(4);
        let options = db
            .query(
                "SELECT DISTINCT media_id,published_at FROM snapshots WHERE format=$1
            AND published_at>=date_trunc('second',$2::timestamptz) AND observed_at<=now()
            AND NOT EXISTS(SELECT FROM manual_posts WHERE media=media_id)
            AND NOT EXISTS(SELECT FROM publication_jobs WHERE live AND media=media_id)
            ORDER BY published_at DESC LIMIT 100",
                &[&format, &start],
            )
            .await?;
        let choices = options
            .iter()
            .map(|r| json!({"media":r.get::<_,&str>(0),"published":r.get::<_,DateTime<Utc>>(1)}))
            .collect::<Vec<_>>();
        exports.push(json!({"day":row.get::<_,i16>(0),"receipt":row.get::<_,&str>(1),"expected":row.get::<_,&str>(2),"format":format,"choices":choices}));
    }
    Ok(Json(json!({"results":results,"exports":exports})))
}
