use super::*;
mod evidence;
mod matching;
use tokio::sync::Notify;

#[derive(Default)]
struct Fixture {
    pages: AtomicUsize,
    retention: AtomicUsize,
    waiting: Notify,
    resume: Notify,
    block: AtomicUsize,
}

async fn playlist(State(f): State<Arc<Fixture>>, Query(p): Query<Params>) -> Response {
    assert_eq!(p["playlistId"], "synthetic-uploads");
    assert_eq!(p["maxResults"], "50");
    let page = f.pages.fetch_add(1, Ordering::SeqCst);
    if page == 0 {
        assert!(!p.contains_key("pageToken"));
        return Json(json!({"nextPageToken":"private-page","pageInfo":{"totalResults":23},
            "items":(0..22).map(|i|json!({"contentDetails":{"videoId":format!("Hidden_{i:04}")}})).collect::<Vec<_>>()})).into_response();
    }
    assert_eq!(p["pageToken"], "private-page");
    if page == 1 {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    Json(json!({"pageInfo":{"totalResults":23},"items":[{"contentDetails":{"videoId":FILM}}]}))
        .into_response()
}

async fn catalog(Query(p): Query<Params>) -> Json<Value> {
    assert!(p["part"].contains("statistics"));
    assert!(p["id"].split(',').count() <= 50);
    Json(
        json!({"items":p["id"].split(',').filter(|id|*id!="Hidden_0002").map(|id|json!({
        "id":id,"snippet":{"channelId":CHANNEL,"publishedAt":"2021-02-01T04:30:00Z",
            "title":if id==FILM{"Sunrise photography @ Iceland"}else{"Private title"},
            "tags":["🚤".repeat(36),format!("https://youtu.be/{id}"),CHANNEL.to_string(),id.to_string(),"summer"],
            "description":"private description"},"contentDetails":{"duration":"PT1M35S"},
        "statistics":{"viewCount":"212","likeCount":"0"},"status":{"privacyStatus":if id==FILM{"unlisted"}else{"private"}}
    })).collect::<Vec<_>>()}),
    )
}

async fn analytics(State(f): State<Arc<Fixture>>, Query(p): Query<Params>) -> Response {
    assert_eq!(p["ids"], "channel==MINE");
    assert!(!p.contains_key("sort") && !p.contains_key("maxResults"));
    let dimension = p.get("dimensions").map(String::as_str).unwrap_or_default();
    let metrics = p["metrics"].as_str();
    let ids: Vec<_> = p
        .get("filters")
        .and_then(|v| v.strip_prefix("video=="))
        .into_iter()
        .flat_map(|s| s.split(','))
        .collect();
    let columns: Vec<_> = dimension
        .split(',')
        .filter(|s| !s.is_empty())
        .chain(metrics.split(','))
        .map(|name| json!({"name":name}))
        .collect();
    let mut rows = Vec::new();
    let full = |prefix: Vec<Value>| {
        assert_eq!(
            metrics,
            "views,engagedViews,estimatedMinutesWatched,averageViewDuration,averageViewPercentage,subscribersGained,subscribersLost,likes,comments,shares,dislikes,videosAddedToPlaylists,videosRemovedFromPlaylists"
        );
        prefix
            .into_iter()
            .chain([
                json!(71),
                json!(52),
                json!(22.5),
                json!(35),
                json!(56.3),
                json!(1),
                json!(2),
                json!(3),
                Value::Null,
                json!(4),
                json!(5),
                json!(6),
                json!(7),
            ])
            .collect::<Vec<_>>()
    };
    match dimension {
        "" => rows.push(full(vec![])),
        "month" => {
            assert!(p["startDate"].ends_with("-01") && p["endDate"].ends_with("-01"));
            rows.push(full(vec![json!(&p["startDate"][..7])]));
        }
        "day" => {
            rows.push(full(vec![json!(p["startDate"])]));
            if p["startDate"] == "2021-02-05" {
                rows.push(full(vec![json!("2021-02-08")]))
            }
        }
        "video,creatorContentType" => {
            assert_eq!(metrics, "views");
            for id in &ids {
                rows.push(vec![
                    json!(id),
                    json!(if *id == FILM {
                        "videoOnDemand"
                    } else {
                        "shorts"
                    }),
                    json!(8),
                ])
            }
        }
        "video" => {
            assert!(!ids.is_empty());
            for id in ids {
                if id != "Hidden_0001" {
                    rows.push(full(vec![json!(id)]))
                }
            }
        }
        "elapsedVideoTimeRatio" => {
            assert_eq!(ids.len(), 1);
            let n = f.retention.fetch_add(1, Ordering::SeqCst);
            if f.block.load(Ordering::SeqCst) == 1 {
                f.waiting.notify_one();
                f.resume.notified().await
            }
            if n == 0 {
                return (StatusCode::BAD_GATEWAY, "private error").into_response();
            }
            if n != 1 {
                tokio::time::sleep(Duration::from_millis(5)).await;
                rows.push(vec![json!(0.01), json!(1.12)]);
                rows.push(vec![json!(0.74), json!(0.3)]);
            }
        }
        "country" => rows.push(full(vec![json!("PL")])),
        _ => {
            assert_eq!(metrics, "views,estimatedMinutesWatched");
            let kind = match dimension {
                "operatingSystem" => "ANDROID",
                "deviceType" => "MOBILE",
                "subscribedStatus" => "SUBSCRIBED",
                "insightTrafficSourceType" => "SHORTS",
                _ => panic!(),
            };
            rows.push(vec![json!(kind), json!(123), json!(50.25)]);
        }
    }
    Json(json!({"columnHeaders":columns,"rows":rows})).into_response()
}

async fn setup(app: &App, db: &tokio_postgres::Client) -> (Service, Arc<Fixture>, String) {
    let f = Arc::new(Fixture::default());
    let addr=listen(Router::new().route("/channels",get(||async{
        Json(json!({"items":[{"id":CHANNEL,"snippet":{"publishedAt":"2021-02-06T00:00:00Z","title":"private channel"},
            "contentDetails":{"relatedPlaylists":{"uploads":"synthetic-uploads"}}}]}))
    })).route("/playlistItems",get(playlist)).route("/videos",get(catalog)).route("/reports",get(analytics)).with_state(f.clone())).await;
    let mut svc = service(Arc::new(Fake::default())).await;
    let google = Arc::get_mut(svc.0.as_mut().unwrap()).unwrap();
    google.data = addr.clone();
    google.analytics = format!("{addr}/reports");
    let credential = google.seal(CHANNEL, "synthetic-refresh").unwrap();
    db.execute(
        "INSERT INTO youtube(channel,credential,agents,connected_at) VALUES($1,$2,true,now())",
        &[&CHANNEL, &credential],
    )
    .await
    .unwrap();
    let base = listen(
        svc.routes()
            .merge(crate::experiments::routes())
            .route(
                "/api/agent/instagram-history",
                get(crate::archive::agent::instagram_history),
            )
            .route("/api/analysis", get(crate::analysis::read))
            .route(
                "/api/agent/editorial-strategy",
                get(crate::archive::agent::strategy),
            )
            .route(
                "/api/agent/youtube-history",
                get(crate::archive::agent::history),
            )
            .with_state(app.clone()),
    )
    .await;
    (svc, f, base)
}

async fn page(base: &str, section: &str, cursor: &str, limit: usize) -> Value {
    let url = format!("{base}/api/agent/youtube-history?section={section}&limit={limit}{cursor}");
    let body = Client::new()
        .get(url)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(body.len() <= 12 * 1024);
    for secret in [
        CHANNEL,
        "Hidden_",
        FILM,
        "synthetic-",
        "private-page",
        "private channel",
        "private error",
        "private description",
        "youtu.be",
    ] {
        assert!(!body.contains(secret), "{body}");
    }
    serde_json::from_str(&body).unwrap()
}

async fn advance(db: &tokio_postgres::Client, app: &App, svc: &Service) {
    db.batch_execute("UPDATE youtube_history SET next_run=now()")
        .await
        .unwrap();
    history::tick(app, svc).await.unwrap();
}

#[tokio::test]
async fn database_snapshots_youtube_history() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = crate::archive::tests::db_fixture().await;
    let (svc, f, base) = setup(&app, &db).await;
    history::tick(&app, &svc).await.unwrap();
    let info = page(&base, "overview", "", 10).await;
    let overview = &info["overview"];
    assert_eq!(overview["channel_start"], "2021-02-05");
    assert_eq!(overview["uploads"], 22);
    assert_eq!(overview["more"], true);
    assert_eq!(overview["sections"]["retention"]["failed"], 1);
    assert_eq!(overview["sections"]["retention"]["empty"], 1);
    assert_eq!(overview["sections"]["retention"]["errors"], json!(["http"]));
    assert_eq!(overview["sections"]["days"]["first_returned"], "2021-02-05");
    let curve = page(&base, "retention", "", 20).await;
    assert!(
        curve["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|point| point["audienceWatchRatio"] == 1.12)
    );
    let short = page(&base, "retention", "", 3).await;
    let curve_cursor = format!("&cursor={}", short["next_cursor"].as_str().unwrap());
    assert_ne!(
        page(&base, "retention", &curve_cursor, 1).await["rows"][0],
        short["rows"][2]
    );
    let days = page(&base, "days", "", 2).await;
    assert_eq!(days["rows"][1]["day"], "2021-02-08");
    assert_eq!(days["rows"][0]["comments"], Value::Null);
    assert_eq!(days["rows"][1]["shares"], 4);
    assert_eq!(days["rows"][1]["videosRemovedFromPlaylists"], 7);
    let status = Client::new()
        .get(format!("{base}/api/youtube"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(status["history"], *overview);
    let first = page(&base, "catalog", "", 1).await;
    let cursor = format!("&cursor={}", first["next_cursor"].as_str().unwrap());
    assert_eq!(page(&base, "months", &cursor, 1).await["state"], "changed");
    advance(&db, &app, &svc).await;
    assert_eq!(
        page(&base, "overview", "", 10).await["overview"]["page_failures"],
        1
    );
    advance(&db, &app, &svc).await;
    assert_eq!(f.pages.load(Ordering::SeqCst), 2);
    db.batch_execute("UPDATE youtube_history SET page_due=now(); UPDATE youtube_history_jobs SET due=now() WHERE problem IS NOT NULL").await.unwrap();
    advance(&db, &app, &svc).await;
    let info = page(&base, "overview", "", 10).await;
    assert_eq!(info["overview"]["uploads"], 23);
    assert_eq!(info["overview"]["more"], false);
    assert_eq!(info["overview"]["sections"]["retention"]["rows"], 44);
    assert_eq!(info["overview"]["sections"]["retention"]["failed"], 0);
    assert_eq!(f.retention.load(Ordering::SeqCst), 24);
    let days = page(&base, "days", "", 1).await;
    db.batch_execute(
        "UPDATE youtube_history_jobs SET fetched=now()-interval '1 hour' WHERE section='days'",
    )
    .await
    .unwrap();
    let changed = format!("&cursor={}", days["next_cursor"].as_str().unwrap());
    assert_eq!(page(&base, "days", &changed, 2).await["state"], "changed");
    let mut cursor = String::new();
    let mut rows = Vec::new();
    loop {
        let result = page(&base, "catalog", &cursor, 20).await;
        rows.extend(result["rows"].as_array().unwrap().clone());
        let Some(next) = result["next_cursor"].as_str() else {
            break;
        };
        cursor = format!("&cursor={next}");
        assert!(rows.len() < 23);
    }
    assert_eq!(rows.len(), 23);
    let film = rows.iter().find(|r| r["visibility"] == "unlisted").unwrap();
    assert_eq!(film["creatorContentType"], "VIDEO_ON_DEMAND");
    assert_eq!(film["untrusted_title"], "Sunrise photography @ Iceland");
    assert_eq!(film["duration"], "PT1M35S");
    assert_eq!(film["likeCount"], 0);
    assert!(film["commentCount"].is_null());
    assert!(rows.iter().any(|r| r["state"] == "missing"));
    let videos = page(&base, "videos", "", 20).await;
    assert!(
        rows.iter()
            .any(|r| r["video_ref"] == videos["rows"][0]["video_ref"])
    );
    for name in [
        "countries",
        "devices",
        "months",
        "operating_systems",
        "subscribed_status",
        "traffic",
        "channel",
    ] {
        assert_eq!(
            page(&base, name, "", 1).await["rows"][0]["state"],
            "available",
            "{name}"
        );
    }
    db.batch_execute("UPDATE youtube_history SET page_updated=now()-interval '29 days',next_run=now()+interval '1 hour'").await.unwrap();
    assert_eq!(page(&base, "channel", "", 1).await["rows"][0]["views"], 71);
    history::tick(&app, &svc).await.unwrap();
    assert_eq!(page(&base, "channel", "", 1).await["rows"][0]["views"], 71);
    db.batch_execute("UPDATE youtube_history SET page_due=now()+interval '1 day'; UPDATE youtube SET agents=false")
        .await
        .unwrap();
    assert_eq!(page(&base, "overview", "", 10).await["state"], "private");
    assert_eq!(page(&base, "catalog", &cursor, 1).await["rows"], json!([]));
    db.batch_execute("UPDATE youtube SET agents=true;UPDATE youtube_history_jobs SET fetched=now()-interval '29 days' WHERE section='catalog'").await.unwrap();
    assert_eq!(page(&base, "catalog", "", 10).await["rows"], json!([]));
    db.batch_execute("UPDATE youtube SET verified=now()-interval '29 days'")
        .await
        .unwrap();
    assert_eq!(page(&base, "days", "", 10).await["state"], "expired");
    db.batch_execute("UPDATE youtube SET verified=now(); UPDATE youtube_history_jobs SET due=now() WHERE section='retention'").await.unwrap();
    f.block.store(1, Ordering::SeqCst);
    let app2 = app.clone();
    let task = tokio::spawn(async move {
        let c = app2.connect().await.unwrap();
        c.batch_execute("UPDATE youtube_history SET next_run=now()")
            .await
            .unwrap();
        history::tick(&app2, &svc).await
    });
    tokio::time::timeout(Duration::from_secs(10), f.waiting.notified())
        .await
        .unwrap();
    Client::new()
        .post(format!("{base}/api/youtube/disconnect"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    f.resume.notify_one();
    assert!(matches!(task.await.unwrap(), Err(Error::YoutubeChanged)));
    assert_eq!(
        page(&base, "overview", "", 10).await["state"],
        "disconnected"
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM youtube_history_jobs", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
