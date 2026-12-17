use super::*;
use crate::archive::{
    sync,
    tests::{db_fixture, setup_with_digest},
};
use axum::http::{HeaderMap, StatusCode};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const JOB: &str = "timeline-1234567890abcdef12345678";

#[test]
fn original_audio_starts_after_stills_and_keep_preserves_the_mix() {
    use timeline::Audio;
    let mut timeline = Timeline {
        draft: json!({}),
        source: "a".repeat(64),
        version: 1,
    };
    let clips = [
        Clip {
            id: 2,
            frames: 90,
            video: false,
        },
        Clip {
            id: 7,
            frames: 54,
            video: true,
        },
    ];
    let plan = timeline
        .plan(&clips, Audio::Original, Some("Light".into()))
        .unwrap();
    assert_eq!(
        plan["audio"],
        json!([{"asset":7,"at_frame":90,"frames":54,"start_ms":0}])
    );
    timeline.draft["plan"] = plan.clone();
    assert_eq!(timeline.plan(&clips, Audio::Keep, None).unwrap(), plan);
    let silent = timeline
        .plan(&clips, Audio::Silent, Some(String::new()))
        .unwrap();
    assert_eq!(silent["audio"], json!([]));
    assert_eq!(silent["shots"][0]["subtitle"], "");
    assert!(
        timeline
            .plan(&clips, Audio::Keep, Some("ą".repeat(61)))
            .is_err()
    );
}

#[test]
fn jobs_require_exact_ids_and_valid_paths() {
    let cuts = json!([{"slug":JOB,"name":"/private/media"}]);
    assert_eq!(
        progress(&json!({"running":"other"}), &cuts, JOB).unwrap(),
        "ready"
    );
    assert_eq!(
        progress(&json!({"running":JOB}), &json!([]), JOB).unwrap(),
        "rendering"
    );
    assert_eq!(
        progress(&json!({"failed":JOB}), &json!([]), JOB).unwrap(),
        "failed"
    );
    assert_eq!(
        progress(&json!({}), &json!([{"slug":"other"}]), JOB).unwrap(),
        "missing"
    );
    assert!(progress(&json!({}), &cuts, "timeline-../../secret").is_err());
}

#[tokio::test]
async fn disconnected_and_invalid_studio_are_distinct() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let studio = Studio {
        port: listener.local_addr().unwrap().port(),
        projects: vec![],
        cache: PathBuf::new(),
        cinebase: PathBuf::new(),
    };
    let api = Router::new()
        .route(
            "/api/projects/1/timeline/render",
            post(|| async { StatusCode::CONFLICT }),
        )
        .route(
            "/api/direction/runs",
            get(|| async { Json(json!({"busy":true})) }),
        )
        .route("/conflict", post(|| async { StatusCode::CONFLICT }))
        .route(
            "/error",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "/private/error") }),
        )
        .route(
            "/input",
            post(|| async { StatusCode::UNPROCESSABLE_ENTITY }),
        );
    let server = tokio::spawn(axum::serve(listener, api).into_future());
    assert!(matches!(
        studio.render(1, json!({})).await,
        Err(Error::StudioBusy)
    ));
    assert!(matches!(
        studio.request("/conflict", Some(json!({}))).await,
        Err(Error::CutChanged)
    ));
    assert!(matches!(
        studio.request("/input", Some(json!({}))).await,
        Err(Error::CutInput)
    ));
    assert!(matches!(
        studio.request("/error", None).await,
        Err(Error::Studio)
    ));
    server.abort();
    let _ = server.await;
    assert!(matches!(
        studio.request("/error", None).await,
        Err(Error::Studio)
    ));
}

struct Fake {
    timeline: Mutex<Value>,
    renders: AtomicUsize,
    catalog: PathBuf,
}

