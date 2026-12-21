use super::*;
use axum::{Form, http::StatusCode, response::IntoResponse};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

type Params = HashMap<String, String>;

async fn short_token(Form(form): Form<Params>) -> Json<Value> {
    assert_eq!(form["client_secret"], "synthetic-secret");
    let scopes = if form["code"] == "inbox" {
        "instagram_business_basic,instagram_business_manage_insights,instagram_business_manage_comments,instagram_business_manage_messages"
    } else if form["code"] == "partial" {
        "instagram_business_basic"
    } else {
        "instagram_business_basic,instagram_business_manage_insights"
    };
    Json(json!({"data":[{"access_token":"synthetic-short","permissions":scopes}]}))
}

async fn page(Query(q): Query<Params>) -> Json<Value> {
    let index = q
        .get("after")
        .map(|v| v.parse::<i32>().unwrap())
        .unwrap_or(1);
    let mut value = json!({"data":[{"id":index.to_string(),"media_type":"IMAGE","timestamp":"2025-10-01T10:00:00Z"}]});
    if index < 4 {
        value["paging"] =
            json!({"next":"https://example.invalid","cursors":{"after":(index+1).to_string()}});
    }
    Json(value)
}

async fn insights(
    State(fault): State<Arc<AtomicUsize>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> axum::response::Response {
    if id == "2" {
        match fault.load(Ordering::Relaxed) {
            1 => {
                return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "420")], "")
                    .into_response();
            }
            2 => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            3 => return Json(json!({"error":{"code":190}})).into_response(),
            _ => {}
        }
    }
    Json(json!({"data":[{"name":"reach","values":[{"value":15}]}]})).into_response()
}

fn graph(fault: Arc<AtomicUsize>) -> Router {
    Router::new()
        .route("/login", post(short_token))
        .route(
            "/access_token",
            get(|Query(q): Query<Params>| async move {
                assert_eq!(q["grant_type"], "ig_exchange_token");
                assert_eq!(q["access_token"], "synthetic-short");
                Json(json!({"access_token":"synthetic-long","expires_in":5100000}))
            }),
        )
        .route(
            "/refresh_access_token",
            get(|Query(q): Query<Params>| async move {
                assert_eq!(q["grant_type"], "ig_refresh_token");
                assert_eq!(q["access_token"], "synthetic-long");
                Json(json!({"access_token":"synthetic-new","expires_in":5100000}))
            }),
        )
        .route(
            "/v27.0/me",
            get(|| async { Json(json!({"user_id":"42","followers_count":800})) }),
        )
        .route(
            "/v27.0/42/insights",
            get(|Query(q): Query<Params>| async move {
                if q["metric"]=="follower_demographics" {
                    assert_eq!(q["timeframe"],"this_month");
                    if q["breakdown"]=="city" {return Json(json!({"error":{"code":10}}))}
                    return Json(json!({"data":[{"name":"follower_demographics","total_value":{"breakdowns":[{"dimension_keys":["country"],"results":[{"dimension_values":["DE"],"value":200}]}]}}]}))
                }
                assert_eq!(q["metric"], "reach");
                let day = json!({"value":100,"end_time":"2025-11-02T08:00:00+0000"});
                Json(json!({"data":[{"name":"reach","values":[day]}]}))
            }),
        )
        .route("/v27.0/42/media", get(page))
        .route("/v27.0/{id}/insights", get(insights))
        .with_state(fault)
}

