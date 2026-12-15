use super::*;
use serde_json::Value;
use std::io::{Cursor, Read};

fn variant(channel: &str, token: &str) -> Value {
    json!({"expected":token,"channel":channel,"target":"private-board","title":"Winter light",
        "body":"Sea & sky","credit":"Studio","alt":"Blue boat","slide":2,"focus":25,"destination":"sea"})
}

#[test]
fn pin_from_video_cover_moves_vertically() {
    let cover = image::RgbImage::from_fn(1080, 1920, |_, y| {
        image::Rgb([if y < 200 { 0u8 } else { 255 }; 3])
    });
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode_image(&cover)
        .unwrap();
    let mut v: Variant = serde_json::from_value(variant("pinterest", "approved")).unwrap();
    v.slide = 1;
    for (focus, expected) in [(0, 0), (100, 255)] {
        v.focus = focus;
        let files = std::collections::BTreeMap::from([("cover.jpg".into(), jpeg.clone())]);
        let pin = bundle::build(files, false, &v, None).unwrap();
        let image = image::load_from_memory(&pin.image).unwrap().to_rgb8();
        assert_eq!(image.dimensions(), (1080, 1620));
        assert_eq!(image.get_pixel(540, 100)[0], expected);
    }
}

#[test]
fn rejects_bad_channel_inputs() {
    for patch in [
        json!({"slide":0}),
        json!({"title":"x".repeat(101)}),
        json!({"target":"a@example.invalid"}),
        json!({"focus":101}),
        json!({"credit":""}),
        json!({"title":"<video>"}),
        json!({"channel":"other"}),
        json!({"url":"https://example.org"}),
        json!({"alt":"\n"}),
    ] {
        let mut v = variant("youtube", "approved");
        v.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(!serde_json::from_value::<Variant>(v).is_ok_and(|v| v.valid()));
    }
}

fn file(zip: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Vec<u8> {
    let mut bytes = vec![];
    zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

pub(in crate::archive) async fn export(
    http: &reqwest::Client,
    url: &str,
    db: &tokio_postgres::Client,
    card: &Value,
) -> Value {
    let send = |body: &Value| http.post(url).header("X-Lightdesk", "1").json(body).send();
    let token = card["expected"].as_str().unwrap();
    db.batch_execute("INSERT INTO portfolio_destinations(key,kind,url) VALUES('sea','gallery','https://example.org/sea')").await.unwrap();
    let mut requests = vec![];
    for channel in ["youtube", "tiktok", "pinterest", "newsletter"] {
        let mut v = variant(channel, token);
        if channel == "newsletter" {
            v["body"] = json!("<img src=x> & sky");
            v["alt"] = json!("\"><script>");
        }
        let result = send(&json!({"action":"preview","variant":v}))
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        let m = &result["manifest"];
        assert_eq!(m["channel"], channel);
        assert!(
            m["link"]
                .as_str()
                .unwrap()
                .contains(&format!("utm_source={channel}"))
        );
        let bytes = STANDARD.decode(result["image"].as_str().unwrap()).unwrap();
        assert_eq!(renders::hash(&bytes), m["image"]["sha256"]);
        let w = m["image"]["width"].as_u64().unwrap();
        let h = m["image"]["height"].as_u64().unwrap();
        let (x, y) = match channel {
            "newsletter" => (16, 9),
            "pinterest" => (2, 3),
            _ => (9, 16),
        };
        assert_eq!(w * y, h * x);
        let req = json!({"action":"export","proof":result["proof"],"variant":v,"rights":true,"consent":true,"subscribers":channel=="newsletter"});
        for flag in ["rights", "consent", "subscribers"] {
            let mut denied = req.clone();
            denied[flag] = json!(!denied[flag].as_bool().unwrap());
            assert_eq!(send(&denied).await.unwrap().status(), 422);
        }
        requests.push((req, m.clone()));
    }
    let mut switched = requests[0].0.clone();
    switched["variant"]["channel"] = json!("tiktok");
    assert_eq!(send(&switched).await.unwrap().status(), 409);
    let mut changed = requests[0].0.clone();
    changed["variant"]["target"] = json!("other");
    assert_eq!(send(&changed).await.unwrap().status(), 409);
    for (req, manifest) in &requests {
        let response = send(req).await.unwrap().error_for_status().unwrap();
        assert_eq!(response.headers()["content-type"], "application/zip");
        let mut zip =
            zip::ZipArchive::new(Cursor::new(response.bytes().await.unwrap().to_vec())).unwrap();
        let meta = file(&mut zip, "manifest.json");
        assert_eq!(&serde_json::from_slice::<Value>(&meta).unwrap(), manifest);
        let text = String::from_utf8(meta).unwrap();
        for secret in [
            "private-board",
            "synthetic voice",
            token,
            "secret/",
            "account_id",
        ] {
            assert!(!text.contains(secret))
        }
        assert_eq!(
            renders::hash(&file(&mut zip, "image.jpg")),
            manifest["image"]["sha256"]
        );
        if manifest["video"].is_object() {
            let bytes = file(&mut zip, "video.mp4");
            assert_eq!(renders::hash(&bytes), manifest["video"]["sha256"]);
            assert_eq!(&bytes[4..8], b"ftyp");
        } else {
            assert!(zip.by_name("video.mp4").is_err())
        }
        if manifest["channel"] == "newsletter" {
            let html = String::from_utf8(file(&mut zip, "newsletter.html")).unwrap();
            assert!(html.contains("&lt;img src=x&gt;"));
            assert!(!html.contains("<script>"));
            assert!(html.contains("utm_medium=email"));
        }
    }
    assert_eq!(send(&requests[2].0).await.unwrap().status(), 409);
    assert_eq!(
        db.query_one("SELECT count(*) FROM channel_exports", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        4
    );
    json!({"action":"preview","variant":variant("pinterest",token)})
}

#[tokio::test]
async fn demo_is_a_self_contained_newsletter() {
    let res = example().await.unwrap();
    let bytes = axum::body::to_bytes(res.into_body(), 2_000_000)
        .await
        .unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
    let html = String::from_utf8(file(&mut zip, "newsletter.html")).unwrap();
    assert!(html.contains("fikcyjny przykład"));
    assert!(!html.contains("https:"));
    assert!(zip.by_name("image.jpg").is_ok());
    assert_eq!(zip.len(), 5);
}
