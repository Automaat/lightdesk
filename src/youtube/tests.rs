use super::*;
mod historical;
use axum::{
    Form,
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Url};
use ring::digest::{SHA256, digest};
use std::{
    collections::HashMap,
    fs,
    os::unix::fs::PermissionsExt,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const CHANNEL: &str = "UCabcdefghijklmnopqrstuv";
const SHORT: &str = "Short_12345";
const FILM: &str = "Film__12345";
type Params = HashMap<String, String>;
const SINGLE: usize = 7;
const NO_TYPE: usize = 8;
const UNKNOWN_TYPE: usize = 9;
const AMBIGUOUS: usize = 10;
const TYPE_ERROR: usize = 11;
const EMPTY_RETENTION: usize = 12;

fn selection(mode: usize) -> String {
    if mode == SINGLE {
        SHORT.into()
    } else {
        format!("{FILM},{SHORT}")
    }
}

fn client_file() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("youtube-client.json");
    fs::write(&path,json!({"installed":{"client_id":"test.apps.googleusercontent.com","client_secret":"synthetic-private","auth_uri":"https://unused.invalid","token_uri":"https://unused.invalid","redirect_uris":["http://localhost"]}}).to_string()).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    dir
}

#[test]
fn desktop_permissions_and_periods() {
    let dir = client_file();
    let path = dir.path().join("youtube-client.json");
    let g = Google::load(dir.path()).unwrap();
    assert_eq!(g.oauth, "https://oauth2.googleapis.com");
    assert_eq!(
        dir.path()
            .join("youtube.key")
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Google::load(dir.path()).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(path, r#"{"web":{"client_id":"other"}}"#).unwrap();
    assert!(Google::load(dir.path()).is_err());
    let today = "2026-03-10".parse().unwrap();
    assert_eq!(Period::recent(today).end, "2026-03-07");
    for (start, end) in [
        ("2026-03-09", "2026-03-10"),
        ("2025-01-01", "2026-01-01"),
        ("2026-03-08", "2026-03-02"),
        ("2026-02-29", "2026-03-02"),
    ] {
        assert!(
            Period {
                start: start.into(),
                end: end.into()
            }
            .dates(today)
            .is_err()
        )
    }
}

#[derive(Default)]
struct Fake {
    mode: AtomicUsize,
    revokes: AtomicUsize,
    verifier: Mutex<String>,
    calls: AtomicUsize,
}

async fn token(State(fake): State<Arc<Fake>>, Form(p): Form<Params>) -> Response {
    assert_eq!(p["client_secret"], "synthetic-private");
    match p["grant_type"].as_str() {
        "authorization_code" => {
            assert!(p["redirect_uri"].starts_with("http://127.0.0.1:"));
            assert_eq!(p["code"], "fixture");
            *fake.verifier.lock().unwrap() = p["code_verifier"].clone();
            Json(json!({"access_token":"synthetic-access","refresh_token":"synthetic-refresh","scope":auth::SCOPES})).into_response()
        }
        "refresh_token" => {
            assert_eq!(p["refresh_token"], "synthetic-refresh");
            if fake.mode.load(Ordering::SeqCst) == 4 {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error":"invalid_grant"})),
                )
                    .into_response();
            }
            Json(json!({"access_token":"synthetic-access"})).into_response()
        }
        _ => panic!(),
    }
}

async fn report(
    State(fake): State<Arc<Fake>>,
    headers: HeaderMap,
    Query(p): Query<Params>,
) -> Response {
    fake.calls.fetch_add(1, Ordering::SeqCst);
    assert_eq!(headers["authorization"], "Bearer synthetic-access");
    assert_eq!(p["ids"], "channel==MINE");
    assert!(p["startDate"] <= p["endDate"]);
    let mode = fake.mode.load(Ordering::SeqCst);
    let dimensions = p.get("dimensions").map(String::as_str).unwrap_or_default();
    if mode == 2 || (mode == 1 && dimensions == "insightTrafficSourceType") {
        return (StatusCode::FORBIDDEN, "private error body").into_response();
    }
    let columns: Vec<_> = dimensions
        .split(',')
        .filter(|v| !v.is_empty())
        .chain(p["metrics"].split(','))
        .map(|name| json!({"name":name}))
        .collect();
    let rows = match dimensions {
        "" => json!([[100, 80, 21.5, 12, 70.5, 10, 1]]),
        "video" => {
            assert_eq!(
                p["metrics"],
                "views,engagedViews,estimatedMinutesWatched,averageViewDuration,averageViewPercentage,subscribersGained,subscribersLost"
            );
            assert_eq!(p["sort"], "-views");
            assert_eq!(p["maxResults"], "20");
            assert!(!p.contains_key("filters"));
            let short = json!([SHORT, 20, 4, 6.5, 8, 66, 1, 1]);
            if mode == SINGLE {
                json!([short])
            } else {
                json!([[FILM, 80, 76, 15, 12, 80, 9, 0], short])
            }
        }
        "video,creatorContentType" => {
            if p.contains_key("sort") || p.contains_key("maxResults") || p["metrics"] != "views" {
                return (StatusCode::BAD_REQUEST, "Unsupported query").into_response();
            }
            assert_eq!(p["filters"], format!("video=={}", selection(mode)));
            let film = json!([FILM, "videoOnDemand", 2]);
            match mode {
                SINGLE => json!([[SHORT, "SHORTS", 1]]),
                NO_TYPE => json!([film]),
                UNKNOWN_TYPE => json!([[SHORT, "future", 7], film]),
                AMBIGUOUS => json!([[SHORT, "shorts", 7], film, [SHORT, "live_stream", 3]]),
                TYPE_ERROR => return (StatusCode::FORBIDDEN, "private error body").into_response(),
                _ => json!([[SHORT, "shorts", 99], film]),
            }
        }
        "elapsedVideoTimeRatio" => {
            let focus = if matches!(mode, NO_TYPE | UNKNOWN_TYPE | AMBIGUOUS | TYPE_ERROR) {
                FILM
            } else {
                SHORT
            };
            assert_eq!(p["filters"], format!("video=={focus}"));
            if mode == EMPTY_RETENTION {
                return Json(json!({"columnHeaders":columns,"rows":[]})).into_response();
            }
            json!(
                (1..=100)
                    .map(|i| json!([i as f64 / 100.0, 1.15]))
                    .collect::<Vec<_>>()
            )
        }
        "insightTrafficSourceType" => json!([["SHORTS", 12, 3.5]]),
        _ => panic!(),
    };
    if mode == 5 {
        return Json(json!({"columnHeaders":columns})).into_response();
    }
    Json(json!({"columnHeaders":columns,"rows":rows})).into_response()
}

async fn listen(router: Router) -> String {
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    url
}

async fn service(fake: Arc<Fake>) -> Service {
    let addr=listen(Router::new().route("/token",post(token)).route("/reports",get(report))
        .route("/revoke",post(|State(fake):State<Arc<Fake>>,Form(p):Form<Params>|async move{
            assert_eq!(p["token"],"synthetic-refresh");
            fake.revokes.fetch_add(1,Ordering::SeqCst);
            if fake.mode.load(Ordering::SeqCst)==6 {return StatusCode::SERVICE_UNAVAILABLE}
            StatusCode::OK
        }))
        .route("/channels",get(|State(fake):State<Arc<Fake>>,Query(p):Query<Params>|async move{
            assert_eq!(p["mine"],"true");
            let id=if fake.mode.load(Ordering::SeqCst)==3{"UC0000000000000000000000"}else{CHANNEL};
            Json(json!({"items":[{"id":id,"snippet":{"title":"Private channel"}}]}))
        }))
        .route("/videos",get(|State(fake):State<Arc<Fake>>,Query(p):Query<Params>|async move{
            assert_eq!(p["id"],selection(fake.mode.load(Ordering::SeqCst)));
            Json(json!({"items":p["id"].split(',').map(|id|json!({"id":id,"status":{"privacyStatus":"public"},"snippet":{"channelId":CHANNEL,"publishedAt":"2026-02-03T00:00:00Z","title":"🌅".repeat(90)}})).collect::<Vec<_>>()}))
        })).with_state(fake)).await;
    let mut g = Google::load(client_file().path()).unwrap();
    g.data = addr.clone();
    g.analytics = format!("{addr}/reports");
    g.oauth = addr;
    Service(Some(Arc::new(g)))
}

#[tokio::test]
async fn ranked_videos_survive_incomplete_reports() {
    let fake = Arc::new(Fake::default());
    let g = service(fake.clone()).await.0.unwrap();
    for mode in [
        0,
        SINGLE,
        NO_TYPE,
        UNKNOWN_TYPE,
        AMBIGUOUS,
        TYPE_ERROR,
        EMPTY_RETENTION,
        5,
    ] {
        fake.mode.store(mode, Ordering::SeqCst);
        fake.calls.store(0, Ordering::SeqCst);
        let period = Period::recent("2026-03-10".parse().unwrap());
        let r = g
            .reports("synthetic-access", period, CHANNEL)
            .await
            .unwrap();
        assert_eq!(
            fake.calls.load(Ordering::SeqCst),
            if mode == 5 { 3 } else { 5 }
        );
        if mode == 5 {
            assert!(r.videos.is_empty() && r.retention.is_none());
            assert_eq!(r.missing, ["channel", "videos", "traffic"]);
            continue;
        }
        assert_eq!(r.videos.len(), if mode == SINGLE { 1 } else { 2 });
        let videos = json!(r.videos);
        if mode != SINGLE {
            assert_eq!(videos[0]["video"], FILM);
            assert_eq!(videos[0]["views"], 80);
            assert_eq!(
                videos[0]["creatorContentType"],
                if mode == TYPE_ERROR {
                    "UNSPECIFIED"
                } else {
                    "VIDEO_ON_DEMAND"
                }
            );
        }
        let last = &videos[r.videos.len() - 1];
        assert_eq!(last["video"], SHORT);
        assert_eq!(last["views"], 20);
        assert_eq!(last["engagedViews"], 4);
        assert_eq!(last["estimatedMinutesWatched"], 6.5);
        assert_eq!(last["averageViewDuration"], 8.0);
        assert_eq!(last["averageViewPercentage"], 66.0);
        assert_eq!(last["subscribersGained"], 1);
        assert_eq!(last["subscribersLost"], 1);
        assert!(last["untrusted_title"].is_string());
        match mode {
            NO_TYPE | UNKNOWN_TYPE | AMBIGUOUS | TYPE_ERROR => {
                assert_eq!(last["creatorContentType"], "UNSPECIFIED");
                assert_eq!(r.retention.unwrap().video, FILM);
                if mode == TYPE_ERROR {
                    assert_eq!(r.failed, ["classification"]);
                } else {
                    assert_eq!(r.missing, ["classification"]);
                }
            }
            EMPTY_RETENTION => {
                assert!(r.retention.is_none());
                assert_eq!(r.missing, ["retention"]);
            }
            _ => {
                assert_eq!(last["creatorContentType"], "SHORTS");
                assert_eq!(r.retention.unwrap().video, SHORT);
                assert!(r.missing.is_empty() && r.failed.is_empty());
            }
        }
    }
}

async fn login(base: &str, client: &Client, fake: &Fake) {
    let result = client
        .post(format!("{base}/api/youtube/start"))
        .header("host", "127.0.0.1:8790")
        .json(&json!({"accept":true,"agents":true}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<String>()
        .await
        .unwrap();
    assert!(!result.contains("synthetic-private"));
    let url = Url::parse(&result).unwrap();
    assert_eq!(url.host_str(), Some("accounts.google.com"));
    let p: Params = url.query_pairs().into_owned().collect();
    assert_eq!(p["code_challenge_method"], "S256");
    assert_eq!(p["scope"], auth::SCOPES);
    assert_eq!(p["access_type"], "offline");
    let redirect = &p["redirect_uri"];
    assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with('/'));
    let wrong = client
        .get(format!("{redirect}?code=fixture&state=wrong"))
        .send()
        .await
        .unwrap();
    assert!(!wrong.status().is_success());
    let response = client
        .get(format!("{redirect}?code=fixture&state={}", p["state"]))
        .send()
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(response.status().is_success());
    let verifier = fake.verifier.lock().unwrap();
    assert_eq!(
        URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes())),
        p["code_challenge"]
    );
}

