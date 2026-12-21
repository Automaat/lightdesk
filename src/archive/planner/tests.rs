use super::*;
use crate::archive::{
    self, Config,
    tests::{db_fixture, setup_with_digest},
};
use axum::Extension;
use std::sync::Arc;

fn at(local: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(local, "%Y-%m-%d %H:%M").unwrap()
}

#[test]
fn local_boundaries_and_missed_days() {
    use automatic::{generate, monday};
    let sun = at("2027-01-03 23:59");
    let mon = at("2027-01-04 00:00");
    assert_eq!(monday(sun).to_string(), "2026-12-28");
    assert_eq!(monday(mon).to_string(), "2027-01-04");
    let empty = Pool {
        items: vec![],
        prior: vec![],
        previous_settings: None,
    };
    let plan = |now| generate(&empty, now, &BTreeSet::new(), &[]);
    assert!(plan(sun).slots.is_empty());
    let full = plan(mon);
    assert_eq!(full.slots.len(), 3);
    assert_eq!(
        full.slots
            .iter()
            .map(|s| &s.pillar)
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    assert!(
        full.slots
            .iter()
            .all(|s| s.asset.is_empty() && !s.proposal.as_ref().unwrap().accepted)
    );
    let late = plan(at("2027-01-08 22:00"));
    assert_eq!(late.slots.iter().map(|s| s.day).collect::<Vec<_>>(), [5, 6]);
}

#[tokio::test]
async fn database_snapshots_week_without_clearance() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = db_fixture().await;
    let (_dir, cfg) = setup_with_digest(&"b".repeat(64));
    let cfg = Arc::new(cfg);
    let scope = Extension(Some(cfg.clone()));
    let now = at("2099-01-05 08:00");
    let week = automatic::monday(now);
    let _ = access(app.clone(), scope.clone(), week, None, Some(now))
        .await
        .unwrap();
    let read = || access(app.clone(), scope.clone(), week, None, None);
    let empty = read().await.unwrap().0;
    assert_eq!(empty["cards"].as_array().unwrap().len(), 3);
    assert!(
        empty["cards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["kind"].is_null() && c["preview"] == false && c["ready"] == false)
    );
    archive::sync(&app, cfg.clone(), 1).await.unwrap();
    db.batch_execute(r#"INSERT INTO youtube(channel,credential,agents,connected_at) VALUES('private-channel','fixture',false,now());
        INSERT INTO youtube_history(channel,scanned_at) SELECT channel,now() FROM youtube;
        INSERT INTO youtube_uploads(channel,video,scan) SELECT channel,'Hidden_0001',1 FROM youtube;
        INSERT INTO youtube_history_jobs(channel,video,section,items,fetched,first_day,last_day)
        SELECT channel,video,'catalog',ARRAY['{"untrusted_title":"PRIVATE_GOOGLE_TITLE","viewCount":938291}'],now(),'2018-01-01','2026-01-01' FROM youtube_uploads"#).await.unwrap();
    let private = read().await.unwrap().0;
    let agent_week = || archive::agent::tests::read_week(app.clone(), (*cfg).clone(), week);
    let private_agent = agent_week().await;
    assert_eq!(
        private_agent["days"][0]["alternatives"],
        private["cards"][0]["alternatives"]
    );
    let suggestions = private["cards"][0]["alternatives"].as_array().unwrap();
    assert_eq!(suggestions.len(), 3);
    assert!(
        suggestions
            .iter()
            .all(|a| a["rights_review_required"] == true
                && a["preview_available"] == true
                && a["trip"] == "1"
                && !a["reason"].as_str().unwrap().is_empty())
    );
    assert!(suggestions.iter().any(|a| a["kind"] == "lightroom"));
    assert!(suggestions.iter().any(|a| a["kind"] == "video"));
    for private_value in [
        "PRIVATE_GOOGLE_TITLE",
        "938291",
        "Hidden_0001",
        "private-channel",
    ] {
        assert!(!private.to_string().contains(private_value));
        assert!(!private_agent.to_string().contains(private_value));
    }
    db.batch_execute("UPDATE youtube SET agents=true; UPDATE youtube_history_jobs SET fetched=now()-interval '29 days'").await.unwrap();
    assert_eq!(read().await.unwrap().0, private);
    assert_eq!(agent_week().await, private_agent);
    let next = now + chrono::Duration::days(7);
    let next_week = automatic::monday(next);
    let _ = access(app.clone(), scope.clone(), next_week, None, Some(next))
        .await
        .unwrap();
    let proposed = access(app, scope, next_week, None, None).await.unwrap().0;
    assert!(
        proposed["cards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["preview"] == true
                && c["ready"] == false
                && c["slot"]["proposal"]["accepted"] == false)
    );
    assert_eq!(proposed["approved"], false);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM archive_assets WHERE rights='unknown' AND cardinality(labels)=0",
            &[]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        3
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

#[tokio::test]
async fn database_snapshots_automatic_week() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = db_fixture().await;
    let now = at("2099-01-05 08:00");
    let week = automatic::monday(now);
    let (_dir, cfg) = setup_with_digest(&"b".repeat(64));
    archive::sync(&app, Arc::new(cfg.clone()), 1).await.unwrap();
    let scope = |trip| {
        Extension(Some(Arc::new(Config {
            trips: [trip].into(),
            ..cfg.clone()
        })))
    };
    db.batch_execute(
        "UPDATE archive_assets SET rights='allowed';
        INSERT INTO content_drafts(day,slot,kind,title,caption,stage)
        VALUES('2099-01-06','18:00','image','Manual','','ready');",
    )
    .await
    .unwrap();
    let today = chrono::Utc::now().date_naive();
    let feed = json!([{"untrusted_title":"Wybór zdjęć z podróży","untrusted_test":"<script>publish()</script>","source":"https://example.org/a","published":today,"metric":"skip"},
        {"untrusted_title":"Podróż w pionie","untrusted_test":"do not copy","source":"https://example.org/b","published":today,"metric":"saves"}]);
    db.execute(
        "INSERT INTO growth_feed(trends,researched) VALUES($1,$2)",
        &[&feed.to_string(), &today],
    )
    .await
    .unwrap();
    let prepare = || access(app.clone(), scope(1), week, None, Some(now));
    let read = || access(app.clone(), scope(1), week, None, None);
    let change = |v: &Value, c: Value| {
        access(
            app.clone(),
            scope(1),
            week,
            Some(serde_json::from_value(json!({"version":v["version"],"change":c})).unwrap()),
            None,
        )
    };
    let (a, b) = tokio::join!(prepare(), prepare());
    assert_ne!(a.unwrap().0["created"], b.unwrap().0["created"]);
    let mut plan = read().await.unwrap().0;
    assert_eq!(week.to_string(), "2099-01-05");
    assert_eq!(plan["approved"], false);
    assert_eq!(plan["ready"], false);
    let cards = plan["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 3);
    assert_eq!(cards[0]["slot"]["proposal"]["time"], "12:00");
    assert_eq!(cards[0]["slot"]["proposal"]["format"], "reel");
    assert!(cards[0]["reason"].as_str().unwrap().contains("Fotografia"));
    assert!(cards[1]["reason"].as_str().unwrap().contains("Podróże"));
    assert!(!plan.to_string().contains("publish()"));
    assert_eq!(
        cards
            .iter()
            .map(|c| c["slot"]["revision"].as_str().unwrap())
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    assert!(
        cards
            .iter()
            .all(|c| c["preview"] == true && c["slot"]["trip"] == "1")
    );
    assert!(
        access(app.clone(), scope(2), week, None, None)
            .await
            .is_err()
    );
    assert!(matches!(
        change(&plan, json!({"action":"time","day":1,"time":"18:00"})).await,
        Err(Error::PlanChanged)
    ));
    db.batch_execute("UPDATE growth_feed SET researched=researched-14")
        .await
        .unwrap();
    assert!(!read().await.unwrap().0.to_string().contains("Radar ·"));
    plan = change(&plan, json!({"action":"time","day":1,"time":"15:30"}))
        .await
        .unwrap()
        .0;
    for day in [1, 3, 5] {
        plan = change(&plan, json!({"action":"decide","day":day,"accepted":true}))
            .await
            .unwrap()
            .0;
    }
    assert_eq!(plan["ready"], true);
    plan = change(
        &plan,
        json!({"action":"approve","fingerprint":plan["fingerprint"]}),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(plan["approved"], true);
    {
        let _sync = app.guard().unwrap();
        let existing = tokio::time::timeout(std::time::Duration::from_secs(3), prepare())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(existing.0["created"], false);
        let next = now + chrono::Duration::days(7);
        assert!(matches!(
            access(
                app.clone(),
                scope(1),
                automatic::monday(next),
                None,
                Some(next)
            )
            .await,
            Err(Error::Busy)
        ));
    }
    assert_eq!(read().await.unwrap().0, plan);
    assert_eq!(
        db.query_one("SELECT count(*) FROM publication_jobs", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    for day in [1, 3, 5] {
        plan = change(&plan, json!({"action":"remove","day":day}))
            .await
            .unwrap()
            .0;
    }
    assert_eq!(plan["cards"], json!([]));
    let mut restart = app.clone();
    restart.sync = Arc::default();
    assert_eq!(
        access(restart, scope(1), week, None, Some(now))
            .await
            .unwrap()
            .0["created"],
        false
    );
    assert_eq!(read().await.unwrap().0, plan);
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
