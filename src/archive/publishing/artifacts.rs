use super::{Approved, Error, Value};
use crate::archive::renders;
use std::{collections::BTreeMap, io::Write, process::Command};

pub(super) type Files = Vec<(String, Vec<u8>)>;

pub(super) async fn verified(
    db: &tokio_postgres::Client,
    item: &Approved,
) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    let sql =
        "SELECT v.job,f.name,f.bytes FROM creative_versions v JOIN creative_files f USING(version)
        WHERE v.version=$1 AND v.chosen";
    let rows = db.query(sql, &[&item.creative]).await?;
    let key = rows.first().ok_or(Error::PlanChanged)?.get::<_, String>(0);
    let files = rows
        .into_iter()
        .map(|r| (r.get::<_, String>(1), r.get::<_, Vec<u8>>(2)))
        .collect::<BTreeMap<_, _>>();
    let version = item.creative.clone();
    tokio::task::spawn_blocking(move || {
        if renders::version_id(&key, &files) != version {
            return Err(Error::PlanChanged);
        }
        Ok(files)
    })
    .await
    .map_err(|_| Error::Publication)?
}

pub(super) async fn collect(db: &tokio_postgres::Client, item: &Approved) -> Result<Files, Error> {
    let caption = item.caption();
    if caption.chars().count() > 2200
        || caption.matches('#').count() > 30
        || caption.matches('@').count() > 20
    {
        return Err(Error::Publication);
    }
    let names = match item.channel.as_str() {
        "feed" => (1..=item.text.alt.len())
            .map(|i| format!("portrait-{i}.jpg"))
            .collect::<Vec<_>>(),
        "reels" => vec!["preview.mp4".into(), "cover.jpg".into()],
        "stories" => vec!["preview.mp4".into()],
        _ => return Err(Error::Publication),
    };
    let mut files = verified(db, item).await?;
    tokio::task::spawn_blocking(move || {
        let mut selected = vec![];
        for name in names {
            let bytes = files.remove(&name).ok_or(Error::Publication)?;
            if name.ends_with(".mp4") {
                if bytes.len() > 100_000_000 || bytes.get(4..8) != Some(b"ftyp") {
                    return Err(Error::Publication);
                }
                video(&bytes)?;
            } else if bytes.len() > 8_000_000
                || !bytes.starts_with(&[255, 216])
                || !bytes.ends_with(&[255, 217])
            {
                return Err(Error::Publication);
            }
            selected.push((name, bytes));
        }
        Ok(selected)
    })
    .await
    .map_err(|_| Error::Publication)?
}

fn video(bytes: &[u8]) -> Result<(), Error> {
    let engine = renders::Engine::load()
        .ok()
        .flatten()
        .ok_or(Error::Render)?;
    probe(&engine.tools, bytes)
}

pub(in crate::archive) fn probe(tools: &std::path::Path, bytes: &[u8]) -> Result<(), Error> {
    // Reject older previews with edit lists or metadata following the media.
    let header = bytes
        .windows(4)
        .position(|w| w == b"mdat")
        .ok_or(Error::Publication)?;
    let tags = &bytes[..header];
    if !tags.windows(4).any(|w| w == b"moov") || tags.windows(4).any(|w| w == b"elst") {
        return Err(Error::Publication);
    }
    let mut file = tempfile::NamedTempFile::new().map_err(|_| Error::Render)?;
    file.write_all(bytes).map_err(|_| Error::Render)?;
    let out = Command::new(tools.join("ffprobe"))
        .env_clear()
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(file.path())
        .output()
        .map_err(|_| Error::Render)?;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| Error::Publication)?;
    if !out.status.success() || !supported(&v) {
        return Err(Error::Publication);
    }
    Ok(())
}

fn supported(v: &Value) -> bool {
    let s = &v["streams"][0];
    let number = |key: &str| {
        v["format"][key]
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or_default()
    };
    let fps = s["avg_frame_rate"]
        .as_str()
        .and_then(|r| r.split_once('/'))
        .and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))
        .unwrap_or_default();
    v["streams"]
        .as_array()
        .is_some_and(|streams| match streams.as_slice() {
            [_] => true,
            [_, audio] => {
                audio["codec_name"] == "aac"
                    && audio["codec_type"] == "audio"
                    && matches!(audio["channels"].as_u64(), Some(1 | 2))
                    && audio["sample_rate"]
                        .as_str()
                        .and_then(|s| s.parse::<u32>().ok())
                        .is_some_and(|n| n <= 48000)
            }
            _ => false,
        })
        && s["codec_type"] == "video"
        && s["codec_name"] == "h264"
        && s["pix_fmt"] == "yuv420p"
        && s["width"]
            .as_u64()
            .is_some_and(|w| w > 0 && w <= 1080 && s["height"] == w * 16 / 9)
        && (23.0..=60.0).contains(&fps)
        && (3.0..=60.0).contains(&number("duration"))
        && (1.0..=25_000_000.0).contains(&number("bit_rate"))
}

#[test]
fn rejects_short_or_unsupported_video() {
    let mut v = serde_json::json!({"streams":[{"codec_type":"video","codec_name":"h264","pix_fmt":"yuv420p","width":1080,"height":1920,"avg_frame_rate":"30/1"}],"format":{"duration":"3.0","bit_rate":"3000000"}});
    assert!(supported(&v));
    v["format"]["duration"] = "2.99".into();
    assert!(!supported(&v));
    v["format"]["duration"] = "10".into();
    v["streams"][0]["pix_fmt"] = "yuv444p".into();
    assert!(!supported(&v));
}
