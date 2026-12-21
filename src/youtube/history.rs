use super::*;
use chrono::Datelike;
use fetch::{Failure, Source};
use tokio_postgres::Client;

mod fetch;
mod read;
#[cfg(test)]
mod tests;
pub(crate) use fetch::safe_label;
pub(crate) use read::{Args, Response, read};
pub(super) use read::{overview, panel};

// All-letter IDs look like words. Until discovery completes, every candidate
// needs protection, including uploads not yet present in the local catalog.
pub(super) async fn protected_ids<'a>(
    tx: &Transaction<'_>,
    texts: impl Iterator<Item = &'a str>,
) -> Result<Vec<String>, Error> {
    let tokens: std::collections::BTreeSet<_> = texts
        .flat_map(|s| s.as_bytes().windows(11))
        .filter_map(|bytes| std::str::from_utf8(bytes).ok())
        .filter(|s| reports::valid_id(s, 11))
        .collect();
    if tokens.is_empty() {
        return Ok(vec![]);
    }
    let complete = tx
        .query_one(
            "SELECT EXISTS(SELECT FROM youtube_history WHERE scanned_at>now()-interval '28 days'
            AND page_token IS NULL AND gaps=0 AND page_failures=0)",
            &[],
        )
        .await?
        .get::<_, bool>(0);
    if !complete {
        return Ok(tokens.into_iter().map(String::from).collect());
    }
    let tokens: Vec<_> = tokens.into_iter().collect();
    Ok(tx
        .query(
            "SELECT video FROM youtube_uploads WHERE video=ANY($1)",
            &[&tokens],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect())
}

