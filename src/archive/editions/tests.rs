use super::super::{
    self as archive,
    tests::{db_fixture, setup_with_digest},
};
use super::*;
use axum::{Extension, body::Body, extract::Request};
use image::{RgbImage, codecs::jpeg::JpegEncoder};

fn print() -> Value {
    json!({"title":"Glacier","price_gr":19999,"terms":{"kind":"print","width_mm":100,"height_mm":80,"limit":3,"paper":"Cotton","checkout":true}})
}

#[tokio::test]
async fn demo_respects_stock() {
    let demo = example(Path(3)).await.unwrap().0;
    assert_eq!(demo["receipt"]["total_gr"], 105000);
    assert_eq!(demo["receipt"]["charged"], false);
    assert!(example(Path(4)).await.is_err());
}

#[test]
fn print_crop_and_quote_rules() {
    let design: Design = serde_json::from_value(print()).unwrap();
    assert_eq!(design.dimensions([945, 756]).unwrap().1, Some(240));
    assert!(design.dimensions([1200, 755]).is_err());
    assert!(design.dimensions([944, 1200]).is_err());
    assert!(design.handoff(0, 0, "").is_err());
    assert!(design.handoff(2, 2, "").is_err());
    let mut invalid = print();
    invalid["terms"]["limit"] = json!(0);
    assert!(
        serde_json::from_value::<Design>(invalid)
            .unwrap()
            .dimensions([1000, 1000])
            .is_err()
    );
    let mut open = print();
    open["terms"]["limit"] = Value::Null;
    open["terms"]["checkout"] = json!(false);
    let design = serde_json::from_value::<Design>(open).unwrap();
    assert_eq!(design.remaining(100), None);
    assert_eq!(design.handoff(5, 100, "").unwrap()["mode"], "quote");
    let mut dirty = print();
    dirty["terms"]["path"] = json!("private");
    assert!(serde_json::from_value::<Design>(dirty).is_err());
}