async fn patch(
    State(fake): State<Arc<Fake>>,
    headers: HeaderMap,
    Json(data): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["x-cinebase"], "1");
    let mut doc = fake.timeline.lock().unwrap();
    assert_eq!(data["source"], doc["source"]);
    assert_eq!(data["version"], doc["version"]);
    let next = doc["version"].as_i64().unwrap() + 1;
    rusqlite::Connection::open(&fake.catalog)
        .unwrap()
        .execute("UPDATE projects SET version=?", [next])
        .unwrap();
    doc["version"] = json!(next);
    doc["draft"]["version"] = json!(next);
    doc["draft"]["source"] = doc["source"].clone();
    for (key, value) in data["change"].as_object().unwrap() {
        doc["draft"][key] = value.clone()
    }
    Json(doc["draft"].clone())
}

fn fake_api(fake: Arc<Fake>) -> Router {
    Router::new().route("/api/projects/1/timeline",get(|State(fake):State<Arc<Fake>>|async move{
        Json(fake.timeline.lock().unwrap().clone())
    }).post(patch))
    .route("/api/v1/projects/1/openings",post(|headers:HeaderMap,Json(data):Json<Value>|async move{
        assert_eq!(headers["x-cinebase"],"1");
        assert_eq!(data["revision"]["version"],4);
        assert_eq!(data["design"]["end"],45);
        Json(json!({"version":1,"fps":30,"frames":180,"fingerprint":"f".repeat(64),"renderer":true,"props":{"path":"secret.jpg"}}))
    }))
    .route("/api/projects/1/timeline/render",post(|State(fake):State<Arc<Fake>>,headers:HeaderMap,Json(data):Json<Value>|async move{
        assert_eq!(headers["x-cinebase"],"1");
        assert_eq!(data["version"],5);
        fake.renders.fetch_add(1,Ordering::SeqCst);
        Json(json!({"id":JOB,"status":"ready"}))
    }))
    .route("/api/direction/runs",get(||async{Json(json!({"running":null,"failed":null}))}))
    .route("/api/cuts",get(||async{Json(json!([{"slug":JOB,"name":"secret.jpg","assets":[1,2]}]))}))
    .with_state(fake)
}

fn cli(path: &std::path::Path, namespace: &str) {
    let plan = json!({"version":2,"fps":30,"schedule":{"frames":180},"edit":{"version":1,"shots":[{"asset":1,"subtitle":"secret caption"},{"asset":2}]},"id":"b".repeat(64),
        "inputs":{"namespace":namespace,"media":{"1":{"kind":"photo"},"2":{"kind":"photo"}}},
        "overlays":[{"kind":"remotion","design":{"composition":"PhotoReveal","shot":0,"start":0,"end":45,"color":"amber"}}]});
    let mut studio = plan.clone();
    studio["studio"] = json!({"project":1,"source":"a".repeat(64),"version":4});
    studio["id"] = json!("c".repeat(64));
    let before = studio.clone();
    studio["studio"]["version"] = json!(5);
    fs::write(
        path,
        format!(
            r#"#!/bin/sh
test "$1" = --db && test "$3" = edit-plan || exit 1
case "$5:$8" in
--cut:*) echo '{plan}' ;;
--project:4) echo '{before}' ;;
--project:5) echo '{studio}' ;;
*) exit 1 ;;
esac
"#
        ),
    )
    .unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[tokio::test]
