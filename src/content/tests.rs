use super::*;
#[test]
fn separates_formats_and_missing_observations() {
    let mut a = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    a.format = "reel".into();
    a.reach = Some(100);
    a.saves = Some(2);
    a.shares = Some(1);
    a.skip_pct = Some(42.);
    a.subject = Some("old".into());
    a.boosted = None;
    let topics = BTreeMap::from([(a.media_id.clone(), "coast".into())]);
    let mut b = a.clone();
    b.reach = Some(0);
    b.skip_pct = None;
    let mut c = a.clone();
    c.format = "image".into();
    let mut paid = a.clone();
    paid.boosted = Some(true);
    let summary = insights::analyze(&[a, b, c, paid], &topics);
    assert_eq!(summary["unknown"], 3);
    assert_eq!(summary["excluded"], 1);
    let rows = summary["groups"].as_array().unwrap();
    let stats = &rows
        .iter()
        .find(|r| r["kind"] == "reel" && r["label"] == "coast")
        .unwrap()["stats"];
    assert_eq!(stats["rate_n"], 1);
    assert_eq!(stats["rate"], 30.);
    assert_eq!(stats["reach"], 50.);
    assert_eq!(stats["skip_n"], 1);
}

#[tokio::test]
async fn database_snapshots_content_erase_during_save() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, mut db, schema) = crate::archive::tests::db_fixture().await;
    let draft = || {
        serde_json::from_value(json!({"action":"add","drafts":[{
        "day":"2027-01-03","slot":"17:35","title":"Coast","caption":"","kind":"image","stage":"draft"
    }]})).unwrap()
    };
    let erase = db.transaction().await.unwrap();
    erase
        .query_one("SELECT one FROM instagram FOR UPDATE", &[])
        .await
        .unwrap();
    let saving = tokio::spawn(change(State(app.clone()), Json(draft())));
    // Let the save reach the account lock before erasure needs the calendar.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !erase
            .query_one(
                "SELECT EXISTS(SELECT FROM pg_locks
            WHERE relation='instagram'::regclass AND mode='RowShareLock'
            AND pid<>pg_backend_pid() AND pg_backend_pid()=ANY(pg_blocking_pids(pid)))",
                &[],
            )
            .await
            .unwrap()
            .get::<_, bool>(0)
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    erase
        .batch_execute(
            "DELETE FROM weekly_plans; DELETE FROM instagram;
        INSERT INTO instagram(disabled) VALUES(true)",
        )
        .await
        .unwrap();
    erase.commit().await.unwrap();
    assert!(matches!(saving.await.unwrap(), Err(Error::ContentChanged)));
    assert_eq!(
        board(State(app.clone())).await.unwrap().0["drafts"],
        json!([])
    );
    assert!(change(State(app), Json(draft())).await.is_ok());
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

#[tokio::test]
async fn database_snapshots_content() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = crate::archive::tests::db_fixture().await;
    let mut p = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    p.account_id = "71".into();
    app.save(&[p.clone()]).await.unwrap();
    let write = |v: Value| change(State(app.clone()), Json(serde_json::from_value(v).unwrap()));
    let list = || board(State(app.clone()));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode_image(&image::RgbImage::new(720, 960))
        .unwrap();
    let d = json!({"day":"2027-01-03","slot":"17:35","title":"Coast","caption":"First draft","kind":"reel","source":p.media_id,"stage":"draft"});
    for (field, val) in [
        ("kind", "upload"),
        ("slot", "25:50"),
        ("title", "  "),
        ("source", "unknown"),
        ("source", "47474747474"),
        ("stage", "queued"),
        ("jpeg", "AAAA"),
    ] {
        let mut bad = d.clone();
        bad[field] = json!(val);
        assert!(write(json!({"action":"add","drafts":[bad]})).await.is_err());
    }
    assert!(matches!(
        write(json!({"action":"add","drafts":[d,d]})).await,
        Err(Error::ContentChanged)
    ));
    assert_eq!(list().await.unwrap().0["drafts"], json!([]));
    let mut first = d.clone();
    first["jpeg"] = json!(STANDARD.encode(jpeg));
    assert!(
        write(json!({"action":"add","drafts":[first]}))
            .await
            .is_ok()
    );
    let board = list().await.unwrap().0;
    let item = &board["drafts"][0];
    assert_eq!(item["cover"], true);
    let response = covers::read(
        State(app.clone()),
        axum::extract::Path(("draft".into(), item["id"].as_str().unwrap().into())),
    )
    .await
    .unwrap();
    let image = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(image::load_from_memory(&image).unwrap().width(), 540);
    let mut edited = d.clone();
    edited["day"] = json!("2027-01-07");
    edited["stage"] = json!("ready");
    let edit = json!({"action":"edit","id":item["id"],"revision":item["revision"],"draft":edited});
    assert!(write(edit.clone()).await.is_ok());
    assert!(matches!(write(edit).await, Err(Error::ContentChanged)));
    let changed = list().await.unwrap().0;
    let new = &changed["drafts"][0];
    assert_eq!(new["day"], "2027-01-07");
    assert_eq!(new["cover"], true);
    assert_eq!(
        db.query_one("SELECT count(*) FROM publication_jobs", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    assert!(
        write(json!({"action":"remove","id":new["id"],"revision":"1"}))
            .await
            .is_err()
    );
    assert!(
        write(json!({"action":"remove","id":new["id"],"revision":new["revision"]}))
            .await
            .is_ok()
    );
    assert!(write(json!({"action":"add","drafts":[d]})).await.is_ok());
    db.batch_execute("DELETE FROM instagram").await.unwrap();
    assert_eq!(list().await.unwrap().0["drafts"], json!([]));
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
