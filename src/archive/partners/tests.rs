use super::super::{
    self as archive,
    tests::{db_fixture, setup_with_digest},
};
use super::*;
use axum::Extension;
use std::sync::Arc;

fn details() -> Value {
    json!({"organization":"Coast Studio","fit":"Photo journal for your upcoming regatta.",
    "offer":"Three photographs","rights":"Non-exclusive, web, 12 months","stage":"qualified",
    "follow_up":"2025-01-03","deadline":"2025-01-05"})
}

#[test]
fn rejects_private_fields_and_invalid_workflow() {
    for patch in [
        json!({"phone":"private"}),
        json!({"fit":"test@example.org"}),
        json!({"rights":""}),
        json!({"stage":"sent"}),
        json!({"organization":"two\nlines"}),
        json!({"follow_up":"2025-01-06"}),
    ] {
        let mut d = details();
        d.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(!serde_json::from_value::<Details>(d).is_ok_and(|v| v.valid()));
    }
    assert!(kit::example().contains("DANE FIKCYJNE"));
}

#[tokio::test]
async fn database_snapshots_partners() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = db_fixture().await;
    let mut jpeg = vec![];
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode_image(&image::RgbImage::new(32, 32))
        .unwrap();
    let revision = archive::renders::hash(&jpeg);
    let (_dir, cfg) = setup_with_digest(&revision);
    let cfg = Arc::new(cfg);
    let read = || list(State(app.clone()));
    let write = |v: Value| {
        let state = State(app.clone());
        let scope = Extension(Some(cfg.clone()));
        async move {
            change(state, scope, v.to_string())
                .await
                .map(|response| response.0)
        }
    };
    let event = "b".repeat(32);
    let create = json!({"action":"create","details":details(),"enquiry":event});
    assert!(write(create.clone()).await.is_err());
    let events = json!({"action":"import","consent":true,"events":[
        {"event_id":event,"day":"2025-01-01","kind":"enquiry","qualified":true},
        {"event_id":"c".repeat(32),"day":"2025-01-01","kind":"enquiry","qualified":false}
    ]});
    assert!(
        archive::portfolio::change(State(app.clone()), events.to_string())
            .await
            .is_ok()
    );
    assert_eq!(
        read().await.unwrap().0["sources"].as_array().unwrap().len(),
        1
    );
    let id = write(create.clone()).await.unwrap()["id"].clone();
    assert!(write(create).await.is_err());
    let view = read().await.unwrap().0;
    assert_eq!(view["sources"], json!([]));
    let lead = &view["leads"][0];
    assert_eq!(lead["due"], true);
    assert!(lead["draft"].as_str().unwrap().contains("Coast Studio"));
    let plain = json!({"id":id,"version":"1","message":lead["draft"]});
    let preview = |proposal: &Value| write(json!({"action":"preview","proposal":proposal}));
    let approve = |proposal: &Value, key: &Value| json!({"action":"approve","confirmed":true,"commercial":true,"expected":key,"proposal":proposal});
    let text = preview(&plain).await.unwrap();
    assert_eq!(text["format"], "txt");
    assert_eq!(text["approved"], false);
    assert!(!text["content"].as_str().unwrap().contains("2025-01-03"));
    let key = &text["fingerprint"];
    for field in ["commercial", "confirmed"] {
        let mut bad = approve(&plain, key);
        bad[field] = json!(false);
        assert!(write(bad).await.is_err());
    }
    let mut modified = plain.clone();
    modified["message"] = json!("Changed");
    assert!(write(approve(&modified, key)).await.is_err());
    assert_eq!(write(approve(&plain, key)).await.unwrap()["approved"], true);
    assert!(write(approve(&plain, key)).await.is_err());
    archive::sync(&app, cfg.clone(), 1).await.unwrap();
    db.batch_execute("INSERT INTO portfolio_destinations(key,kind,url) VALUES('sea','gallery','https://example.org/sea');
        INSERT INTO archive_links SELECT library,asset,revision,'portfolio','sea','confirmed' FROM archive_assets WHERE asset=1;
        UPDATE archive_assets SET rights='allowed' WHERE asset=1;").await.unwrap();
    db.execute("INSERT INTO edition_masters SELECT library,trip,asset,revision,32,32,$1 FROM archive_assets WHERE asset=1",&[&jpeg]).await.unwrap();
    let image = json!({"trip":"1","asset":"1","destination":"sea","revision":revision});
    let proposal = json!({"id":id,"version":"2","message":"<script> & hello","kit":{"handle":"studio","images":[image]}});
    let mut post = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    post.account_id = "42".into();
    app.save(&[post]).await.unwrap();
    assert!(read().await.unwrap().0["metrics"].is_null());
    assert!(preview(&proposal).await.is_err());
    db.batch_execute("INSERT INTO daily_reach VALUES(now()-interval '3 days',100),(now()-interval '2 days',201),(now()-interval '35 days',9000);
        INSERT INTO account_history VALUES(now(),3410);").await.unwrap();
    let stats = read().await.unwrap().0;
    assert_eq!(stats["metrics"]["days"], 2);
    assert_eq!(stats["metrics"]["median"], 150.5);
    assert_eq!(stats["metrics"]["followers"], 3410);
    let mut duplicate = proposal.clone();
    duplicate["kit"]["images"] = json!([image, image]);
    assert!(preview(&duplicate).await.is_err());
    assert!(
        change(
            State(app.clone()),
            Extension(None),
            json!({"action":"preview","proposal":proposal}).to_string()
        )
        .await
        .is_err()
    );
    let result = preview(&proposal).await.unwrap();
    let html = result["content"].as_str().unwrap();
    assert!(html.contains("&lt;script&gt; &amp; hello"));
    assert!(html.contains("data:image/jpeg;base64,"));
    assert!(html.contains("150,5"));
    for secret in [
        "<script>",
        &event,
        &cfg.library,
        "secret/final.jpg",
        "2025-01-03",
        "https://example.org/sea",
    ] {
        assert!(!html.contains(secret));
    }
    let handoff = approve(&proposal, &result["fingerprint"]);
    db.batch_execute("UPDATE daily_reach SET reach=700")
        .await
        .unwrap();
    assert!(write(handoff).await.is_err());
    let handoff = approve(&proposal, &preview(&proposal).await.unwrap()["fingerprint"]);
    db.batch_execute("UPDATE archive_assets SET rights='blocked', rights_version=rights_version+1")
        .await
        .unwrap();
    assert!(write(handoff.clone()).await.is_err());
    db.batch_execute("UPDATE archive_assets SET rights='allowed', rights_version=rights_version+1")
        .await
        .unwrap();
    assert!(write(handoff).await.is_err());
    let result = preview(&proposal).await.unwrap();
    let handoff = approve(&proposal, &result["fingerprint"]);
    assert_eq!(
        write(handoff.clone()).await.unwrap()["content"],
        result["content"]
    );
    assert!(write(handoff).await.is_err());
    db.batch_execute("DELETE FROM portfolio_events")
        .await
        .unwrap();
    assert!(read().await.unwrap().0["leads"][0]["enquiry"].is_null());
    let mut closed = details();
    closed["stage"] = json!("won");
    let edit = json!({"action":"edit","id":id,"version":"3","details":closed});
    write(edit.clone()).await.unwrap();
    assert!(write(edit).await.is_err());
    let view = read().await.unwrap().0;
    assert_eq!(view["leads"][0]["due"], false);
    assert!(view["leads"][0]["last_approval"].is_null());
    let mut closed = plain;
    closed["version"] = json!("4");
    assert!(preview(&closed).await.is_err());
    write(json!({"action":"remove","id":id,"version":"4"}))
        .await
        .unwrap();
    write(json!({"action":"create","details":details()}))
        .await
        .unwrap();
    db.batch_execute("DELETE FROM instagram;INSERT INTO instagram DEFAULT VALUES")
        .await
        .unwrap();
    assert_eq!(read().await.unwrap().0["leads"], json!([]));
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
