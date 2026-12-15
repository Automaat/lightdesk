use super::super::{editions, renders};
use super::{DateTime, Deserialize, Error, NaiveDate, Scope, Transaction, Utc, Value, json};
use chrono::Days;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Serialize)]
pub(super) struct Metrics {
    start: NaiveDate,
    end: NaiveDate,
    days: usize,
    median: f64,
    followers: Option<i64>,
    measured: Option<NaiveDate>,
}

pub(super) async fn metrics(
    tx: &Transaction<'_>,
    today: NaiveDate,
) -> Result<Option<Metrics>, Error> {
    // Only the Meta sync writes account-level history. Post imports can contain user edits.
    let start = today - Days::new(27);
    let rows = tx
        .query(
            "SELECT DISTINCT ON (day) (period_end AT TIME ZONE 'UTC')::date AS day,reach
        FROM daily_reach WHERE period_end >= ($1::date::timestamp AT TIME ZONE 'UTC')
        AND period_end<=now() ORDER BY day,period_end DESC",
            &[&start],
        )
        .await?;
    let days = rows.len();
    let Some(median) =
        crate::audit::median(rows.iter().map(|r| r.get::<_, i64>(1) as f64).collect())
    else {
        return Ok(None);
    };
    let row = tx
        .query_opt(
            "SELECT followers,observed_at FROM account_history
        WHERE followers IS NOT NULL AND observed_at>=($1::date::timestamp AT TIME ZONE 'UTC')
        AND observed_at<=now() ORDER BY observed_at DESC LIMIT 1",
            &[&start],
        )
        .await?;
    Ok(Some(Metrics {
        start,
        end: today,
        days,
        median,
        followers: row.as_ref().map(|r| r.get(0)),
        measured: row.map(|r| r.get::<_, DateTime<Utc>>(1).date_naive()),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    id: String,
    version: String,
    message: String,
    kit: Option<Kit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kit {
    handle: String,
    images: Vec<Photo>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Photo {
    asset: String,
    trip: String,
    revision: String,
    destination: String,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn document(handle: &str, message: &str, figures: &Metrics, pictures: &str) -> String {
    let today = figures.end;
    let start = figures.start;
    let median = figures.median.to_string().replace('.', ",");
    let days = figures.days;
    let audience = match figures.followers.zip(figures.measured) {
        Some((n, day)) => format!("<div><b>{n}</b>Obserwujący · {day}</div>"),
        None => String::new(),
    };
    let message = escape(message);
    format!(
        r#"<!doctype html><html lang="pl"><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Media kit · @{handle} · {today}</title>
<style>
*{{box-sizing:border-box}}body{{margin:0 auto;padding:5%;max-width:920px;background:#faf9f4;color:#193e34;font:16px/1.5 system-ui;overflow-wrap:anywhere}}
header,section,figure{{display:flex;gap:1em;justify-content:space-between;flex-wrap:wrap}}
header,footer{{font-size:13px}}h1,b{{font:normal clamp(28px,5vw,46px) Georgia,serif;letter-spacing:-.04em}}
b{{display:block;margin-bottom:6px}}section{{padding:18px 0;border-block:1px solid #b9c9bd}}
p{{white-space:pre-wrap;margin:2em 0;max-width:68ch}}figure{{margin:1.75em 0}}
img{{flex:1;min-width:0;max-height:380px;object-fit:contain}}
@media(max-width:520px){{figure{{display:grid}}img{{width:100%}}}}
@media print{{body{{padding:0;font-size:12pt}}section,figure{{break-inside:avoid}}}}
</style><header><span>FOTOGRAFIA · MEDIA KIT</span><time>{today}</time></header>
<h1>@{handle}</h1><p>{message}</p><figure>{pictures}</figure>
<section><div><b>{median}</b>Mediana dziennego zasięgu</div>{audience}</section>
<footer>Instagram Insights · Meta · {start} – {today} UTC<br>Uwzględniono {days} z 28 dni według daty końca pomiaru. Brakujące dni pominięto.</footer></html>"#
    )
}

pub(super) fn example() -> String {
    let end = Utc::now().date_naive();
    let metrics = Metrics {
        start: end - Days::new(27),
        end,
        days: 23,
        median: 1275.0,
        followers: Some(3400),
        measured: Some(end),
    };
    let landscape = r##"<svg viewBox="0 0 640 180" xmlns="http://www.w3.org/2000/svg" width="100%" role="img" aria-label="Przykładowa ilustracja">
    <rect width="640" height="180" fill="#f3cfab"/><circle cx="414" cy="65" r="36" fill="#fff3cd"/>
    <path d="M0 10L230 136H0 M640 25L440 135H640" fill="#8a9991"/>
    <path d="M0 111H640V180H0" fill="#51807a"/>
    <path d="M0 64L176 138H0 M640 70L505 152H640" fill="#244741"/>
    <path d="M319 118L359 118L350 125H327Z M336 73V115H315Z M340 80V115H354Z" fill="#fff3cd"/>
    </svg>"##;
    document(
        "studio_demo",
        "PRZYKŁAD · DANE FIKCYJNE\n\nDzień dobry,\n\nproponuję serię sześciu zdjęć z rejsu dla Przystani Północnej. Pokażę przygotowania załogi, życie na wodzie i powrót do portu.\n\nDo omówienia proponuję niewyłączną licencję na stronę marki na 12 miesięcy.",
        &metrics,
        landscape,
    )
}

pub(super) async fn prepare(
    tx: &Transaction<'_>,
    scope: Scope,
    p: Proposal,
    expected: Option<String>,
) -> Result<Value, Error> {
    if p.message.trim().is_empty()
        || p.message.chars().count() > 2500
        || p.message.chars().any(|c| c.is_control() && c != '\n')
    {
        return Err(Error::Partner);
    }
    let sql = "SELECT id FROM partners WHERE id::text=$1 AND version::text=$2
        AND stage NOT IN ('won','lost') FOR UPDATE";
    let row = tx
        .query_opt(sql, &[&p.id, &p.version])
        .await?
        .ok_or(Error::Kit)?;
    let id: i64 = row.get(0);
    let today = Utc::now().date_naive();
    let mut approvals = vec![];
    let (content, format) = if let Some(kit) = p.kit {
        if !(1..=30).contains(&kit.handle.len())
            || !kit
                .handle
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
            || !(1..=3).contains(&kit.images.len())
        {
            return Err(Error::Kit);
        }
        let metrics = metrics(tx, today).await?.ok_or(Error::Kit)?;
        let cfg = scope.0.ok_or(Error::Kit)?;
        let mut seen = BTreeSet::new();
        let mut pictures = String::new();
        for photo in kit.images {
            let trip = photo.trip.parse::<i64>().map_err(|_| Error::Kit)?;
            let asset = photo.asset.parse::<i64>().map_err(|_| Error::Kit)?;
            if !cfg.trips.contains(&trip) || !seen.insert(photo.revision.clone()) {
                return Err(Error::Kit);
            }
            let sql = "SELECT rights_version,replace(encode(preview,'base64'),chr(10),'')
                FROM edition_sources JOIN edition_masters USING(library,trip,asset,revision)
                WHERE library=$1 AND trip=$2 AND asset=$3 AND revision=$4 AND destination=$5";
            let image = tx
                .query_opt(
                    sql,
                    &[
                        &cfg.library,
                        &trip,
                        &asset,
                        &photo.revision,
                        &photo.destination,
                    ],
                )
                .await?
                .ok_or(Error::Kit)?;
            editions::current(cfg.clone(), trip, asset, &photo.revision).await?;
            approvals.push(json!([
                cfg.library,
                trip,
                asset,
                photo.revision,
                photo.destination,
                image.get::<_, i64>(0)
            ]));
            let bytes: &str = image.get(1);
            pictures.push_str(&format!(
                r#"<img alt="Fotografia {}" src="data:image/jpeg;base64,{bytes}">"#,
                seen.len()
            ));
        }
        (
            document(&kit.handle, &p.message, &metrics, &pictures),
            "html",
        )
    } else {
        (p.message, "txt")
    };
    let fingerprint = renders::hash(
        json!([id, p.version, today, format, content, approvals])
            .to_string()
            .as_bytes(),
    );
    let approved = expected.is_some();
    if let Some(expected) = expected {
        if expected != fingerprint {
            return Err(Error::Kit);
        }
        tx.execute(
            "UPDATE partners SET last_approval=now(),version=version+1 WHERE id=$1",
            &[&id],
        )
        .await?;
    }
    Ok(
        json!({"date":today,"content":content,"format":format,"fingerprint":fingerprint,"approved":approved}),
    )
}
