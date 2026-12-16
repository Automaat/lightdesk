use super::super::{Config, tests::db_fixture};
use super::*;
use axum::Extension;
use chrono::Utc;
use std::sync::Arc;

#[test]
fn accepts_only_clean_links_and_anonymous_events() {
    for raw in [
        "http://example.org",
        "https://127.0.0.1/p",
        "https://user:pw@example.org",
        "https://example.org/a/../b",
        "https://example.org/?id=123",
        "https://example.org/#token",
        "https://example.org/a%20b",
        "file:///private",
    ] {
        assert!(public_url(raw).is_err(), "{raw}");
    }
    assert!(public_url("https://example.org/pl/trips/glacier").is_ok());
    let today = Utc::now().date_naive();
    let mut e = json!({"event_id":"a".repeat(32),"day":today,"kind":"signup"});
    e["email"] = json!("test@example.invalid");
    assert!(serde_json::from_value::<events::Event>(e).is_err());
    assert!(effort(1, Some(0)).is_err());
    assert!(effort(-1, None).is_err());
}

#[tokio::test]
async fn database_snapshots_portfolio() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = db_fixture().await;
    let write = |v: Value| change(State(app.clone()), v.to_string());
    let read = || {
        list(
            State(app.clone()),
            Extension(None),
            Query(Options::default()),
        )
    };
    let destination = json!({"action":"destination","key":"ice","kind":"gallery","url":"https://example.org/pl/trips/glacier"});
    assert!(write(destination.clone()).await.is_ok());
    assert!(write(destination).await.is_err());
    let mut campaign = json!({"action":"campaign","destination":"ice","slug":"ice-winter","post":"12345","minutes":null,"cost_gr":127});
    assert!(write(campaign.clone()).await.is_err());
    let mut post = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    post.account_id = "42".into();
    post.media_id = "12345".into();
    app.save(&[post]).await.unwrap();
    assert!(write(campaign.clone()).await.is_ok());
    campaign["post"] = Value::Null;
    assert!(write(campaign).await.is_err());
    let view = read().await.unwrap().0;
    let link = &view["campaigns"][0];
    let tag = link["tag"].as_str().unwrap();
    assert_eq!(tag.len(), 32);
    assert_eq!(
        link["url"],
        format!(
            "https://example.org/pl/trips/glacier?utm_source=instagram&utm_medium=social&utm_campaign=ice-winter&utm_content={tag}"
        )
    );
    assert!(link["hourly_gr"].is_null());
    db.batch_execute("INSERT INTO archive_sync(library,trip,offline) VALUES('lib',1,false);
        INSERT INTO archive_assets(library,trip,asset,revision,kind,duration_ms,labels,edits) VALUES('lib',1,5,'r','photo',0,'{}','{}');
        INSERT INTO archive_links VALUES('lib',5,'r','portfolio','ice','confirmed')").await.unwrap();
    let scoped = |trip| {
        list(
            State(app.clone()),
            Extension(Some(Arc::new(Config {
                library: "lib".into(),
                catalog: "unused".into(),
                trips: [trip].into(),
            }))),
            Query(Options::default()),
        )
    };
    assert_eq!(scoped(1).await.unwrap().0["destinations"][0]["matches"], 1);
    assert_eq!(scoped(2).await.unwrap().0["destinations"][0]["matches"], 0);
    db.batch_execute("UPDATE archive_assets SET revision='next'")
        .await
        .unwrap();
    assert_eq!(scoped(1).await.unwrap().0["destinations"][0]["matches"], 0);

    let day = Utc::now().date_naive();
    let batch = json!([
        {"event_id":"1".repeat(32),"day":day,"kind":"order","revenue_gr":10001,"cost_gr":300,"utm_content":tag},
        {"event_id":"2".repeat(32),"day":day,"kind":"enquiry","qualified":true,"utm_content":tag},
        {"event_id":"3".repeat(32),"day":day,"kind":"signup"},
        {"event_id":"4".repeat(32),"day":day,"kind":"enquiry","qualified":false,"utm_content":"f".repeat(32)},
        {"event_id":"5".repeat(32),"day":"2001-01-02","kind":"order","revenue_gr":111,"cost_gr":9,"utm_content":tag}
    ]);
    let preview = write(json!({"action":"preview","events":batch}))
        .await
        .unwrap()
        .0;
    assert_eq!(preview["unknown"], 3);
    assert_eq!(preview["added"], 5);
    assert_eq!(preview["results"]["cost_gr"], 309);
    assert_eq!(preview["results"]["qualified"], 1);
    assert!(
        write(json!({"action":"import","events":batch,"consent":false}))
            .await
            .is_err()
    );
    let import = |v: Value| write(json!({"action":"import","events":v,"consent":true}));
    for invalid in [
        json!({"event_id":"raw-name"}),
        json!({"day":"2099-12-01"}),
        json!({"kind":"purchase"}),
        json!({"cost_gr":-1}),
        json!({"revenue_gr":0.1}),
        json!({"note":"private"}),
        json!({"utm_content":"unknown@example.invalid"}),
    ] {
        let mut bad = batch.clone();
        bad[0]
            .as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        assert!(import(bad).await.is_err());
    }
    assert!(import(json!([batch[0], batch[0]])).await.is_err());
    assert_eq!(read().await.unwrap().0["events"], json!([]));
    assert_eq!(import(batch.clone()).await.unwrap().0["added"], 5);
    assert_eq!(import(batch.clone()).await.unwrap().0["unchanged"], 5);
    let digest: String = db
        .query_one(
            "SELECT encode(sha256(convert_to($1,'UTF8')),'hex')",
            &[&tag],
        )
        .await
        .unwrap()
        .get(0);
    let mut report = json!({"as_of":day,"rows":[{"day":day,"ig":1,"page":"contact","views":10,"clicks":3}],
        "campaigns":{"partial":false,"rows":[{"digest":digest,"views":5,"clicks":2},{"digest":"b".repeat(64),"views":3,"clicks":0}]}});
    let cached = crate::traffic::test_cache(&app, report.clone())
        .await
        .unwrap();
    assert!(!cached.contains(&"b".repeat(64)));
    db.execute("INSERT INTO growth_feed(traffic) VALUES($1)", &[&cached])
        .await
        .unwrap();
    let result = read().await.unwrap().0;
    let recent = &result["campaigns"][0]["last_28d"];
    assert_eq!(recent["views"], 5);
    assert_eq!(recent["email_clicks"], 2);
    assert_eq!(recent["enquiries"], 1);
    assert_eq!(recent["qualified"], 1);
    assert_eq!(recent["orders"], 1);
    let brief = serde_json::to_value(crate::growth::brief(&app).await.unwrap()).unwrap();
    assert_eq!(&brief["campaigns_28d"][0], recent);
    assert!(recent["untrusted_title"].is_string());
    assert!(!brief.to_string().contains(tag));
    assert!(!brief.to_string().contains(&digest));
    report["campaigns"]["rows"] = json!([]);
    for partial in [true, false] {
        report["campaigns"]["partial"] = json!(partial);
        let cached = crate::traffic::test_cache(&app, report.clone())
            .await
            .unwrap();
        db.execute("UPDATE growth_feed SET traffic=$1", &[&cached])
            .await
            .unwrap();
        let result = read().await.unwrap().0;
        let recent = &result["campaigns"][0]["last_28d"];
        if partial {
            assert!(recent.is_null())
        } else {
            assert_eq!(recent["views"], 0)
        }
    }
    let mut conflict = json!([batch[2], batch[0]]);
    conflict[0]["event_id"] = json!("6".repeat(32));
    conflict[1]["cost_gr"] = json!(0);
    assert!(matches!(
        import(conflict).await,
        Err(Error::PortfolioConflict)
    ));
    let effort =
        json!({"action":"effort","tag":tag,"version":link["version"],"minutes":90,"cost_gr":127});
    assert!(write(effort.clone()).await.is_ok());
    assert!(write(effort).await.is_err());
    let report = read().await.unwrap().0;
    assert_eq!(
        report["total"],
        json!({"enquiries":2,"qualified":1,"signups":1,"orders":2,"revenue_gr":10112,"cost_gr":436})
    );
    assert_eq!(report["unknown"]["revenue_gr"], 111);
    assert_eq!(report["campaigns"][0]["hourly_gr"], 6667);
    assert_eq!(report["campaigns"][0]["results"]["cost_gr"], 427);
    assert_eq!(report["campaigns"][0]["url"], link["url"]);
    assert_eq!(report["events"].as_array().unwrap().len(), 5);
    assert!(
        write(json!({"action":"retire","tag":tag,"version":"2"}))
            .await
            .is_err()
    );
    let e = &report["events"][0];
    let remove = json!({"action":"remove","event_id":e["event_id"],"version":e["version"]});
    assert!(write(remove.clone()).await.is_ok());
    assert!(write(remove).await.is_err());
    let signups = (1..=1000)
        .map(|id| {
            json!({
                "event_id":format!("{id:032x}"),"day":day,"kind":"signup"
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(import(json!(signups)).await.unwrap().0["added"], 1000);
    let last = list(
        State(app.clone()),
        Extension(None),
        Query(Options {
            page: 40,
            ..Options::default()
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(last["more"], false);
    assert_eq!(last["events"].as_array().unwrap().len(), 4);
    db.batch_execute("DELETE FROM instagram;INSERT INTO instagram DEFAULT VALUES")
        .await
        .unwrap();
    let empty = read().await.unwrap().0;
    for key in ["events", "destinations", "campaigns"] {
        assert_eq!(empty[key], json!([]))
    }
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
