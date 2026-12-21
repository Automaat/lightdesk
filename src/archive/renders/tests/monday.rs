use super::*;
use crate::archive;
use chrono::{Datelike, Duration, Local, Utc};
use tower_http::services::ServeDir;

#[tokio::test]
async fn synthetic_monday_panel() {
    let Some(directory) = std::env::var_os("LIGHTDESK_PANEL_TEST") else {
        return;
    };
    let root = std::path::PathBuf::from(directory).canonicalize().unwrap();
    assert!(std::env::var_os("LIGHTDESK_TEST_DB_PORT").is_some());
    assert_eq!(
        std::fs::canonicalize(std::env::var_os("HOME").unwrap()).unwrap(),
        root.join("home")
    );
    assert!(
        !crate::config_dir()
            .unwrap()
            .join("publishing.json")
            .exists()
    );
    let dir = tempfile::tempdir_in(&root).unwrap();
    let engine = Engine {
        cinebase: std::env::var_os("LIGHTDESK_TEST_CINEBASE").unwrap().into(),
        tools: std::env::var_os("LIGHTDESK_TEST_TOOLS").unwrap().into(),
        cache: dir.path().to_owned(),
    };
    let cfg = synthetic(&engine);
    let config = crate::config_dir().unwrap().join("renderer.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    use std::os::unix::fs::OpenOptionsExt;
    let writer = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&config)
        .unwrap();
    serde_json::to_writer(
        writer,
        &json!({"cinebase":engine.cinebase,"cache":engine.cache,"tools":engine.tools}),
    )
    .unwrap();
    let (app, db, schema) = archive::tests::db_fixture().await;
    archive::sync(&app, Arc::new(cfg.clone()), 1).await.unwrap();
    db.batch_execute("UPDATE archive_assets SET rights='allowed';INSERT INTO profile(account_id) VALUES('4242');
 INSERT INTO snapshots(media_id,observed_at,published_at,format,title) VALUES('40',now(),now()-interval '1 day','image','Próba')").await.unwrap();
    let today = Local::now().date_naive();
    let week = today + Duration::days(7 - i64::from(today.weekday().num_days_from_monday()));
    let scope = Extension(Some(Arc::new(cfg.clone())));
    let _ = planner::monday_fixture(app.clone(), scope.clone(), week)
        .await
        .unwrap();
    let routes = Router::new()
        .merge(archive::routes(Some(cfg.clone()), Some(engine)))
        .merge(crate::sync::routes())
        .route(
            "/api/operations",
            get(crate::ops::status).layer::<_, std::convert::Infallible>(scope.clone()),
        )
        .route("/api/growth", get(crate::growth::read))
        .route("/api/analysis", get(crate::analysis::read))
        .route("/api/report", get(crate::dashboard))
        .route("/api/import", post(crate::import))
        .route("/api/inbox", get(|| async { Json(json!({"urgent":0})) }))
        .route(
            "/simulate",
            post(
                move |State(app): State<App>, Json(at): Json<chrono::DateTime<Utc>>| async move {
                    archive::publishing::tests::simulate(&app, scope.0.unwrap(), at).await;
                },
            ),
        )
        .fallback_service(ServeDir::new("web/build"))
        .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let status = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .arg("scripts/monday.mjs")
            .arg(url)
            .arg(week.to_string())
            .arg(&root)
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    server.abort();
    std::fs::remove_file(config).unwrap();
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
    assert!(status.success());
}
