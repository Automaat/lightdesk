use super::{App, Error, Json, Reply, State, json, meta};
use axum::{
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use image::{
    DynamicImage, ImageDecoder,
    codecs::jpeg::{JpegDecoder, JpegEncoder},
};
use reqwest::{Client, Url};
use std::io::Cursor;
use tokio::task::JoinSet;

pub(super) async fn preview(bytes: Vec<u8>) -> Option<Vec<u8>> {
    tokio::task::spawn_blocking(move || {
        let mut decoder = JpegDecoder::new(Cursor::new(bytes)).ok()?;
        let (w, h) = decoder.dimensions();
        if w.min(h) == 0 || u64::from(w) * u64::from(h) > 16_000_000 {
            return None;
        }
        let orientation = decoder.orientation().ok()?;
        let mut photo = DynamicImage::from_decoder(decoder).ok()?;
        photo.apply_orientation(orientation);
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 84)
            .encode_image(&photo.thumbnail(540, 720))
            .ok()?;
        Some(out)
    })
    .await
    .ok()
    .flatten()
}

fn cdn(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.domain().is_some_and(|host| {
            host.ends_with(".cdninstagram.com") || host.ends_with(".fbcdn.net")
        }))
    .then_some(url)
}

async fn download(client: Client, url: Url) -> Option<Vec<u8>> {
    let mut res = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 6 * 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    preview(bytes).await
}

pub(super) async fn refresh(State(app): State<App>) -> Reply {
    let _guard = app.guard()?;
    let mut source = app.publisher().await?;
    let mut db = app.connect().await?;
    let account: String = db
        .query_opt("SELECT account_id FROM profile", &[])
        .await?
        .ok_or(Error::Account)?
        .get(0);
    if account != source.account {
        return Err(Error::Account);
    }
    source.identity().await?;
    let page = source.recent_covers().await?;
    let media = page["data"].as_array().ok_or(Error::Meta)?;
    // Signed CDN locations and the Graph bearer never share a client.
    let client = meta::client().map_err(|_| Error::Temporary)?;
    let mut images = vec![];
    for group in media[..media.len().min(18)].chunks(4) {
        let mut jobs = JoinSet::new();
        for row in group {
            let Some(id) = row["id"]
                .as_str()
                .filter(|id| meta::id(id))
                .map(str::to_owned)
            else {
                continue;
            };
            let field = if row["media_type"] == "VIDEO" {
                "thumbnail_url"
            } else {
                "media_url"
            };
            if let Some(url) = row[field].as_str().and_then(cdn) {
                let client = client.clone();
                jobs.spawn(async move { (id, download(client, url).await) });
            }
        }
        while let Some(job) = jobs.join_next().await {
            if let Ok((id, Some(photo))) = job {
                images.push((id, photo))
            }
        }
    }
    let tx = db.transaction().await?;
    let mut updated = 0;
    for (id, photo) in &images {
        updated += tx
            .execute(
                "INSERT INTO content_covers(media_id,preview)
            SELECT $1,$2 WHERE EXISTS(SELECT 1 FROM snapshots WHERE media_id=$1)
            ON CONFLICT(media_id) DO UPDATE SET preview=excluded.preview,fetched=now()",
                &[id, photo],
            )
            .await?;
    }
    if updated == 0 && !media.is_empty() {
        return Err(Error::Temporary);
    }
    tx.execute(
        "DELETE FROM content_covers WHERE media_id NOT IN
        (SELECT media_id FROM content_covers ORDER BY fetched DESC,media_id LIMIT 36)",
        &[],
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"updated":updated,"requested":media.len().min(18)}),
    ))
}

pub(super) async fn read(
    State(app): State<App>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<Response, Error> {
    let sql = match kind.as_str() {
        "post" => "SELECT preview FROM content_covers WHERE media_id=$1",
        "draft" => "SELECT cover FROM content_drafts WHERE id::text=$1 AND cover IS NOT NULL",
        _ => return Ok(StatusCode::NOT_FOUND.into_response()),
    };
    let Some(row) = app.connect().await?.query_opt(sql, &[&id]).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    Ok(([("content-type", "image/jpeg")], row.get::<_, Vec<u8>>(0)).into_response())
}

#[test]
fn accepts_only_https_meta_subdomains() {
    assert!(cdn("https://scontent.cdninstagram.com/a.jpg?sig=x").is_some());
    for bad in [
        "http://a.fbcdn.net/",
        "https://fbcdn.net.invalid/",
        "https://127.0.0.1/",
        "https://evilcdninstagram.com/",
        "https://a.fbcdn.net:8443/",
        "https://a@b.fbcdn.net/",
    ] {
        assert!(cdn(bad).is_none());
    }
}
