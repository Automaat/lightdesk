mod monday;
use super::*;
use cinebase_catalog::{Catalog, Moment, Trip, inventory};
use std::process::Command;

#[test]
fn rejects_unreviewed_creatives_and_bad_byte_ranges() {
    assert_eq!(interval("bytes=1-3", 5), Some((1, 3)));
    assert_eq!(interval("bytes=-2", 5), Some((3, 4)));
    for s in [
        "bytes=8-",
        "bytes=0-1,2-3",
        "bytes=-0",
        "bytes=--2147483648",
        "bytes=2-0",
    ] {
        assert_eq!(interval(s, 5), None);
    }
    let mut request = json!({"version":"2","day":0,"kind":"story","audio":{"mode":"silent"},"focus":50,"order":[{"asset":"1","revision":"a"}]});
    let week = "2027-01-04".parse().unwrap();
    let mut plan = json!({"version":"2","approved":true,"cards":[{"slot":{"day":0,"asset":"1","revision":"a"}}],"choices":[
        {"trip":"1","asset":"1","revision":"a","kind":"video","ready":true},
        {"trip":"1","asset":"2","revision":"b","kind":"jpeg","ready":true}]});
    let valid = |p: &Value, v: &Value| {
        Job::new(week, p, serde_json::from_value(v.clone()).unwrap()).is_ok()
    };
    assert!(valid(&plan, &request));
    let mut implicit = request.clone();
    implicit.as_object_mut().unwrap().remove("audio");
    assert!(!valid(&plan, &implicit));
    request["cover"] = json!(1);
    assert!(!valid(&plan, &request));
    request["cover"] = json!(0);
    plan["approved"] = json!(false);
    assert!(!valid(&plan, &request));
    plan["approved"] = json!(true);
    request["kind"] = json!("makingof");
    assert!(!valid(&plan, &request));
    request["order"]
        .as_array_mut()
        .unwrap()
        .push(json!({"asset":"2","revision":"b"}));
    assert!(valid(&plan, &request));
    let key = |v: &Value| {
        Job::new(week, &plan, serde_json::from_value(v.clone()).unwrap())
            .unwrap()
            .key("library")
    };
    let original = key(&request);
    request["cover"] = json!(1);
    assert_ne!(original, key(&request));
    request["cover"] = json!(0);
    request["audio"] = json!({"mode":"music","licensed_sha256":hash(b"track")});
    assert_ne!(original, key(&request));
    plan["choices"][1]["ready"] = json!(false);
    assert!(!valid(&plan, &request));
    for field in ["music", "effect", "path"] {
        let mut v = request.clone();
        v[field] = json!("example");
        assert!(serde_json::from_value::<Request>(v).is_err());
    }
}

fn synthetic(engine: &Engine) -> Config {
    let catalog = engine.cache.join("source.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    for (id, name, color) in [
        (1, "1.jpg", "red"),
        (2, "2.jpg", "blue"),
        (3, "3.mp4", "green"),
    ] {
        let src = engine.cache.join(name);
        let mut cmd = Command::new(engine.tools.join("ffmpeg"));
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c={color}:s=320x240:r=30:d=1"),
        ]);
        if id == 3 {
            cmd.args(["-c:v", "libx264"]);
        } else {
            cmd.args(["-frames:v", "1"]);
        }
        assert!(cmd.arg(&src).status().unwrap().success());
        let entry = format!("{}\0{name}\0", src.metadata().unwrap().len());
        db.import(&format!("s{id}"), &inventory(entry.as_bytes()).unwrap())
            .unwrap();
        db.replace_moments(
            id,
            "test",
            &[Moment {
                start_ms: 0,
                end_ms: 1000,
                preview: std::fs::read(engine.cache.join(if id == 2 { "2.jpg" } else { "1.jpg" }))
                    .unwrap(),
                transcript: String::new(),
                labels: String::new(),
                embedding: vec![1.0],
            }],
        )
        .unwrap();
    }
    db.set_speech(
        3,
        &[cinebase_catalog::Cue {
            start_ms: 0,
            end_ms: 500,
            text: "A synthetic voice".into(),
        }],
    )
    .unwrap();
    let trip = db
        .save_trip(
            &Trip {
                id: 0,
                version: 0,
                name: "Test".into(),
                offset: 0,
                cover: None,
                collections: BTreeSet::from(["s1".into(), "s2".into(), "s3".into()]),
            },
            None,
        )
        .unwrap();
    Config {
        library: db.studio_namespace().unwrap(),
        trips: BTreeSet::from([trip]),
        catalog,
    }
}

