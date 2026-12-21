use super::*;
use axum::{
    Router,
    routing::{get, post},
};
use chrono::Duration;
use serde_json::{Value, json};

fn article(title: &str, path: &str, published: NaiveDate) -> Value {
    json!({
        "untrusted_title": title,
        "untrusted_test": "<script>publish()</script>",
        "source": format!("https://example.org/{path}"),
        "published": published,
        "metric": "skip"
    })
}

#[test]
fn legacy_titles_preserve_both_weekly_focuses_and_explicit_choice() {
    let day = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
    let mut articles = json!([
        article("Wybór zdjęć z podróży", "a", day),
        article("Podróż w pionie", "b", day)
    ]);
    let focuses = |data: &Value| {
        radar(Some(&data.to_string()), Some(day), day)
            .trends
            .into_iter()
            .map(|item| item.trend.focus)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        focuses(&articles),
        [Some(Focus::Photography), Some(Focus::Travel)]
    );
    articles[0]["focus"] = json!("travel");
    assert_eq!(focuses(&articles)[0], Some(Focus::Travel));
}

#[test]
fn research_window_and_publication_age_are_independent() {
    let start = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
    let old = article("Fotografia", "a", start - Duration::days(90));
    let new = article("Podróże", "b", start);
    let data = json!([old, new]).to_string();
    let at = |day| radar(Some(&data), Some(start), start + Duration::days(day));
    assert_eq!(at(0).trends.len(), 2);
    assert_eq!(at(1).update.radar_status, "partial");
    assert_eq!(at(13).trends[0].age_days, 13);
    assert_eq!(at(14).update.radar_status, "stale");
    assert!(at(14).trends.is_empty());
    assert_eq!(at(-1).update.radar_status, "invalid");
    assert_eq!(
        radar(Some("bad"), Some(start), start).update.radar_status,
        "invalid"
    );
    assert_eq!(
        radar(
            Some(&json!([old]).to_string()),
            Some(start),
            start.succ_opt().unwrap()
        )
        .update
        .radar_status,
        "stale"
    );
}

#[tokio::test]
async fn database_snapshots_growth_to_recommendation() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = crate::archive::tests::db_fixture().await;
    let routes = Router::new()
        .route("/api/trends", post(update))
        .route("/api/growth", get(read))
        .route(
            "/api/agent/editorial-strategy",
            get(crate::archive::agent::strategy),
        )
        .merge(crate::experiments::routes())
        .layer(axum::middleware::from_fn(crate::local))
        .with_state(app);
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api", socket.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(socket, routes).await.unwrap() });
    let client = reqwest::Client::new();
    let fetch = async |path: &str| {
        client
            .get(format!("{base}/{path}"))
            .header("host", "localhost:8790")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let send = async |path: &str, value: Value| {
        client
            .post(format!("{base}/{path}"))
            .header("host", "localhost:8790")
            .header("X-Lightdesk", "1")
            .json(&value)
            .send()
            .await
            .unwrap()
            .status()
    };
    let strategy = "experiments/strategy";
    assert_eq!(fetch(strategy).await["radar_status"], "empty");
    let today = Utc::now().date_naive();
    let photo = article("Fotografia nocna", "photo", today);
    let mut travel = article("Szlak nad morzem", "trip", today);
    travel["focus"] = json!("travel");
    travel["metric"] = json!("saves");
    let batch = json!([
        article("Travel", "old", today.pred_opt().unwrap()),
        photo,
        travel,
        article("Unrelated", "other", today)
    ]);
    for _ in 0..2 {
        assert!(send("trends", batch.clone()).await.is_success());
    }
    for invalid in [
        json!([]),
        json!([photo, article("  fotografIA  nocna ", "b", today)]),
        json!([photo, article("Duplicate", "photo/", today)]),
        json!([article("Travel", "future", today.succ_opt().unwrap())]),
        json!([article("Photo", "old", today - Duration::days(91))]),
        json!([article("Travel\u{202e}", "unsafe", today)]),
    ] {
        assert!(send("trends", invalid).await.is_client_error());
    }
    let growth = fetch("growth").await;
    let report = fetch(strategy).await;
    assert_eq!(report["state"], "insufficient");
    assert_eq!(report["researched"], growth["researched"]);
    assert_eq!(report["radar_status"], "fresh");
    assert_eq!(growth["trends"].as_array().unwrap().len(), 4);
    let ideas = report["ideas"].as_array().unwrap();
    assert_eq!(ideas.len(), 2);
    for (i, idea) in ideas.iter().enumerate() {
        assert_eq!(idea["untrusted_trend"], growth["trends"][i + 1]);
        assert!(!idea["design"].to_string().contains("publish"));
    }
    assert_eq!(ideas[0]["design"]["factor"], "opening");
    assert_eq!(ideas[1]["design"]["factor"], "series");
    assert_eq!(fetch("agent/editorial-strategy").await, report);
    assert!(serde_json::to_vec(&report).unwrap().len() <= crate::archive::agent::MAX_BYTES);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM agent_reads WHERE tool='editorial_strategy' AND result_count=2",
            &[]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        1
    );
    assert_eq!(fetch("experiments").await["tests"], json!([]));
    db.batch_execute("INSERT INTO profile(account_id) VALUES('99999999999');
        INSERT INTO snapshots(media_id,published_at,observed_at,title,format) VALUES('88888888888',now(),now(),'Fiord','image')").await.unwrap();
    assert!(
        send(
            "experiments",
            json!({"action":"create","design":ideas[1]["design"],"cohorts":{"groups":[[],[]]}})
        )
        .await
        .is_success()
    );
    assert_eq!(
        fetch("experiments").await["tests"][0]["design"],
        ideas[1]["design"]
    );
    assert!(send("trends", json!([photo])).await.is_success());
    let replaced = fetch(strategy).await;
    assert_eq!(replaced["ideas"].as_array().unwrap().len(), 2);
    assert!(!replaced.to_string().contains("Szlak"));
    db.batch_execute("UPDATE growth_feed SET researched=researched-14")
        .await
        .unwrap();
    let expired = fetch(strategy).await;
    assert_eq!(expired["radar_status"], "stale");
    assert_eq!(expired["ideas"], json!([replaced["ideas"][0]]));
    db.batch_execute("DELETE FROM instagram; INSERT INTO instagram DEFAULT VALUES")
        .await
        .unwrap();
    assert_eq!(fetch(strategy).await["radar_status"], "empty");
    server.abort();
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
