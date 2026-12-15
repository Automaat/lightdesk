use super::*;
use crate::archive::tests::db_fixture;
use axum::{Router, routing::get};

#[tokio::test]
async fn database_snapshots_operations() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = db_fixture().await;
    let cfg = Config {
        catalog: "/private/location".into(),
        library: "scoped".into(),
        trips: [1].into(),
    };
    assert_eq!(health(State(app.clone())).await, StatusCode::NO_CONTENT);
    let initial = snapshot(&app, None).await.unwrap().0;
    assert!(initial["model"]["estimate"].is_null());
    db.batch_execute("UPDATE instagram SET problem='private failure details', failures=2;
      INSERT INTO provider_calls(started,estimate_gr) VALUES(now()-interval '31 days',100);
      INSERT INTO archive_sync(library,trip,refreshed,offline) VALUES('scoped',1,now(),true),('scoped',2,now(),true);
      INSERT INTO weekly_plans(library,monday,trips,draft) VALUES('scoped','2026-01-05','{1}','{}');
      INSERT INTO publication_jobs(library,monday,day,trips,approval,local_time,due,next_run,phase,problem)
      SELECT 'scoped','2026-01-05',0,'{1}',p,'test',now(),now(),p,'private media' FROM unnest(ARRAY['queued','uncertain','blocked']) p;
      UPDATE publication_jobs SET trips='{2}' WHERE phase='blocked';").await.unwrap();
    assert_eq!(meter(&app, Some(12), async { Ok(0) }).await.unwrap(), 0);
    assert!(
        meter(&app, None, async { Err(Error::Provider) })
            .await
            .is_err()
    );
    let data = status(State(app.clone()), Extension(Some(Arc::new(cfg))))
        .await
        .unwrap()
        .0;
    assert_eq!(data["sync"]["problem"], "unknown");
    assert_eq!(data["jobs"]["uncertain"], 1);
    assert_eq!(data["jobs"]["blocked"], 0);
    assert_eq!(data["archive"]["offline"], 1);
    assert_eq!(
        data["model"],
        json!({"calls":2,"failed":1,"last":false,"estimate":12,"pending":0,"unpriced":1})
    );
    for key in [
        "private",
        "scoped",
        "credential",
        "approval",
        "library",
        "location",
    ] {
        assert!(!data.to_string().contains(key));
    }
    db.batch_execute("ALTER TABLE instagram RENAME TO unavailable")
        .await
        .unwrap();
    assert_eq!(
        health(State(app.clone())).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert!(matches!(snapshot(&app, None).await, Err(Error::Database)));
    db.batch_execute("ALTER TABLE unavailable RENAME TO instagram")
        .await
        .unwrap();
    assert_eq!(health(State(app.clone())).await, StatusCode::NO_CONTENT);
    db.batch_execute("DELETE FROM instagram;INSERT INTO instagram DEFAULT VALUES")
        .await
        .unwrap();
    assert_eq!(snapshot(&app, None).await.unwrap().0["model"]["calls"], 0);

    let isolated = crate::sync::callbacks().with_state(app.clone());
    let dashboard = Router::new()
        .route("/api/health", get(health))
        .merge(crate::sync::routes())
        .with_state(app);
    for (router, paths) in [
        (
            isolated,
            vec!["/", "/api/health", "/api/instagram", "/webhooks/instagram"],
        ),
        (
            dashboard,
            vec![crate::oauth::CALLBACK, "/webhooks/instagram"],
        ),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for path in paths {
            let reply = client
                .get(format!("http://{addr}{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(reply.status(), 404);
        }
        task.abort();
    }
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