#[tokio::test]
async fn database_snapshots_renders() {
    let Some(cinebase) = std::env::var_os("LIGHTDESK_TEST_CINEBASE") else {
        return;
    };
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let engine = Arc::new(Engine {
        cinebase: cinebase.into(),
        cache: dir.path().canonicalize().unwrap(),
        tools: std::env::var_os("LIGHTDESK_TEST_TOOLS").unwrap().into(),
    });
    let cfg = Arc::new(synthetic(&engine));
    let scope = Extension(Some(cfg.clone()));
    let (app, db, schema) = super::super::tests::db_fixture().await;
    super::super::sync(&app, cfg.clone(), 1).await.unwrap();
    db.execute("UPDATE archive_assets SET rights='allowed'", &[])
        .await
        .unwrap();
    let week = "2099-01-05".parse().unwrap();
    let update = |v: Value| {
        planner::update(
            State(app.clone()),
            scope.clone(),
            Path(week),
            Json(serde_json::from_value(v).unwrap()),
        )
    };
    let draft=update(json!({"version":"","change":{"action":"generate","settings":{"count":1,"language":"pl","goals":["print"],"pillars":["Test"]}}})).await.unwrap().0;
    let plan=update(json!({"version":draft["version"],"change":{"action":"approve","fingerprint":draft["fingerprint"]}})).await.unwrap().0;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let song = engine.cache.join("tone.mp3");
    assert!(
        Command::new(engine.tools.join("ffmpeg"))
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=7"
            ])
            .arg(&song)
            .status()
            .unwrap()
            .success()
    );
    let bytes = std::fs::read(song).unwrap();
    let request = |kind: &str, ids: &[&str]| {
        let audio = match kind {
            "still" | "carousel" => Value::Null,
            "reel" => {
                json!({"mode":"music","licensed_sha256":hash(&bytes),"mp3":STANDARD.encode(&bytes)})
            }
            _ => json!({"mode":"silent"}),
        };
        let order: Vec<_> = ids
            .iter()
            .map(|id| {
                let item = plan["choices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|a| a["asset"] == *id)
                    .unwrap();
                json!({"asset":item["asset"],"revision":item["revision"]})
            })
            .collect();
        serde_json::from_value::<Request>(
            json!({"kind":kind,"audio":audio,"day":3,"version":plan["version"],"focus":50,"order":order}),
        )
        .unwrap()
    };
    let run = |spec| {
        create(
            State(app.clone()),
            scope.clone(),
            Path(week),
            Extension(Some(engine.clone())),
            Json(spec),
        )
    };
    let original = engine.cache.join("2.jpg");
    let backup = engine.cache.join("held.jpg");
    std::fs::rename(&original, &backup).unwrap();
    assert!(matches!(
        run(request("carousel", &["2", "1"])).await,
        Err(Error::Render)
    ));
    std::fs::rename(&backup, &original).unwrap();
    for (kind, ids) in [
        ("carousel", vec!["2", "1"]),
        ("makingof", vec!["3", "1"]),
        ("still", vec!["1"]),
        ("story", vec!["1"]),
        ("reel", vec!["1", "3"]),
    ] {
        let v = run(request(kind, &ids)).await.unwrap().0;
        assert_eq!(v["reused"], false);
        let retry = run(request(kind, &ids)).await.unwrap().0;
        assert_eq!(retry["reused"], true);
        assert_eq!(v["version"], retry["version"]);
        let id = v["version"].as_str().unwrap().to_string();
        let mut headers = HeaderMap::new();
        headers.insert("range", "bytes=0-7".parse().unwrap());
        let response = file(
            State(app.clone()),
            scope.clone(),
            Path((week, id.clone(), "preview.mp4".into())),
            headers,
        )
        .await
        .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(
            &axum::body::to_bytes(response.into_body(), 8).await.unwrap()[4..],
            b"ftyp"
        );
        if kind == "reel" || kind == "makingof" {
            let video = db
                .query_one(
                    "SELECT bytes FROM creative_files WHERE version=$1 AND name='final.mp4'",
                    &[&id],
                )
                .await
                .unwrap();
            super::super::publishing::artifacts::probe(&engine.tools, video.get(0)).unwrap();
        }
        let files = db
            .query(
                "SELECT name,bytes FROM creative_files WHERE version=$1 AND name NOT IN ('preview.mp4','final.mp4')",
                &[&id],
            )
            .await
            .unwrap();
        assert_eq!(
            files.len(),
            match kind {
                "carousel" => 4,
                "still" => 2,
                _ => 3,
            }
        );
        for f in files {
            let name: &str = f.get(0);
            let image: &[u8] = f.get(1);
            // FFmpeg writes baseline JPEGs with dimensions in the SOF0 marker.
            let marker = image.windows(2).position(|w| w == [255, 192]).unwrap();
            let height = u16::from_be_bytes(image[marker + 5..marker + 7].try_into().unwrap());
            let width = u16::from_be_bytes(image[marker + 7..marker + 9].try_into().unwrap());
            assert_eq!(width, 1080);
            assert_eq!(
                height,
                if name == "cover.jpg" {
                    1920
                } else if name.starts_with("square-") {
                    1080
                } else {
                    1350
                }
            );
        }
        if kind == "carousel" {
            let _ = select(
                State(app.clone()),
                scope.clone(),
                Path((week, id.clone())),
                Json(Pick {
                    expected: String::new(),
                }),
            )
            .await
            .unwrap();
            let rows = versions(&app, scope.clone(), week).await.unwrap();
            assert_eq!(rows[0]["chosen"], true);
            assert_eq!(rows[0]["request"]["order"][0]["asset"], "2");
            assert!(
                select(
                    State(app.clone()),
                    scope.clone(),
                    Path((week, id)),
                    Json(Pick {
                        expected: String::new()
                    })
                )
                .await
                .is_err()
            );
        }
    }
    check_copy_order(&app, &cfg, week).await;
    let visible = || versions(&app, scope.clone(), week);
    assert_eq!(visible().await.unwrap().len(), 5);
    db.execute(
        "UPDATE archive_assets SET rights='blocked' WHERE asset=2",
        &[],
    )
    .await
    .unwrap();
    assert_eq!(visible().await.unwrap().len(), 4);
    db.execute(
        "UPDATE archive_assets SET revision='new' WHERE asset=1",
        &[],
    )
    .await
    .unwrap();
    assert!(visible().await.unwrap().is_empty());
    let _ = super::super::forget(State(app), scope, Path(1), "FORGET".into())
        .await
        .unwrap();
    assert!(
        db.query("SELECT * FROM post_reviews", &[])
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM creative_files", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    assert!(
        db.query("SELECT * FROM channel_exports", &[])
            .await
            .unwrap()
            .is_empty()
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

async fn check_copy_order(app: &App, cfg: &Config, week: NaiveDate) {
    let router = super::super::routes(
        Some(Config {
            library: cfg.library.clone(),
            catalog: cfg.catalog.clone(),
            trips: cfg.trips.clone(),
        }),
        None,
    )
    .merge(crate::sync::routes())
    .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/api/plan/{week}/copy/3",
        listener.local_addr().unwrap()
    );
    let worker = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let read = || async {
        http.get(format!("{url}?language=pl"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let album = read().await;
    assert_eq!(album["format"], "carousel");
    assert_eq!(album["facts"][0]["asset"], "2");
    assert_eq!(album["facts"][1]["asset"], "1");
    let body = json!({"binding":album["binding"],"approve":true,"expected":"","content":{
        "notes":{"visual":["A","B"],"voice":"","technical":false,"location":false},
        "text":{"hook":"","cta":"","caption":"test","alt":["A","B"]}
    }});
    let save = || {
        http.post(format!("{url}?language=pl"))
            .header("X-Lightdesk", "1")
            .json(&body)
            .send()
    };
    save().await.unwrap().error_for_status().unwrap();
    assert_eq!(read().await["approved"], true);
    let review = url.replace("/copy/3", "/review");
    let db = app.connect().await.unwrap();
    let card = || async {
        let v = http
            .get(&review)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert!(!v.to_string().contains("notes"));
        v["cards"][0].clone()
    };
    let decide = |item: &Value, action: &str, at: Option<&str>| {
        http.post(&review)
            .header("X-Lightdesk", "1")
            .json(&json!({"day":3,"expected":item["expected"],"action":action,"at":at}))
            .send()
    };
    let at = Some("2099-01-08T00:30:00+02:00");
    let missing = card().await;
    assert_eq!(missing["ready"], false);
    assert_eq!(decide(&missing, "approve", at).await.unwrap().status(), 422);
    db.execute("INSERT INTO profile(account_id) VALUES('42')", &[])
        .await
        .unwrap();
    let first = card().await;
    assert_eq!(first["channel"], "feed");
    assert_eq!(first["text"]["alt"], json!(["A", "B"]));
    assert_eq!(first["ready"], true);
    assert_eq!(decide(&missing, "approve", at).await.unwrap().status(), 409);
    for invalid in [
        None,
        Some("2099-01-07T22:30:00Z"),
        Some("2099-01-08T10:01:01Z"),
    ] {
        assert_eq!(
            decide(&first, "approve", invalid).await.unwrap().status(),
            422
        );
    }
    for action in ["defer", "reject", "reset"] {
        decide(&card().await, action, None)
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        assert_eq!(
            card().await["state"],
            if action == "reset" { "pending" } else { action }
        );
    }
    assert_eq!(decide(&first, "approve", at).await.unwrap().status(), 409);
    let approve = || async {
        decide(&card().await, "approve", at)
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let v = card().await;
        assert_eq!(v["at"].as_str(), at);
        assert_eq!(v["state"], "approve");
        v
    };
    let trial = approve().await;
    super::super::publishing::tests::cancel(app, cfg, week, &trial).await;
    db.execute(
        "UPDATE post_reviews SET slot_time='2099-01-08T11:00:00+02:00'",
        &[],
    )
    .await
    .unwrap();
    assert_eq!(card().await["state"], "changed");
    let before = approve().await;
    super::super::publishing::tests::queue(app, cfg, week, &before).await;
    let refused = |c: &Value| {
        http.post(review.replace("/review", "/queue"))
            .json(&json!({"expected":c["expected"]}))
            .send()
    };
    let endpoint = review.split("/api/").next().unwrap();
    http.post(format!("{endpoint}/api/instagram/disconnect"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(refused(&before).await.unwrap().status(), 409);
    assert_eq!(card().await["ready"], false);
    assert_eq!(
        db.query_one(
            "SELECT phase FROM publication_jobs ORDER BY id DESC LIMIT 1",
            &[]
        )
        .await
        .unwrap()
        .get::<_, &str>(0),
        "cancelled"
    );
    db.execute("UPDATE instagram SET disabled=false", &[])
        .await
        .unwrap();
    assert_eq!(refused(&before).await.unwrap().status(), 409);
    let account_a = approve().await;
    let job = super::super::publishing::tests::queue(app, cfg, week, &account_a).await;
    db.execute("UPDATE profile SET account_id='43'", &[])
        .await
        .unwrap();
    assert_eq!(card().await["state"], "changed");
    assert_eq!(refused(&account_a).await.unwrap().status(), 409);
    super::super::publishing::tests::simulate(
        app,
        Arc::new(cfg.clone()),
        "2099-01-07T22:30:01Z".parse().unwrap(),
    )
    .await;
    assert_eq!(
        db.query_one(
            "SELECT phase FROM publication_jobs WHERE id::text=$1",
            &[&job]
        )
        .await
        .unwrap()
        .get::<_, &str>(0),
        "blocked"
    );
    let saved = approve().await;
    assert_eq!(saved["intact"], true);
    super::super::agent::tests::check_prepared(app, cfg, week, saved["creative"].as_str().unwrap())
        .await;
    let channel_url = review.replace("/review", "/channels");
    let previous =
        super::super::publishing::channels::tests::export(&http, &channel_url, &db, &saved).await;
    super::super::publishing::tests::dry_run(app, cfg, week, &saved).await;
    let mut edited = body.clone();
    edited["expected"] = read().await["version"].clone();
    edited["content"]["text"]["caption"] = json!("new caption");
    http.post(format!("{url}?language=pl"))
        .header("X-Lightdesk", "1")
        .json(&edited)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(card().await["state"], "changed");
    assert_eq!(decide(&saved, "approve", at).await.unwrap().status(), 409);
    assert_eq!(
        http.post(&channel_url)
            .header("X-Lightdesk", "1")
            .json(&previous)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    let chosen = approve().await;
    super::super::publishing::tests::queue(app, cfg, week, &chosen).await;
    let config = Config {
        library: cfg.library.clone(),
        catalog: cfg.catalog.clone(),
        trips: cfg.trips.clone(),
    };
    let scope = Extension(Some(Arc::new(config)));
    let rows = versions(app, scope.clone(), week).await.unwrap();
    let movie = rows
        .iter()
        .find(|r| r["request"]["kind"] == "makingof")
        .unwrap();
    let _ = select(
        State(app.clone()),
        scope,
        Path((week, movie["version"].as_str().unwrap().to_string())),
        Json(Pick {
            expected: album["creative"].as_str().unwrap().into(),
        }),
    )
    .await
    .unwrap();
    let swapped = card().await;
    assert_eq!(swapped["state"], "changed");
    super::super::publishing::tests::stale(app, cfg).await;
    assert_eq!(swapped["channel"], "reels");
    assert_eq!(decide(&swapped, "approve", at).await.unwrap().status(), 422);
    let next = read().await;
    assert_eq!(next["approved"], false);
    assert_eq!(next["content"], Value::Null);
    assert_eq!(save().await.unwrap().status(), 409);
    assert!(!next.to_string().contains("synthetic voice"));
    let cues = http
        .post(format!("{url}/speech?language=pl"))
        .header("X-Lightdesk", "1")
        .json(&json!({"binding":next["binding"],"asset":"3"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(cues["cues"][0]["text"], "A synthetic voice");
    assert_eq!(swapped["audio"], "silent");
    assert_eq!(swapped["cover"], 1);
    assert_eq!(swapped["intact"], true);
    db.execute(
        "UPDATE creative_files SET bytes='broken' WHERE version=$1 AND name='final.mp4'",
        &[&movie["version"].as_str().unwrap()],
    )
    .await
    .unwrap();
    let stale = card().await;
    assert_eq!(stale["intact"], false);
    assert_eq!(stale["ready"], false);
    worker.abort();
}