#[tokio::test]
async fn database_snapshots_editions() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let mut jpeg = vec![];
    JpegEncoder::new(&mut jpeg)
        .encode_image(&RgbImage::new(1200, 800))
        .unwrap();
    let revision = archive::renders::hash(&jpeg);
    let (dir, config) = setup_with_digest(&revision);
    let cfg = Arc::new(config);
    let (app, db, schema) = db_fixture().await;
    archive::sync(&app, cfg.clone(), 1).await.unwrap();
    assert!(matches!(
        current(cfg.clone(), 1, 1, &"a".repeat(64)).await,
        Err(Error::EditionChanged)
    ));
    let scope = || Extension(Some(cfg.clone()));
    let read = || list(State(app.clone()), scope());
    let write = |v: Value| {
        change(
            State(app.clone()),
            scope(),
            Json(serde_json::from_value(v).unwrap()),
        )
    };
    let review = |action: &str, kind: &str, target: &str, expected: &str| {
        archive::review(
            State(app.clone()),
            scope(),
            Path(1),
            Json(archive::Review {
                asset: "1".into(),
                revision: revision.clone(),
                action: action.into(),
                kind: (!kind.is_empty()).then(|| kind.into()),
                target: target.into(),
                expected: expected.into(),
            }),
        )
    };
    let upload = |bytes: Vec<u8>| {
        master::upload(
            State(app.clone()),
            scope(),
            Path((1, 1, revision.clone())),
            Request::new(Body::from(bytes)),
        )
    };
    db.execute("INSERT INTO portfolio_destinations(key,kind,url) VALUES('ice','product','https://example.org/ice')",&[]).await.unwrap();
    assert!(upload(jpeg.clone()).await.is_err());
    assert!(review("rights", "", "allowed", "unknown").await.is_ok());
    assert!(review("suggest", "portfolio", "ice", "").await.is_ok());
    assert_eq!(read().await.unwrap().0["sources"], json!([]));
    assert!(
        review("confirm", "portfolio", "ice", "suggested")
            .await
            .is_ok()
    );
    let mut draft = json!({"action":"create","asset":"1","revision":revision,"destination":"ice","design":print()});
    assert!(write(draft.clone()).await.is_err());
    let mut different = jpeg.clone();
    different[20] ^= 1;
    assert!(matches!(upload(different).await, Err(Error::Master)));
    assert_eq!(
        upload(jpeg).await.unwrap().0,
        json!({"width":1200,"height":800})
    );
    let preview =
        master::preview(State(app.clone()), scope(), Path((1, 1, revision.clone()))).await;
    assert!(preview.is_ok());
    let id = write(draft.clone()).await.unwrap().0["id"].clone();
    assert!(write(draft.clone()).await.is_err());
    let loaded = read().await.unwrap().0;
    assert_eq!(loaded["offers"][0]["state"], "draft");
    assert_eq!(loaded["offers"][0]["ppi"], 254);
    assert!(!loaded.to_string().contains("secret"));
    let hidden = Extension(Some(Arc::new(Config {
        trips: [2].into(),
        ..(*cfg).clone()
    })));
    assert_eq!(
        list(State(app.clone()), hidden.clone()).await.unwrap().0["offers"],
        json!([])
    );
    let approve = |version: &str| json!({"action":"approve","id":id,"version":version,"proof":true,"commercial":true});
    for field in ["commercial", "proof"] {
        let mut bad = approve("1");
        bad[field] = json!(false);
        assert!(write(bad).await.is_err());
    }
    let test = |version: &str| json!({"action":"test","id":id,"version":version,"quantity":2});
    assert!(write(test("1")).await.is_err());
    assert!(write(approve("1")).await.is_ok());
    assert!(write(test("1")).await.is_err());
    let result = write(test("2")).await.unwrap().0;
    assert_eq!(result["mode"], "checkout");
    assert_eq!(result["total_gr"], 39998);
    assert_eq!(result["charged"], false);
    assert!(result["summary"].as_str().unwrap().contains("399,98 PLN"));
    assert_eq!(read().await.unwrap().0["offers"][0]["remaining"], 3);
    assert!(
        change(
            State(app.clone()),
            hidden,
            Json(serde_json::from_value(test("2")).unwrap())
        )
        .await
        .is_err()
    );
    assert!(
        write(json!({"action":"pause","id":id,"version":"2"}))
            .await
            .is_ok()
    );
    assert!(write(test("3")).await.is_err());
    assert!(
        write(json!({"action":"resume","id":id,"version":"3"}))
            .await
            .is_ok()
    );
    let record = json!({"action":"record","id":id,"quantity":2,"version":"4","confirmed":true});
    let mut unconfirmed = record.clone();
    unconfirmed["confirmed"] = json!(false);
    assert!(write(unconfirmed).await.is_err());
    assert!(write(record.clone()).await.is_ok());
    assert!(write(record).await.is_err());
    assert!(write(test("5")).await.is_err());
    assert!(
        write(json!({"action":"record","id":id,"version":"5","quantity":2,"confirmed":true}))
            .await
            .is_err()
    );
    assert_eq!(read().await.unwrap().0["offers"][0]["remaining"], 1);
    assert!(review("rights", "", "blocked", "allowed").await.is_ok());
    assert_eq!(read().await.unwrap().0["offers"][0]["state"], "blocked");
    assert!(
        master::preview(State(app.clone()), scope(), Path((1, 1, revision.clone())))
            .await
            .is_err()
    );
    assert!(review("rights", "", "allowed", "blocked").await.is_ok());
    assert_eq!(read().await.unwrap().0["offers"][0]["state"], "draft");
    assert!(write(approve("6")).await.is_ok());
    assert!(
        write(json!({"action":"record","id":id,"quantity":1,"version":"7","confirmed":true}))
            .await
            .is_ok()
    );
    assert_eq!(read().await.unwrap().0["offers"][0]["state"], "sold");
    assert!(write(test("8")).await.is_err());
    assert!(review("rights", "", "blocked", "allowed").await.is_ok());
    assert!(review("rights", "", "allowed", "blocked").await.is_ok());
    assert_eq!(read().await.unwrap().0["offers"][0]["state"], "sold");
    assert_eq!(
        db.query_one("SELECT count(*) FROM portfolio_events", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );

    draft["design"]["terms"] =
        json!({"kind":"license","usage":"Web","territory":"PL","months":12,"exclusive":false});
    let license = write(draft).await.unwrap().0["id"].clone();
    assert!(
        write(
            json!({"action":"approve","id":license,"version":"1","proof":true,"commercial":true})
        )
        .await
        .is_ok()
    );
    let quote = json!({"action":"test","id":license,"version":"2","quantity":1});
    assert_eq!(write(quote.clone()).await.unwrap().0["mode"], "quote");
    assert!(
        write(json!({"action":"record","id":license,"version":"2","quantity":1,"confirmed":true}))
            .await
            .is_err()
    );
    assert!(
        archive::portfolio::change(
            State(app.clone()),
            json!({"action":"unlink","key":"ice","url":"https://example.org/ice"}).to_string()
        )
        .await
        .is_err()
    );
    std::fs::rename(&cfg.catalog, dir.path().join("offline.sqlite")).unwrap();
    assert!(matches!(write(quote).await, Err(Error::Offline)));
    assert!(
        archive::forget(State(app), scope(), Path(1), "FORGET".into())
            .await
            .is_ok()
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM editions", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