async fn database_snapshots_reel_cut() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (dir, cfg) = setup_with_digest(&"a".repeat(64));
    rusqlite::Connection::open(&cfg.catalog)
        .unwrap()
        .execute("UPDATE projects SET kind='reel'", [])
        .unwrap();
    let cfg = Arc::new(cfg);
    let (app, db, schema) = db_fixture().await;
    sync(&app, cfg.clone(), 1).await.unwrap();
    db.batch_execute("INSERT INTO content_drafts(day,slot,kind,title,caption,stage) VALUES('2026-01-01','10:00','reel','Test','','draft')").await.unwrap();
    let fake = Arc::new(Fake {
        timeline: Mutex::new(
            json!({"version":3,"source":"a".repeat(64),"namespace":cfg.library,"stale":false,
        "draft":{"version":0,"plan":null,"editor":{"note":"secret"}}}),
        ),
        renders: AtomicUsize::new(0),
        catalog: cfg.catalog.clone(),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cinebase = dir.path().join("cinebase");
    cli(&cinebase, &cfg.library);
    let studio = Arc::new(Studio {
        port: listener.local_addr().unwrap().port(),
        projects: vec![Selection {
            trip: 1,
            project: 1,
            assets: vec![1, 2],
        }],
        cache: dir.path().to_owned(),
        cinebase,
    });
    let server = tokio::spawn(axum::serve(listener, fake_api(fake.clone())).into_future());
    let run = |trip: &str, rev: &str, action: Value| {
        edit(
            State(app.clone()),
            Extension(Some(cfg.clone())),
            Extension(Some(studio.clone())),
            Path(1),
            Json(Request {
                revision: rev.into(),
                trip: trip.into(),
                project: "1".into(),
                action: serde_json::from_value(action).unwrap(),
            }),
        )
    };
    let open = || run("1", "1", json!({"kind":"open"}));
    assert!(matches!(
        run("2", "1", json!({"kind":"open"})).await,
        Err(Error::Archive)
    ));
    assert!(matches!(
        run("1", "0", json!({"kind":"open"})).await,
        Err(Error::ContentChanged)
    ));
    assert!(matches!(open().await, Err(Error::CutChanged)));
    db.batch_execute("UPDATE archive_assets SET rights='allowed'")
        .await
        .unwrap();
    fake.timeline.lock().unwrap()["stale"] = json!(true);
    assert!(matches!(open().await, Err(Error::CutChanged)));
    fake.timeline.lock().unwrap()["stale"] = json!(false);
    let initial = open().await.unwrap().0;
    let save = || {
        run(
            "1",
            "1",
            json!({"kind":"save","binding":initial["binding"],"caption":"secret caption","audio":"keep"}),
        )
    };
    let saved = save().await.unwrap().0;
    assert_eq!(saved["snapshot"], 4);
    let recent = options(
        State(app.clone()),
        Path(1),
        Extension(Some(cfg.clone())),
        Extension(Some(studio.clone())),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(recent["projects"][0]["last"], true);
    assert_eq!(
        fake.timeline.lock().unwrap()["draft"]["plan"]["shots"][0]["subtitle"],
        "secret caption"
    );
    assert!(matches!(save().await, Err(Error::CutChanged)));
    let designed = run(
        "1",
        "1",
        json!({"kind":"template","binding":saved["binding"],"design":"PhotoReveal"}),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(designed["template"], "PhotoReveal");
    let render = || {
        run(
            "1",
            "1",
            json!({"kind":"render","binding":designed["binding"]}),
        )
    };
    let rendered = render().await.unwrap().0;
    assert_eq!(render().await.unwrap().0, rendered);
    assert_eq!(fake.renders.load(Ordering::SeqCst), 1);
    let accept = || {
        run(
            "1",
            "1",
            json!({"kind":"accept","binding":designed["binding"],"id":"c".repeat(64)}),
        )
    };
    let accepted = accept().await.unwrap().0;
    assert_eq!(accepted["variants"][0]["accepted"], true);
    assert_eq!(accepted["variants"][0]["captions"], true);
    assert!(!accepted.to_string().contains("secret"));
    assert_eq!(accept().await.unwrap().0, accepted);
    assert_eq!(open().await.unwrap().0, accepted);
    let row = db
        .query_one(
            "SELECT rendered_id,studio_revision,template FROM reel_cuts",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "b".repeat(64));
    assert_eq!(row.get::<_, i64>(1), 5);
    assert_eq!(row.get::<_, String>(2), "PhotoReveal");
    db.batch_execute("UPDATE archive_assets SET rights='blocked' WHERE asset=1")
        .await
        .unwrap();
    assert!(matches!(open().await, Err(Error::CutChanged)));
    db.batch_execute("BEGIN; DELETE FROM content_drafts")
        .await
        .unwrap();
    assert!(
        db.query("SELECT 1 FROM reel_cuts", &[])
            .await
            .unwrap()
            .is_empty()
    );
    db.batch_execute("ROLLBACK; DELETE FROM archive_sync")
        .await
        .unwrap();
    assert!(
        db.query("SELECT 1 FROM reel_projects", &[])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        db.query("SELECT 1 FROM reel_cuts", &[])
            .await
            .unwrap()
            .is_empty()
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
    server.abort();
}