async fn login(app: &App, code: &str) -> Result<(), Error> {
    let url = start(State(app.clone())).await?.0;
    let state = reqwest::Url::parse(&url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    authorize(
        app,
        Callback {
            state,
            code: Some(code.into()),
        },
    )
    .await
}

async fn history(app: &App) -> Value {
    let response = export(State(app.clone())).await.unwrap().into_response();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(
        !text.contains("synthetic-") && !text.contains("credential") && !text.contains("cursor")
    );
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn database_snapshots_oauth_and_scheduler() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let mut db = crate::database().unwrap();
    let schema = format!("sync_{}", Utc::now().timestamp_micros());
    db.options(format!("-c search_path={schema}"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let fault = Arc::new(AtomicUsize::default());
    let api = graph(fault.clone());
    let task = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let app = App {
        db,
        oauth: Some(Arc::new(crate::oauth::OAuth::stub(&host))),
        meta: None,
        sync: Arc::default(),
    };
    let db = app.connect().await.unwrap();
    db.batch_execute(&format!("CREATE SCHEMA {schema}"))
        .await
        .unwrap();
    for _ in 0..2 {
        db.batch_execute(include_str!("schema.sql")).await.unwrap()
    }
    let inbox = App {
        oauth: Some(Arc::new(
            crate::oauth::OAuth::stub(&host).with_inbox(crate::inbox::fixture()),
        )),
        ..app.clone()
    };
    assert!(matches!(login(&inbox, "valid").await, Err(Error::Access)));
    login(&inbox, "inbox").await.unwrap();
    assert_eq!(
        state(&db)
            .await
            .unwrap()
            .get::<_, Option<String>>("inbox_binding"),
        inbox.oauth.as_ref().unwrap().inbox_binding()
    );
    clear(&inbox, true, &Default::default()).await.unwrap();
    let ctx = || State(app.clone());
    assert!(matches!(login(&app, "partial").await, Err(Error::Access)));
    assert!(!app.ready().await.unwrap());
    login(&app, "valid").await.unwrap();
    assert!(app.ready().await.unwrap());
    app.attempt(Mode::Timer).await.unwrap();
    assert_eq!(history(&app).await["posts"], json!([]));
    let _ = schedule(ctx(), "on".into()).await.unwrap();
    app.attempt(Mode::Timer).await.unwrap();
    let info = status(ctx()).await.unwrap().0;
    assert_eq!(info["followers"], 800);
    assert_eq!(info["reach"], 100);
    assert_eq!(info["older"], true);
    assert!(info["next_run"].is_string());
    app.attempt(Mode::Timer).await.unwrap();
    assert_eq!(history(&app).await["posts"].as_array().unwrap().len(), 3);
    db.batch_execute("UPDATE instagram SET issued_at=now()-interval '55 days',expires_at=now()+interval '5 days'").await.unwrap();
    app.attempt(Mode::Older).await.unwrap();
    let row = state(&db).await.unwrap();
    assert_eq!(app.source(&row).await.unwrap().token, "synthetic-new");
    assert!(matches!(
        app.attempt(Mode::Older).await,
        Err(Error::History)
    ));
    db.execute(
        "INSERT INTO agent_reads(tool,result_count) VALUES('insights',4)",
        &[],
    )
    .await
    .unwrap();
    let before = history(&app).await;
    assert_eq!(before["agent_reads"][0]["tool"], "insights");
    assert_eq!(before["agent_reads"][0]["count"], 4);
    assert_eq!(before["posts"].as_array().unwrap().len(), 4);
    assert_eq!(before["followers"][0]["countries"]["reported"], 200);
    assert!(before["followers"][0]["cities"].is_null());
    assert_eq!(before["daily_reach"].as_array().unwrap().len(), 1);
    let lock = app.guard().unwrap();
    assert!(matches!(app.attempt(Mode::Recent).await, Err(Error::Busy)));
    drop(lock);
    fault.store(1, Ordering::Relaxed);
    assert!(matches!(
        app.attempt(Mode::Recent).await,
        Err(Error::Quota(420))
    ));
    fault.store(2, Ordering::Relaxed);
    assert!(matches!(
        app.attempt(Mode::Recent).await,
        Err(Error::Quota(_))
    ));
    db.batch_execute("UPDATE instagram SET retry_at=NULL,next_run=now()")
        .await
        .unwrap();
    assert!(matches!(
        app.attempt(Mode::Timer).await,
        Err(Error::Temporary)
    ));
    assert!(
        state(&db).await.unwrap().get::<_, Time>("next_run") > Utc::now() + Duration::minutes(9)
    );
    fault.store(3, Ordering::Relaxed);
    assert!(matches!(
        app.attempt(Mode::Recent).await,
        Err(Error::Access)
    ));
    assert_eq!(status(ctx()).await.unwrap().0["scheduled"], false);
    assert_eq!(history(&app).await, before);
    let _ = disconnect(ctx()).await.unwrap();
    assert!(!app.ready().await.unwrap());
    assert_eq!(history(&app).await, before);
    assert!(erase(ctx(), None, "".into()).await.is_err());
    let _ = erase(ctx(), None, "ERASE".into()).await.unwrap();
    assert_eq!(
        history(&app).await,
        json!({"posts":[],"followers":[],"daily_reach":[],"experiments":[],"agent_reads":[],"topics":[]})
    );
    assert!(!app.ready().await.unwrap());
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
    task.abort();
}