#[tokio::test]
async fn database_snapshots_youtube() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, mut db, schema) = crate::archive::tests::db_fixture().await;
    db.batch_execute("ALTER TABLE agent_reads DROP CONSTRAINT agent_reads_tools_v4; ALTER TABLE agent_reads ADD CONSTRAINT agent_reads_tools_v2 CHECK(tool IN ('growth','insights'))").await.unwrap();
    db.batch_execute(include_str!("../schema.sql"))
        .await
        .unwrap();
    let fake = Arc::new(Fake::default());
    let svc = service(fake.clone()).await;
    let base = listen(
        svc.routes()
            .route(
                "/api/agent/cross-platform-insights",
                get(crate::archive::agent::cross_platform),
            )
            .with_state(app.clone()),
    )
    .await;
    let client = Client::new();
    let status = || async {
        client
            .get(format!("{base}/api/youtube"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let read = || client.get(format!("{base}/api/agent/cross-platform-insights"));
    let post = |path: &str| client.post(format!("{base}/api/youtube/{path}"));
    assert_eq!(status().await["data"]["state"], "disconnected");
    login(&base, &client, &fake).await;
    let encrypted: Vec<u8> = db
        .query_one("SELECT credential FROM youtube", &[])
        .await
        .unwrap()
        .get(0);
    assert!(!String::from_utf8_lossy(&encrypted).contains("synthetic-refresh"));
    let connected = status().await;
    assert!(connected["data"]["fetched_at"].is_null());
    let permission = |enabled: bool| {
        post("agents").json(&json!({"enabled":enabled,"connected_at":connected["connected_at"]}))
    };
    permission(false)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(status().await["agents"], false);
    permission(true)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    refresh(&app, &svc, None).await.unwrap();
    assert_eq!(fake.calls.load(Ordering::SeqCst), 5);
    // History claimed this credential before the recent sync committed.
    assert!(
        db.query_one("SELECT credential=$1 FROM youtube", &[&encrypted])
            .await
            .unwrap()
            .get::<_, bool>(0)
    );
    let initial = status().await;
    assert_eq!(initial["data"]["state"], "ready", "{initial}");
    assert_eq!(initial["data"]["reports"]["requested"], initial["recent"]);
    assert_eq!(
        initial["data"]["reports"]["videos"][1]["creatorContentType"],
        "SHORTS"
    );
    assert_eq!(
        initial["data"]["reports"]["retention"]["points"]
            .as_array()
            .unwrap()
            .len(),
        100
    );
    let empty = read().send().await.unwrap().json::<Value>().await.unwrap();
    assert_eq!(empty["instagram"]["posts"], json!([]));
    let mut posts = crate::data::parse(crate::EXAMPLE).unwrap();
    for p in &mut posts {
        p.account_id = "99999123456789".into();
        p.title = "🌅".repeat(100)
    }
    app.save(&posts).await.unwrap();
    let period = json!({"start":"2026-01-01","end":"2026-01-31"});
    assert!(
        post("sync")
            .json(&period)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let current = status().await;
    assert_eq!(current["data"]["reports"]["requested"], period);
    let fetched = &current["data"]["fetched_at"];
    for (video, id, success) in [
        (FILM, "109", false),
        (SHORT, "missing", false),
        (SHORT, "109", true),
        (SHORT, "108", false),
    ] {
        assert_eq!(
            post("link")
                .json(&json!({"video":video,"media_id":id,"expected":null,"fetched":fetched}))
                .send()
                .await
                .unwrap()
                .status()
                .is_success(),
            success
        );
    }
    let calls = fake.calls.load(Ordering::SeqCst);
    let body = read().send().await.unwrap().text().await.unwrap();
    assert!(body.len() < 12 * 1024);
    for secret in [
        CHANNEL,
        "99999123456789",
        "synthetic-",
        "Private channel",
        "youtube.key",
        "/Users/",
    ] {
        assert!(!body.contains(secret))
    }
    let payload: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(payload["lightdesk"]["manual_links"][SHORT], "109");
    let report = &payload["youtube"]["data"]["reports"];
    assert_eq!(report["videos"][0]["untrusted_title"], "🌅".repeat(36));
    assert_eq!(report["retention"]["points"].as_array().unwrap().len(), 5);
    assert_eq!(report["traffic"][0]["views"], 12);
    crate::archive::agent::tests::check_planning(app.clone(), payload).await;
    assert_eq!(fake.calls.load(Ordering::SeqCst), calls);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM agent_reads WHERE tool='cross_platform_insights'",
            &[]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        3
    );
    assert_ne!(initial["data"]["fetched_at"], current["data"]["fetched_at"]);
    fake.mode.store(AMBIGUOUS, Ordering::SeqCst);
    post("sync")
        .json(&period)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let partial = read().send().await.unwrap().json::<Value>().await.unwrap();
    assert_eq!(partial["youtube"]["data"]["state"], "partial");
    assert_eq!(
        partial["youtube"]["data"]["reports"]["missing"],
        json!(["classification"])
    );
    assert_eq!(partial["lightdesk"]["manual_links"], json!({}));
    let updated = &partial["youtube"]["data"]["fetched_at"];
    assert!(
        !post("link")
            .json(&json!({"video":SHORT,"media_id":"108","expected":"109","fetched":updated}))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    crate::archive::agent::tests::check_planning(app.clone(), partial).await;
    permission(false)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let private = read().send().await.unwrap().json::<Value>().await.unwrap();
    assert_eq!(private["youtube"]["data"]["state"], "private");
    assert_eq!(private["lightdesk"]["manual_links"], json!({}));
    let tx = db.transaction().await.unwrap();
    lock(&tx).await.unwrap();
    assert_eq!(status().await["data"]["state"], "busy");
    assert_eq!(
        post("sync").json(&period).send().await.unwrap().status(),
        StatusCode::CONFLICT
    );
    tx.rollback().await.unwrap();
    db.batch_execute("UPDATE youtube SET fetched=now()-interval '3 days'")
        .await
        .unwrap();
    assert_eq!(status().await["data"]["state"], "stale");
    for (mode, state) in [(2, "error"), (1, "partial"), (5, "missing"), (3, "error")] {
        fake.mode.store(mode, Ordering::SeqCst);
        let _ = post("sync").json(&period).send().await.unwrap();
        let data = status().await;
        assert_eq!(data["data"]["state"], state);
        if mode == 2 {
            assert!(
                data["data"]["stale"] == true && data["data"]["reports"]["channel"]["views"] == 100
            )
        }
        if mode == 1 {
            assert_eq!(data["data"]["reports"]["failed"], json!(["traffic"]))
        }
    }
    assert_eq!(status().await["links"], json!({}));
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 1);
    fake.mode.store(0, Ordering::SeqCst);
    login(&base, &client, &fake).await;
    assert_eq!(
        permission(false).send().await.unwrap().status(),
        StatusCode::CONFLICT
    );
    fake.mode.store(4, Ordering::SeqCst);
    assert!(matches!(
        refresh(&app, &svc, None).await,
        Err(Error::Revoked)
    ));
    assert_eq!(status().await["connected"], false);
    fake.mode.store(0, Ordering::SeqCst);
    login(&base, &client, &fake).await;
    post("disconnect")
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 2);
    assert_eq!(status().await["data"]["state"], "disconnected");
    login(&base, &client, &fake).await;
    refresh(&app, &svc, None).await.unwrap();
    db.batch_execute("UPDATE youtube SET verified=now()-interval '29 days'")
        .await
        .unwrap();
    assert!(status().await["data"]["reports"].is_null());
    assert!(
        read().send().await.unwrap().json::<Value>().await.unwrap()["youtube"]["data"]["reports"]
            .is_null()
    );
    refresh(&app, &svc, None).await.unwrap();
    assert_eq!(status().await["connected"], false);
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 3);
    assert_eq!(status().await["data"]["problem"], "expired");
    login(&base, &client, &fake).await;
    db.batch_execute("UPDATE youtube SET verified=now()-interval '29 days'")
        .await
        .unwrap();
    fake.mode.store(6, Ordering::SeqCst);
    refresh(&app, &svc, None).await.unwrap();
    let failed = status().await;
    assert_eq!(failed["connected"], false);
    assert_eq!(failed["data"]["problem"], "expired_revoke_failed");
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 4);
    fake.mode.store(0, Ordering::SeqCst);
    login(&base, &client, &fake).await;
    let erase = listen(
        crate::sync::routes()
            .layer(Extension(svc.clone()))
            .with_state(app.clone()),
    )
    .await;
    client
        .post(format!("{erase}/api/erase"))
        .body("ERASE")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 5);
    assert_eq!(status().await["connected"], false);
    db.batch_execute("DROP TABLE agent_reads").await.unwrap();
    assert_eq!(
        read().send().await.unwrap().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
