use super::*;

async fn strategy_report(app: &App) -> Value {
    let report = serde_json::to_value(strategy::read(app).await.unwrap()).unwrap();
    assert!(serde_json::to_vec(&report).unwrap().len() <= crate::archive::agent::MAX_BYTES);
    for idea in report["ideas"].as_array().unwrap() {
        let draft: Design = serde_json::from_value(idea["design"].clone()).unwrap();
        draft.check().unwrap();
    }
    report
}

#[tokio::test]
async fn database_snapshots_strategy() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = crate::archive::tests::db_fixture().await;
    let empty = strategy_report(&app).await;
    assert_eq!(empty["ideas"], json!([]));
    assert_eq!(empty["state"], "insufficient");
    db.batch_execute(
        "INSERT INTO profile(account_id) VALUES('90000000001');
        INSERT INTO snapshots(media_id,published_at,observed_at,title,format)
        VALUES('90000000002','2022-01-03T08:30Z','2022-01-05','Tatry','reel')",
    )
    .await
    .unwrap();
    let first = strategy_report(&app).await;
    assert_eq!(first["state"], "insufficient");
    assert_eq!(
        first["ideas"][0]["design"]["variants"],
        json!(["06–09 UTC", "18–21 UTC"])
    );
    db.batch_execute(
        "INSERT INTO snapshots(media_id,published_at,observed_at,title,format)
        VALUES('90000000003','2022-01-04T13:30Z','2022-01-05','Bałtyk','reel')",
    )
    .await
    .unwrap();
    let second = strategy_report(&app).await;
    assert_eq!(second["ideas"][0]["design"]["variants"][0], "12–15 UTC");
    db.batch_execute("UPDATE snapshots SET title='Tatry'")
        .await
        .unwrap();
    assert_eq!(
        strategy_report(&app).await["ideas"][0]["design"]["factor"],
        "series"
    );
    db.batch_execute("UPDATE snapshots SET title='Jak?' WHERE media_id='90000000003'")
        .await
        .unwrap();
    assert_eq!(
        strategy_report(&app).await["ideas"][0]["design"]["factor"],
        "opening"
    );
    db.batch_execute("INSERT INTO post_topics(media_id,topic) VALUES('90000000003','Szczyty')")
        .await
        .unwrap();
    assert_eq!(
        strategy_report(&app).await["ideas"][0]["design"]["factor"],
        "series"
    );
    db.batch_execute(
        "UPDATE snapshots SET title='@hidden?'; UPDATE post_topics SET topic='https://hidden'",
    )
    .await
    .unwrap();
    let hidden = strategy_report(&app).await;
    assert!(!hidden.to_string().contains("hidden"));
    assert_eq!(
        hidden["reference"]["withheld"],
        json!(["untrusted_title", "untrusted_topic"])
    );
    assert_eq!(hidden["ideas"][0]["design"]["factor"], "timing");
    db.batch_execute(r#"WITH dates AS (
        SELECT i, date_trunc('week', (now()-interval '180 hours') AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'
            - CASE WHEN i<=3 THEN interval '7 days' ELSE interval '14 days' END AS d
        FROM generate_series(1,6)i)
        INSERT INTO snapshots(media_id,published_at,observed_at,title,format,reach,saves,boosted)
        SELECT i::text,d,d+interval '7 days','Las','reel',1000,CASE WHEN i<=3 THEN 10 ELSE 0 END,false FROM dates;
        INSERT INTO experiments(design,cohorts) VALUES(
        '{"hypothesis":"private note","factor":"presence","format":"reel","metric":"saves","variants":["private A","private B"]}',
        '{"groups":[["1","2","3"],["4","5","6"]]}')"#).await.unwrap();
    let measured = strategy_report(&app).await;
    let ideas = &measured["ideas"];
    assert_eq!(measured["state"], "observations");
    assert!(!measured.to_string().contains("private"));
    assert!(
        ideas[0]["design"]["hypothesis"]
            .as_str()
            .unwrap()
            .contains("wariant A")
    );
    assert_eq!(ideas[1]["design"]["factor"], "series");
    db.batch_execute("UPDATE snapshots SET saves=10-saves WHERE reach=1000")
        .await
        .unwrap();
    let reversed = strategy_report(&app).await;
    assert!(
        reversed["ideas"][0]["design"]["hypothesis"]
            .as_str()
            .unwrap()
            .contains("wariant B")
    );
    assert_eq!(reversed["ideas"][1]["design"]["factor"], "exif");
    db.batch_execute("UPDATE snapshots SET boosted=true WHERE media_id='1'")
        .await
        .unwrap();
    let excluded = strategy_report(&app).await;
    assert_eq!(excluded["state"], "insufficient");
    assert_eq!(excluded["ideas"].as_array().unwrap().len(), 1);
    db.batch_execute("UPDATE snapshots SET boosted=false,published_at='2024-06-01',observed_at='2024-06-02' WHERE reach=1000").await.unwrap();
    let growth = strategy_report(&app).await;
    assert!(
        growth["ideas"][0]["observation"]
            .as_str()
            .unwrap()
            .contains("Raport wzrostu")
    );
    assert_eq!(growth["ideas"][0]["design"]["factor"], "exif");
    db.batch_execute("DELETE FROM snapshots; DELETE FROM profile")
        .await
        .unwrap();
    assert_eq!(strategy_report(&app).await, empty);
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

fn design() -> Design {
    Design {
        hypothesis: "Compare opening shots".into(),
        factor: Factor::Opening,
        format: "carousel".into(),
        metric: Metric::Saves,
        variants: ["Wide".into(), "Close".into()],
    }
}

#[test]
fn keeps_zero_distinct_from_unknown_and_checks_measurement_age() {
    let mut p = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    let mut d = design();
    p.saves = Some(0);
    p.observed_at = p.published_at + Duration::hours(180);
    assert_eq!(measure(&p, &d, &[]), Ok(0.));
    p.observed_at += Duration::milliseconds(1);
    assert_eq!(measure(&p, &d, &[]), Err("window"));
    p.observed_at = p.published_at + Duration::days(7);
    p.saves = None;
    assert_eq!(measure(&p, &d, &[]), Err("metric"));
    p.saves = Some(1);
    p.boosted = None;
    assert_eq!(measure(&p, &d, &[]), Err("unknown"));
    assert!(measure(&p, &d, std::slice::from_ref(&p.media_id)).is_ok());
    p.boosted = Some(true);
    assert_eq!(
        measure(&p, &d, std::slice::from_ref(&p.media_id)),
        Err("paid")
    );
    d.metric = Metric::Watch;
    assert!(d.check().is_err());
    d.format = "reel".into();
    assert!(d.check().is_ok());
    p.format = "reel".into();
    p.boosted = Some(false);
    p.watch_ms = Some(12_500);
    p.reach = Some(5);
    assert_eq!(measure(&p, &d, &[]), Ok(2.5));
    p.reach = Some(0);
    assert_eq!(measure(&p, &d, &[]), Err("reach"));
    d.variants[1] = "wide".into();
    assert!(d.check().is_err());
}

#[test]
fn overlapping_ranges_or_missing_results_never_drive_advice() {
    let p = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    let mut rows = History::new();
    for (i, n) in [10, 11, 12, 1, 2, 10].into_iter().enumerate() {
        let mut row = p.clone();
        row.reach = Some(1000);
        row.saves = Some(n);
        rows.insert(i.to_string(), row);
    }
    let test = Test {
        id: "1".into(),
        version: "1".into(),
        created: Utc::now(),
        updated: Utc::now(),
        design: design(),
        cohorts: Cohorts {
            groups: [
                vec!["0".into(), "1".into(), "2".into()],
                vec!["3".into(), "4".into(), "5".into()],
            ],
            organic: vec![],
        },
    };
    assert!(test.result(&rows)["repeat"].is_null());
    rows.get_mut("5").unwrap().saves = Some(5);
    assert_eq!(test.result(&rows)["repeat"], 0);
    rows.remove("5");
    assert!(test.result(&rows)["repeat"].is_null());
}
