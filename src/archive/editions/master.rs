use super::{App, Error, Json, Path, Reply, Scope, State, authorized, current, json};
use axum::{
    body::{Bytes, to_bytes},
    extract::Request,
};
use image::{
    DynamicImage, ImageDecoder,
    codecs::jpeg::{JpegDecoder, JpegEncoder},
};
use std::io::Cursor;
use tokio::sync::Mutex;

static VERIFY: Mutex<()> = Mutex::const_new(());

fn inspect(bytes: Bytes, revision: &str) -> Result<(i32, i32, Vec<u8>), Error> {
    if !bytes.starts_with(&[255, 216])
        || !bytes.ends_with(&[255, 217])
        || super::super::renders::hash(&bytes) != revision
    {
        return Err(Error::Master);
    }
    let mut decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(|_| Error::Master)?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > 100_000_000 || w.min(h) == 0 {
        return Err(Error::Master);
    }
    let orientation = decoder.orientation().map_err(|_| Error::Master)?;
    let mut photo = DynamicImage::from_decoder(decoder).map_err(|_| Error::Master)?;
    photo.apply_orientation(orientation);
    let mut preview = Vec::new();
    JpegEncoder::new_with_quality(&mut preview, 85)
        .encode_image(&photo.thumbnail(800, 800))
        .map_err(|_| Error::Master)?;
    Ok((photo.width() as i32, photo.height() as i32, preview))
}

pub(super) async fn upload(
    State(app): State<App>,
    scope: Scope,
    Path((trip, asset, revision)): Path<(i64, i64, String)>,
    request: Request,
) -> Reply {
    let cfg = authorized(scope, trip)?;
    let _slot = VERIFY.try_lock().map_err(|_| Error::Busy)?;
    let eligible = "SELECT 1 FROM edition_sources WHERE library=$1 AND trip=$2 AND asset=$3 AND revision=$4 LIMIT 1";
    if app
        .connect()
        .await?
        .query_opt(eligible, &[&cfg.library, &trip, &asset, &revision])
        .await?
        .is_none()
    {
        return Err(Error::EditionChanged);
    }
    let bytes = to_bytes(request.into_body(), 128 * 1024 * 1024)
        .await
        .map_err(|_| Error::Master)?;
    let expected = revision.clone();
    let (width, height, preview) = tokio::task::spawn_blocking(move || inspect(bytes, &expected))
        .await
        .map_err(|_| Error::Master)??;
    let _guard = app.guard()?;
    current(cfg.clone(), trip, asset, &revision).await?;
    let count=app.connect().await?.execute(
        "INSERT INTO edition_masters(library,trip,asset,revision,width_px,height_px,preview)
         SELECT $1,$2,$3,$4,$5,$6,$7 WHERE EXISTS (SELECT 1 FROM edition_sources
             WHERE library=$1 AND trip=$2 AND asset=$3 AND revision=$4)
         ON CONFLICT(library,trip,asset,revision) DO UPDATE SET preview=excluded.preview
         WHERE edition_masters.width_px=excluded.width_px AND edition_masters.height_px=excluded.height_px",
        &[&cfg.library,&trip,&asset,&revision,&width,&height,&preview]).await?;
    if count != 1 {
        return Err(Error::EditionChanged);
    }
    Ok(Json(json!({"width":width,"height":height})))
}

pub(super) async fn preview(
    State(app): State<App>,
    scope: Scope,
    Path((trip, asset, revision)): Path<(i64, i64, String)>,
) -> Result<impl axum::response::IntoResponse, Error> {
    let cfg = authorized(scope, trip)?;
    let row=app.connect().await?.query_opt("SELECT preview FROM edition_masters JOIN edition_sources USING(library,trip,asset,revision)
        WHERE library=$1 AND trip=$2 AND asset=$3 AND revision=$4 LIMIT 1",
        &[&cfg.library,&trip,&asset,&revision]).await?.ok_or(Error::EditionChanged)?;
    Ok(([("content-type", "image/jpeg")], row.get::<_, Vec<u8>>(0)))
}
