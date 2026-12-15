use super::super::tests::db_fixture;
use super::*;
use axum::Extension;
use chrono::Utc;

fn campaign<'a>(view: &'a Value, slug: &str) -> &'a Value {
    view["campaigns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["slug"] == slug)
        .unwrap()
}

#[tokio::test]
async fn database_snapshots_interest() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = db_fixture().await;
    let write = |v: Value| {
        let state = State(app.clone());
        async move {
            change(state, v.to_string())
                .await
                .map(|response| response.0)
        }
    };
    let read = |interest: Option<String>, page| {
        list(
            State(app.clone()),
            Extension(None),
            Query(Options { interest, page }),
        )
    };
    write(json!({"action":"destination","key":"coast","kind":"contact","url":"https://example.org/coast"})).await.unwrap();
    let mut tags = vec![];
    for slug in [
        "light",
        "partner",
        "sailing",
        "photobook",
        "prints",
        "presets",
    ] {
        write(json!({"action":"campaign","destination":"coast","slug":slug,"cost_gr":0}))
            .await
            .unwrap();
        tags.push(
            campaign(&read(None, 0).await.unwrap().0, slug)["tag"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let offer = |i: usize, kind: &str| {
        json!({"action":"interest","tag":tags[i],"version":"1","kind":kind,
        "disclosed":kind=="affiliate","target":2,"fulfilment_minutes":360})
    };
    for invalid in [
        json!({"kind":"mystery"}),
        json!({"target":0}),
        json!({"fulfilment_minutes":0}),
        json!({"email":"a@example.invalid"}),
        json!({"disclosed":true}),
    ] {
        let mut v = offer(0, "workshop");
        v.as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        assert!(write(v).await.is_err());
    }
    let pilot = offer(0, "workshop");
    write(pilot.clone()).await.unwrap();
    assert!(write(pilot).await.is_err());
    assert!(
        write(json!({"action":"retire","tag":tags[0],"version":"2"}))
            .await
            .is_err()
    );
    assert!(write(offer(1, "affiliate")).await.is_err());
    let validate = |version: &str, qualified: i64, confirmed: bool| json!({"action":"validate","tag":tags[0],"version":version,"qualified":qualified,"confirmed":confirmed});
    let day = Utc::now().date_naive();
    let enquiry = |i: usize, n: usize| json!({"event_id":format!("{n:032x}"),"day":day,"kind":"enquiry","qualified":n<3,"utm_content":tags[i]});
    let import = |events: Value| write(json!({"action":"import","events":events,"consent":true}));
    let mut batch = (3..28).map(|n| enquiry(0, n)).collect::<Vec<_>>();
    batch.extend([enquiry(0,1),enquiry(1,0),
        json!({"event_id":"a".repeat(32),"day":day,"kind":"signup","utm_content":tags[0]}),
        json!({"event_id":"b".repeat(32),"day":day,"kind":"order","revenue_gr":300,"cost_gr":0,"utm_content":tags[0]})]);
    import(json!(batch)).await.unwrap();
    assert!(write(validate("2", 1, true)).await.is_err());
    assert!(write(validate("2", 2, true)).await.is_err());
    import(json!([enquiry(0, 2)])).await.unwrap();
    assert!(write(offer(1, "affiliate")).await.is_err());
    assert!(write(validate("2", 2, false)).await.is_err());
    assert!(write(validate("2", 1, true)).await.is_err());
    write(validate("2", 2, true)).await.unwrap();
    assert!(write(validate("2", 2, true)).await.is_err());
    let mut missing = offer(1, "affiliate");
    missing["disclosed"] = json!(false);
    assert!(write(missing).await.is_err());
    write(offer(1, "affiliate")).await.unwrap();
    let view = read(Some(tags[0].clone()), 0).await.unwrap().0;
    let partner = campaign(&view, "partner");
    assert!(partner["share"].as_str().unwrap().starts_with("Reklama"));
    assert!(
        partner["share"]
            .as_str()
            .unwrap()
            .ends_with(partner["url"].as_str().unwrap())
    );
    let pilot = campaign(&view, "light");
    assert!(pilot["interest"]["validated_at"].is_string());
    assert_eq!(pilot["interest"]["fulfilment_minutes"], 360);
    assert_eq!(pilot["results"]["qualified"], 2);
    assert_eq!(view["more"], true);
    let events = view["events"].as_array().unwrap();
    assert_eq!(events.len(), 25);
    assert!(
        events
            .iter()
            .all(|e| e["kind"] == "enquiry" && e["campaign"] == "light")
    );
    let tail = read(Some(tags[0].clone()), 1).await.unwrap().0;
    assert_eq!(tail["events"].as_array().unwrap().len(), 2);
    assert_eq!(tail["more"], false);
    let e = &events[0];
    write(json!({"action":"remove","event_id":e["event_id"],"version":e["version"]}))
        .await
        .unwrap();
    let view = read(None, 0).await.unwrap().0;
    assert!(campaign(&view, "light")["interest"]["validated_at"].is_null());
    assert!(write(offer(2, "sailing")).await.is_err());
    import(json!([enquiry(0, 2)])).await.unwrap();
    assert!(write(offer(2, "sailing")).await.is_err());
    write(validate("4", 2, true)).await.unwrap();
    for (i, kind) in [
        (2, "sailing"),
        (3, "book"),
        (4, "commission"),
        (5, "presets"),
    ] {
        write(offer(i, kind)).await.unwrap();
    }
    write(json!({"action":"detach","tag":tags[1],"version":"2"}))
        .await
        .unwrap();
    let view = read(Some(tags[1].clone()), 0).await.unwrap().0;
    assert_eq!(view["events"], json!([]));
    let partner = campaign(&view, "partner");
    assert_eq!(partner["results"]["qualified"], 1);
    assert!(partner["interest"].is_null());
    assert!(partner["share"].as_str().unwrap().starts_with("Reklama"));
    let mut relabel = offer(1, "book");
    relabel["version"] = json!("3");
    assert!(write(relabel).await.is_err());
    db.batch_execute("DELETE FROM instagram;INSERT INTO instagram DEFAULT VALUES")
        .await
        .unwrap();
    assert_eq!(
        db.query_one("SELECT count(*) FROM interest_offers", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