pub(super) async fn worker(app: App, service: Service) {
    loop {
        let _ = tick(&app, &service).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

async fn claim(db: &Client) -> Result<Option<Row>, Error> {
    db.batch_execute("DELETE FROM youtube_observations WHERE observed_at<=now()-interval '28 days';
        DELETE FROM youtube_uploads WHERE seen<=now()-interval '28 days';
        UPDATE youtube_history_jobs SET items=NULL,fetched=NULL,first_returned=NULL,last_returned=NULL,
            first_day=NULL,last_day=NULL,gaps=0,due=least(due,now())
            WHERE fetched<=now()-interval '28 days';
        UPDATE youtube_history SET started=NULL,started_at=NULL WHERE started_at<=now()-interval '28 days';
        UPDATE youtube_history SET page_token=NULL,expected=NULL,pages=0,scanned_at=NULL,
            scan=scan+1,page_updated=now(),page_due=now()
            WHERE page_updated<=now()-interval '28 days';
        INSERT INTO youtube_history(channel) SELECT channel FROM youtube
            WHERE channel IS NOT NULL AND verified>now()-interval '28 days' ON CONFLICT DO NOTHING;").await?;
    Ok(db.query_opt("UPDATE youtube_history h SET next_run=now()+interval '6 minutes'
        FROM youtube y WHERE y.channel=h.channel AND y.verified>now()-interval '28 days'
        AND h.next_run<=now() AND (h.page_due<=now() OR EXISTS(SELECT FROM youtube_history_jobs WHERE due<=now()))
        RETURNING y.channel,y.credential,h.binding,h.page_token,h.page_due<=now() AS scan_due",&[]).await?)
}

pub(super) async fn tick(app: &App, service: &Service) -> Result<(), Error> {
    let mut db = app.connect().await?;
    let Some(row) = claim(&db).await? else {
        return Ok(());
    };
    let binding: &str = row.get("binding");
    let result = match &service.0 {
        Some(g) => tokio::time::timeout(Duration::from_secs(300), batch(&mut db, g, &row))
            .await
            .unwrap_or(Err(Error::Youtube)),
        None => Err(Error::Storage),
    };
    if matches!(result, Err(Error::Revoked)) {
        let tx = db.transaction().await?;
        if tx.execute("DELETE FROM youtube y USING youtube_history h WHERE h.binding=$1 AND h.channel=y.channel AND y.credential=$2",
            &[&binding,&row.get::<_,&[u8]>("credential")]).await?==1{
            tx.batch_execute("INSERT INTO youtube(problem) VALUES ('revoked')").await?;
        }
        tx.commit().await?;
    } else {
        let error = match result {
            Ok(()) => None,
            Err(Error::Busy) => Some("quota"),
            Err(_) => Some("sync"),
        };
        db.execute("UPDATE youtube_history SET problem=$2,failures=CASE WHEN $2::text IS NULL THEN 0 ELSE failures+1 END,
            next_run=now()+CASE WHEN $2='quota' THEN interval '6 hours' WHEN $2 IS NULL THEN interval '2 minutes'
            ELSE interval '5 minutes' * (1<<least(failures,6)) END WHERE binding=$1",&[&binding,&error]).await?;
    }
    result
}

async fn batch(db: &mut Client, g: &Google, row: &Row) -> Result<(), Error> {
    let VerifiedChannel {
        channel,
        access,
        rotated,
    } = verify_channel(g, row).await?;
    let binding: &str = row.get("binding");
    if db
        .execute(
            "UPDATE youtube y SET credential=coalesce($1,y.credential),verified=now(),title=$4
        FROM youtube_history h WHERE h.channel=y.channel AND h.binding=$2 AND y.credential=$3
        AND y.verified>now()-interval '28 days'",
            &[
                &rotated,
                &binding,
                &row.get::<_, &[u8]>("credential"),
                &label(&channel.snippet.title),
            ],
        )
        .await?
        != 1
    {
        return Err(Error::YoutubeChanged);
    }
    let published = channel.snippet.published.ok_or(Error::Youtube)?;
    let start:NaiveDate=db.query_one("UPDATE youtube_history SET started_at=now(),started=($1::timestamptz AT TIME ZONE 'America/Los_Angeles')::date
        WHERE binding=$2 RETURNING started",&[&published,&binding]).await?.get(0);
    let source = Source {
        google: g,
        token: &access,
        channel: &channel.id,
        start,
        end: today(db).await? - chrono::Duration::days(1),
    };
    if source.start <= source.end {
        db.execute("INSERT INTO youtube_history_jobs(channel,section,year)
            SELECT channel,s,NULL FROM youtube_history CROSS JOIN unnest(ARRAY['channel','traffic','devices','countries','operating_systems','subscribed_status']) s WHERE binding=$1
            UNION ALL SELECT channel,s,y FROM youtube_history CROSS JOIN unnest(ARRAY['days','months']) s
            CROSS JOIN generate_series($2::integer,$3::integer) y WHERE binding=$1
            ON CONFLICT DO NOTHING",&[&binding,&start.year(),&source.end.year()]).await?;
    }
    if row.get("scan_due") {
        let playlist = channel.details.ok_or(Error::Youtube)?.playlists.uploads;
        let page = source.page(&playlist, row.get("page_token")).await;
        save_page(db, binding, page).await?;
    }
    // Separate queues keep a large retention backlog from delaying discovery or summaries.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    for group in [
        ["catalog", "videos", "classification"].as_slice(),
        &[
            "days",
            "months",
            "channel",
            "traffic",
            "devices",
            "countries",
            "operating_systems",
            "subscribed_status",
        ],
        &["retention"],
    ] {
        let group = if source.start > source.end {
            if group[0] != "catalog" {
                continue;
            }
            &["catalog"][..]
        } else {
            group
        };
        let budget = match group[0] {
            "catalog" => 3,
            "days" => 16,
            _ => 10,
        };
        for _ in 0..budget {
            if tokio::time::Instant::now() >= deadline
                || !run_job(db, &source, binding, group).await?
            {
                break;
            }
        }
    }
    Ok(())
}

async fn guard(tx: &Transaction<'_>, binding: &str) -> Result<(), Error> {
    if tx
        .query_opt(
            "SELECT channel FROM youtube_history WHERE binding=$1 FOR UPDATE",
            &[&binding],
        )
        .await?
        .is_none()
    {
        return Err(Error::YoutubeChanged);
    }
    Ok(())
}

async fn save_page(
    db: &mut Client,
    binding: &str,
    page: Result<fetch::Page, Failure>,
) -> Result<(), Error> {
    let tx = db.transaction().await?;
    guard(&tx, binding).await?;
    let page = match page {
        Ok(p) => p,
        Err(f) => {
            let restart = matches!(f, Failure::InvalidPage);
            tx.execute(
                "UPDATE youtube_history SET page_failures=page_failures+1,
                page_due=now()+interval '5 minutes' * (1<<least(page_failures,6)),
                page_token=CASE WHEN $1 OR page_failures>=2 THEN NULL ELSE page_token END,
                scan=scan+CASE WHEN $1 OR page_failures>=2 THEN 1 ELSE 0 END
                WHERE binding=$2",
                &[&restart, &binding],
            )
            .await?;
            tx.commit().await?;
            return if matches!(f, Failure::Quota) {
                Err(Error::Busy)
            } else {
                Ok(())
            };
        }
    };
    let ids = page.videos();
    tx.execute("INSERT INTO youtube_uploads(channel,video,scan,ref)
        SELECT DISTINCT channel,v,scan,encode(sha256(convert_to(match_epoch||':'||v,'UTF8')),'hex')
        FROM youtube_history JOIN youtube USING(channel) CROSS JOIN unnest($1::text[]) v WHERE binding=$2
        ON CONFLICT(video) DO UPDATE SET scan=excluded.scan,seen=now()",&[&ids,&binding]).await?;
    tx.execute("INSERT INTO youtube_history_jobs(channel,section,video)
        SELECT channel,s,video FROM youtube_uploads CROSS JOIN unnest(ARRAY['catalog','classification','videos','retention']) s
        WHERE video=ANY($1) ON CONFLICT DO NOTHING",&[&ids]).await?;
    let done = page.next_page_token.is_none();
    let expected = page.page_info.as_ref().map(|info| info.total);
    let gap = done
        && tx
            .query_one(
                "SELECT coalesce($1::integer,CASE WHEN page_token IS NOT NULL THEN expected END)
            <> (SELECT count(*) FROM youtube_uploads u WHERE u.scan=h.scan)
            OR (page_token IS NOT NULL AND expected IS NOT NULL AND $1 IS NOT NULL AND expected<>$1)
            FROM youtube_history h WHERE binding=$2",
                &[&expected, &binding],
            )
            .await?
            .get::<_, Option<bool>>(0)
            .unwrap_or_default();
    if done && !gap {
        // A deletion between pages can skip a live upload even when the totals match.
        tx.batch_execute(
            "DELETE FROM youtube_uploads u USING youtube_history h
            WHERE u.channel=h.channel AND u.scan<h.completed_scan",
        )
        .await?;
    }
    tx.execute("UPDATE youtube_history SET pages=CASE WHEN page_token IS NULL THEN 1 ELSE pages+1 END,
        page_token=$1,expected=CASE WHEN page_token IS NULL THEN $2::integer ELSE coalesce(expected,$2) END,
        page_updated=now(),page_failures=0,
        gaps=CASE WHEN $4 THEN gaps+1 WHEN $3 THEN 0 ELSE gaps END,
        completed_scan=CASE WHEN $3 AND NOT $4 THEN scan ELSE completed_scan END,
        scanned_at=CASE WHEN $3 AND NOT $4 THEN now() ELSE scanned_at END,
        page_due=now()+CASE WHEN $4 THEN least(interval '1 day',interval '1 hour' * (1<<least(gaps,5)))
            WHEN $3 THEN interval '1 day' ELSE interval '0' END,
        scan=scan+CASE WHEN $3 THEN 1 ELSE 0 END WHERE binding=$5",
        &[&page.next_page_token,&expected,&done,&gap,&binding]).await?;
    tx.commit().await?;
    Ok(())
}

async fn run_job(
    db: &mut Client,
    source: &Source<'_>,
    binding: &str,
    group: &[&str],
) -> Result<bool, Error> {
    let rows=db.query("WITH first AS (SELECT j.section,j.failures FROM youtube_history_jobs j JOIN youtube_history h USING(channel)
        WHERE h.binding=$1 AND j.section=ANY($2) AND j.due<=now() ORDER BY j.due,j.id LIMIT 1)
        SELECT id,section,video,year FROM youtube_history_jobs JOIN first USING(section)
        WHERE due<=now() ORDER BY due,id LIMIT (SELECT CASE WHEN failures=0 AND section IN ('catalog','classification','videos') THEN 50 ELSE 1 END FROM first)",
        &[&binding,&group]).await?;
    let Some(first) = rows.first() else {
        return Ok(false);
    };
    let section: &str = first.get("section");
    let videos: Vec<&str> = rows.iter().filter_map(|r| r.get("video")).collect();
    let ids: Vec<i64> = rows.iter().map(|r| r.get("id")).collect();
    let result = source.report(section, &videos, first.get("year")).await;
    let tx = db.transaction().await?;
    guard(&tx, binding).await?;
    match result {
        Err(f) => {
            tx.execute(
                "UPDATE youtube_history_jobs SET failures=failures+1,problem=$2,
                due=now()+interval '5 minutes' * (1<<least(failures,6)) WHERE id=ANY($1)",
                &[&ids, &f.code()],
            )
            .await?;
            tx.commit().await?;
            if matches!(f, Failure::Quota) {
                return Err(Error::Busy);
            }
        }
        Ok(batch) => {
            for (id, data) in ids.iter().zip(batch) {
                tx.execute("UPDATE youtube_history_jobs SET fetched=now(),failures=0,problem=NULL,
                    items=$2,first_day=$3,last_day=$4,first_returned=$5,last_returned=$6,gaps=$7,
                    due=now()+CASE WHEN section='retention' THEN interval '14 days'
                    WHEN section='classification' OR year<$8 THEN interval '7 days' ELSE interval '1 day' END
                    WHERE id=$1",&[id,&data.items,&data.start,&data.end,&data.first,&data.last,&data.gaps,&source.end.year()]).await?;
            }
            if section == "catalog" {
                let refreshed = tx
                    .query(
                        "SELECT video FROM youtube_history_jobs
                    WHERE id=ANY($1) AND cardinality(items)>0",
                        &[&ids],
                    )
                    .await?;
                let videos = refreshed
                    .iter()
                    .map(|r| r.get::<_, &str>(0))
                    .collect::<Vec<_>>();
                matching::renew(&tx, &videos).await?;
                tx.execute(
                    "INSERT INTO youtube_observations(video,observed_at,published_at,views)
                    SELECT j.video,j.fetched,(items[1]::jsonb->>'published_at')::timestamptz,
                           (items[1]::jsonb->>'viewCount')::bigint
                    FROM youtube_history_jobs j JOIN youtube_links l USING(channel,video)
                    WHERE j.id=ANY($1) AND items[1]::jsonb->>'published_at' IS NOT NULL
                    ON CONFLICT DO NOTHING",
                    &[&ids],
                )
                .await?;
            }
            tx.commit().await?;
        }
    }
    Ok(true)
}
