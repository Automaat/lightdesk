use super::*;
use axum::response::{IntoResponse, Response};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Action {
    Export {
        expected: String,
    },
    Confirm {
        expected: String,
        receipt: String,
        media: String,
        published: DateTime<Utc>,
    },
    Abandon {
        receipt: String,
    },
}

fn package(
    files: artifacts::Files,
    item: &Approved,
    account: &str,
    approval: &str,
) -> Result<Vec<u8>, Error> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, bytes: &[u8]| {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .map_err(|_| Error::Publication)?;
        zip.write_all(bytes).map_err(|_| Error::Publication)
    };
    let mut manifest = Vec::new();
    for (name, bytes) in files {
        manifest.push(json!({"name":name,"sha256":crate::archive::renders::hash(&bytes)}));
        add(&name, &bytes)?;
    }
    add("post.txt", item.caption().as_bytes())?;
    for (i, text) in item.text.alt.iter().enumerate() {
        add(&format!("alt-{}.txt", i + 1), text.as_bytes())?;
    }
    add("manifest.json",json!({"account":account,"channel":item.channel,"at":item.at,"version":item.creative,"approval":approval,"files":manifest}).to_string().as_bytes())?;
    Ok(zip.finish().map_err(|_| Error::Publication)?.into_inner())
}

pub(super) async fn handle(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
    Json(action): Json<Action>,
) -> Result<Response, Error> {
    let _guard = app.guard()?;
    let cfg = scope.0.ok_or(Error::Archive)?;
    let db = app.connect().await?;
    match action {
        Action::Export { expected } => {
            let (account, item) = approved(&app, cfg.clone(), week, &expected).await?;
            let files = artifacts::collect(&db, &item).await?;
            let format = match item.channel.as_str() {
                "feed" if item.text.alt.len() > 1 => "carousel",
                "feed" => "image",
                "reels" => "reel",
                _ => "story",
            };
            let creative = item.creative.clone();
            let proof = expected.clone();
            let destination = account.clone();
            let bytes =
                tokio::task::spawn_blocking(move || package(files, &item, &destination, &proof))
                    .await
                    .map_err(|_| Error::Publication)??;
            let sql="INSERT INTO manual_posts AS old(library,monday,day,trips,account,approval,format)
                SELECT c.library,c.monday,c.day,c.trips,$2,$3,$4 FROM creative_versions c
                WHERE c.version=$1 AND c.chosen AND NOT EXISTS (
                    SELECT FROM publication_jobs j WHERE j.live AND (j.library,j.monday,j.day)=(c.library,c.monday,c.day)
                    AND phase IN ('queued','processing','sending','uncertain','published'))
                ON CONFLICT(library,monday,day) DO UPDATE SET approval=old.approval
                WHERE old.approval=excluded.approval AND old.media IS NULL";
            if db
                .execute(sql, &[&creative, &account, &expected, &format])
                .await?
                != 1
            {
                return Err(Error::Publication);
            }

            return Ok(channels::download("instagram", bytes));
        }
        Action::Confirm {
            expected,
            receipt,
            media,
            published,
        } => {
            let (account, _) = approved(&app, cfg.clone(), week, &expected).await?;
            if media.is_empty() || media.len() > 64 || !media.bytes().all(|n| n.is_ascii_digit()) {
                return Err(Error::Publication);
            }
            let sql="UPDATE manual_posts m SET media=$1,published_at=$2
                WHERE approval=$3 AND receipt=$4 AND account=$5 AND $2 BETWEEN date_trunc('second',exported_at) AND now()
                AND (media IS NULL OR (media=$1 AND published_at=$2))
                AND (format='story' OR EXISTS(SELECT FROM snapshots s WHERE s.media_id=$1
                    AND s.published_at=$2 AND s.format=m.format AND s.observed_at<=now()))
                AND NOT EXISTS(SELECT FROM manual_posts x WHERE x.media=$1 AND x.approval<>$3)
                AND NOT EXISTS(SELECT FROM publication_jobs j WHERE j.live AND j.media=$1)";
            if db
                .execute(sql, &[&media, &published, &expected, &receipt, &account])
                .await?
                != 1
            {
                return Err(Error::Publication);
            }
        }
        Action::Abandon { receipt } => {
            let allowed: Vec<_> = cfg.trips.iter().copied().collect();
            if db.execute("DELETE FROM manual_posts WHERE library=$1 AND monday=$2 AND receipt=$3
                AND trips <@ $4 AND media IS NULL AND account=(SELECT account_id FROM profile JOIN instagram USING(one) WHERE NOT disabled)",
                &[&cfg.library,&week,&receipt,&allowed]).await?!=1{return Err(Error::PlanChanged)}
        }
    }
    Ok(Json(json!({"saved":true})).into_response())
}
