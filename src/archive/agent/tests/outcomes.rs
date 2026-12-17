use super::*;
use crate::archive::outcomes::{change, list};
use serde_json::Value;

#[tokio::test]
async fn database_snapshots_reel_outcomes() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = db_fixture().await;
    let cfg = Config {
        library: "private-library".into(),
        catalog: "private-catalog".into(),
        trips: [1].into(),
    };
    let scope = || Extension(Some(Arc::new(cfg.clone())));
    let read = || list(State(app.clone()), scope());
    let write = |v: Value| {
        change(
            State(app.clone()),
            scope(),
            axum::Json(serde_json::from_value(v).unwrap()),
        )
    };
    let mut p = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    p.account_id = "71".into();
    p.media_id = "81".into();
    p.format = "reel".into();
    p.hook = Some("private-hook".into());
    let mut still = p.clone();
    still.media_id = "82".into();
    still.format = "image".into();
    app.save(&[p.clone(), still]).await.unwrap();
    db.batch_execute("INSERT INTO archive_sync(library,trip,offline) VALUES('private-library',1,false);
        INSERT INTO content_drafts(day,slot,kind,title,caption,stage,source)
        VALUES('2026-01-03','12:00','reel','Coast','private-caption','ready','81');
        INSERT INTO reel_cuts(draft,draft_revision,library,trip,project,source,studio_revision,plan_id,job,
            template,hook,typography,audio,captions,frames,accepted_at,rendered_id)
        VALUES(1,1,'private-library',1,5,'private-source',6,'private-plan','private-job',
            'PhotoReveal','photo',NULL,true,false,299,now(),'private-render')").await.unwrap();
    let first = read().await.unwrap().0;
    assert_eq!(first["links"], json!([]));
    assert!(!first.to_string().contains("private-"));
    let mut link = json!({"action":"link","media":"81","draft":"1","revision":"1","choice":first["choices"][0]["choice"]});
    for (field, val) in [
        ("media", "82"),
        ("media", "99"),
        ("draft", "2"),
        ("revision", "2"),
        ("choice", "stale"),
    ] {
        let mut bad = link.clone();
        bad[field] = json!(val);
        assert!(write(bad).await.is_err());
    }
    for sql in [
        "UPDATE reel_cuts SET accepted_at=NULL",
        "UPDATE content_drafts SET revision=2",
        "UPDATE content_drafts SET kind='story'",
        "UPDATE archive_sync SET offline=true",
    ] {
        db.batch_execute(sql).await.unwrap();
        assert_eq!(read().await.unwrap().0["choices"], json!([]));
        assert!(write(link.clone()).await.is_err());
        db.batch_execute("UPDATE content_drafts SET kind='reel',revision=1;
            UPDATE archive_sync SET offline=false; UPDATE reel_cuts SET accepted_at=coalesce(accepted_at,now())").await.unwrap();
        link["choice"] = read().await.unwrap().0["choices"][0]["choice"].clone();
    }
    assert_eq!(write(link.clone()).await.unwrap().0["changed"], true);
    assert_eq!(write(link.clone()).await.unwrap().0["changed"], false);
    let version = read().await.unwrap().0["links"][0]["version"].clone();

    p.observed_at += chrono::Duration::days(1);
    p.reach = None;
    p.avg_watch_ms = None;
    p.watch_ms = Some(0);
    p.saves = Some(0);
    p.shares = None;
    p.skip_pct = None;
    let mut second = p.clone();
    second.media_id = "83".into();
    second.reach = Some(0);
    second.saves = Some(10);
    second.avg_watch_ms = Some(4500);
    second.skip_pct = Some(0.);
    for _ in 0..2 {
        app.save(&[p.clone(), second.clone()]).await.unwrap();
    }
    let mut other = link.clone();
    other["media"] = json!("83");
    assert_eq!(write(other.clone()).await.unwrap().0["changed"], true);
    db.batch_execute(
        "UPDATE content_drafts SET revision=2;
        UPDATE reel_cuts SET template='TravelRoute',hook='video',typography='serif',
        studio_revision=7,frames=900,plan_id='private-next',draft_revision=2",
    )
    .await
    .unwrap();
    let report = read().await.unwrap().0;
    let groups = report["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 4);
    for label in ["<10s", "PhotoReveal", "photo", "unknown"] {
        assert!(groups.iter().any(|g| g["label"] == label));
    }
    let row = &groups[0];
    assert_eq!(row["posts"], 2);
    assert_eq!(row["reach"], json!({"n":1,"median":0.0}));
    assert_eq!(row["saves"], json!({"n":2,"median":5.0}));
    assert_eq!(row["shares"], json!({"n":0,"median":null}));
    assert_eq!(row["skip_pct"], json!({"n":1,"median":0.0}));
    assert_eq!(row["avg_watch_ms"], json!({"n":1,"median":4500.0}));
    assert_eq!(row["watch_ms"], json!({"n":2,"median":0.0}));
    let copy = cfg.clone();
    let agent = Agent::new(app.clone(), move || Some(copy.clone()));
    let result = agent
        .insights(Parameters(Recent {
            limit: Some(1),
            offset: None,
        }))
        .await
        .unwrap()
        .0;
    let output = serde_json::to_value(result).unwrap();
    assert_eq!(output["reel_outcomes"], report["groups"]);
    assert!(!output.to_string().contains("private-"));
    let unlink = json!({"action":"unlink","media":"81","previous":version});
    for hidden in [
        None,
        Some(Config {
            library: "hidden".into(),
            ..cfg.clone()
        }),
        Some(Config {
            trips: [2].into(),
            ..cfg.clone()
        }),
    ] {
        let scope = Extension(hidden.map(Arc::new));
        let hidden = list(State(app.clone()), scope.clone()).await.unwrap().0;
        for key in ["links", "choices", "groups"] {
            assert_eq!(hidden[key], json!([]));
        }
        assert!(
            change(
                State(app.clone()),
                scope,
                axum::Json(serde_json::from_value(unlink.clone()).unwrap())
            )
            .await
            .is_err()
        );
    }
    db.batch_execute(
        "INSERT INTO archive_sync(library,trip,offline) VALUES('private-library',2,false);
        UPDATE reel_cuts SET trip=2",
    )
    .await
    .unwrap();
    let restricted = Extension(Some(Arc::new(Config {
        trips: [2].into(),
        ..cfg.clone()
    })));
    let visible = list(State(app.clone()), restricted.clone())
        .await
        .unwrap()
        .0;
    assert_eq!(visible["links"], json!([]));
    let replacement = json!({"action":"link","media":"81","draft":"1","revision":"2",
        "choice":visible["choices"][0]["choice"]});
    assert!(matches!(
        change(
            State(app.clone()),
            restricted,
            axum::Json(serde_json::from_value(replacement).unwrap())
        )
        .await,
        Err(Error::ReelLinkConflict)
    ));
    db.batch_execute("UPDATE reel_cuts SET trip=1")
        .await
        .unwrap();
    link["revision"] = json!("2");
    link["previous"] = version.clone();
    assert!(matches!(
        write(link.clone()).await,
        Err(Error::ReelLinkConflict)
    ));
    assert_eq!(read().await.unwrap().0["links"][1]["version"], version);
    link["choice"] = report["choices"][0]["choice"].clone();
    assert_eq!(write(link.clone()).await.unwrap().0["changed"], true);
    assert_eq!(write(link.clone()).await.unwrap().0["changed"], false);
    assert!(write(unlink).await.is_err());
    let corrected = read().await.unwrap().0;
    assert_eq!(corrected["links"][0]["cut"]["studio"], "7");
    assert_eq!(corrected["groups"].as_array().unwrap().len(), 8);
    assert_eq!(
        write(json!({"action":"unlink","media":"81","previous":corrected["links"][0]["version"]}))
            .await
            .unwrap()
            .0["changed"],
        true
    );
    assert_eq!(
        read().await.unwrap().0["links"].as_array().unwrap().len(),
        1
    );
    p.account_id = "72".into();
    assert!(app.save(&[p.clone()]).await.is_err());
    assert!(
        db.query("SELECT * FROM publication_jobs", &[])
            .await
            .unwrap()
            .is_empty()
    );
    for sql in [
        "DELETE FROM archive_sync",
        "DELETE FROM content_drafts",
        "DELETE FROM profile",
    ] {
        db.batch_execute(&format!("BEGIN; {sql}")).await.unwrap();
        assert!(
            db.query("SELECT 1 FROM reel_publications", &[])
                .await
                .unwrap()
                .is_empty()
        );
        db.batch_execute("ROLLBACK").await.unwrap();
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::sync::routes().with_state(app.clone());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let export = client
        .get(format!("{url}/api/export"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        !export.contains("private-plan")
            && !export.contains("private-caption")
            && !export.contains("PhotoReveal")
    );
    client
        .post(format!("{url}/api/erase"))
        .header("X-Lightdesk", "1")
        .body("ERASE")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    server.abort();
    app.save(&[p]).await.unwrap();
    assert!(write(other).await.is_err());
    assert_eq!(read().await.unwrap().0["groups"], json!([]));
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
