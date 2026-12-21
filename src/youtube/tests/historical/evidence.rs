use super::*;

async fn read(base: &str, path: &str) -> Value {
    let response = Client::new()
        .get(format!("{base}/api/{path}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap();
    if path.starts_with("agent/") {
        assert!(response.len() <= 12 * 1024);
    }
    serde_json::from_slice(&response).unwrap()
}

#[tokio::test]
async fn database_snapshots_historical_evidence() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = crate::archive::tests::db_fixture().await;
    let (_, _, base) = setup(&app, &db).await;
    db.batch_execute(r#"INSERT INTO profile(account_id) VALUES('99999999999');
    INSERT INTO snapshots(media_id,published_at,observed_at,title,format,hook,subject)
        SELECT (80000000000+i)::text,'2024-01-01',now(),repeat('📷',36),'image',repeat('🤿',36),repeat('🌱',36) FROM generate_series(1,2001)i;
    INSERT INTO snapshots(media_id,published_at,observed_at,title,format,duration_s,hook,skip_pct,saves)
        VALUES ('70000000001','2018-03-04','2019-01-01','Stary tytuł','reel',99,'Old',39,3),
        ('70000000001','2018-03-04',now(),'Na skraju fiordu','reel',15,'Pytanie',0,0),
        ('70000000002','2018-03-03',now(),'Sam tytuł','reel',NULL,NULL,NULL,NULL);
    INSERT INTO youtube_history(channel,scanned_at) SELECT channel,now() FROM youtube;
    INSERT INTO youtube_uploads(channel,video,ref,scan)
        SELECT channel,'Hidden_0001','local-first',1 FROM youtube
        UNION ALL SELECT channel,'Hidden_0002','local-other',1 FROM youtube;
    INSERT INTO youtube_history_jobs(channel,video,section,items,fetched,first_day,last_day)
        SELECT channel,video,section,items,now(),'2018-01-01','2026-01-01'
        FROM youtube_uploads CROSS JOIN (VALUES
          ('classification',ARRAY['SHORTS']),
          ('catalog',ARRAY['{"untrusted_title":"Na skraju fiordu","published_at":"2018-03-04T00:00:00Z","duration":"PT17S","viewCount":0}']),
          ('videos',ARRAY['{"views":0,"likes":null,"averageViewPercentage":125}']),
          ('retention',ARRAY['{"elapsedVideoTimeRatio":0.1,"audienceWatchRatio":1.25}','{"elapsedVideoTimeRatio":0.2,"audienceWatchRatio":0}'])
        ) jobs(section,items) WHERE video='Hidden_0001' OR section='retention'"#).await.unwrap();
    let ig = "agent/instagram-history?dimension=duration&metric=skip&format=reel";
    let strategy = "agent/editorial-strategy";
    let initial = read(&base, strategy).await;
    for _ in 0..2 {
        assert_eq!(read(&base, "experiments/strategy").await, initial);
    }
    assert_eq!(
        db.query_one("SELECT count(*) FROM agent_reads", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        1
    );
    assert_eq!(initial["youtube"]["views"], 0);
    assert_eq!(initial["youtube"]["video_ref"], "local-first");
    assert!(!initial.to_string().contains("Hidden_"));
    let error = Client::new()
        .get(format!("{base}/api/{strategy}?publish=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(error.status(), 400);
    let error = Client::new()
        .post(format!("{base}/api/{strategy}"))
        .send()
        .await
        .unwrap();
    assert_eq!(error.status(), 405);
    let posts = read(&base, ig).await;
    assert_eq!(posts["summary"]["count"], 2);
    assert_eq!(posts["coverage"]["duration_s"], 1);
    assert_eq!(posts["rows"][0]["untrusted_group"], "1–15 s");
    assert_eq!(posts["rows"][0]["value"], 0.);
    assert_eq!(posts["rows"][0]["confirmed_video_ref"], "local-first");
    assert!(posts["rows"][1]["value"].is_null());
    let panel = read(&base, "analysis?year=0&dimension=hook&metric=saves").await;
    assert_eq!(panel["summary"]["count"], 2003);
    assert_eq!(panel["rows"][0]["group"], "Pytanie");
    let page = read(&base, "agent/instagram-history?limit=20").await;
    assert_eq!(page["next_offset"], page["rows"].as_array().unwrap().len());
    assert!(page["next_offset"].as_u64().unwrap() < 20);
    let tail = read(&base, "agent/instagram-history?offset=2001").await;
    assert_eq!(tail["rows"].as_array().unwrap().len(), 2);
    assert!(tail["next_offset"].is_null());
    db.batch_execute(
        "INSERT INTO post_topics(media_id,topic) VALUES('70000000001','Rejs z @kapitan');
        UPDATE snapshots SET hook='Start @kapitan' WHERE media_id='70000000001'",
    )
    .await
    .unwrap();
    for dimension in ["topic", "hook"] {
        let path = format!("agent/instagram-history?dimension={dimension}&format=reel&metric=skip");
        let data = read(&base, &path).await;
        assert_eq!(data["coverage"][dimension], 1);
        assert!(!data.to_string().contains("kapitan"));
        let rows = &data["rows"];
        assert_eq!(
            rows[0]["withheld"],
            json!(["untrusted_topic", "untrusted_hook", "untrusted_group"])
        );
        assert_eq!(rows[1]["withheld"], json!([]));
        for field in ["untrusted_topic", "untrusted_hook", "untrusted_group"] {
            assert!(rows[0][field].is_null() && rows[1][field].is_null());
        }
    }

    let videos = "agent/youtube-history?section=videos&video_ref=local-first";
    let measurements = read(&base, videos).await;
    assert_eq!(measurements["rows"][0]["views"], 0);
    assert!(measurements["rows"][0]["likes"].is_null());
    assert_eq!(measurements["rows"][0]["averageViewPercentage"], 125);
    let curve = "agent/youtube-history?section=retention&video_ref=local-first&limit=1";
    let first = read(&base, curve).await;
    assert_eq!(first["rows"][0]["audienceWatchRatio"], 1.25);
    assert_eq!(first["rows"][0]["requested_start"], "2018-01-01");
    let next = format!("{curve}&cursor={}", first["next_cursor"].as_str().unwrap());
    assert_eq!(read(&base, &next).await["rows"][0]["audienceWatchRatio"], 0);
    assert_eq!(
        read(&base, &next.replace("local-first", "local-other")).await["state"],
        "changed"
    );
    db.batch_execute("UPDATE youtube SET agents=false")
        .await
        .unwrap();
    assert!(read(&base, ig).await["rows"][0]["confirmed_video_ref"].is_null());
    assert_eq!(read(&base, videos).await["state"], "private");
    let private = read(&base, strategy).await;
    assert_eq!(read(&base, "experiments/strategy").await, private);
    assert!(private["youtube"].is_null());
    assert_eq!(private["ideas"], initial["ideas"]);
    let operator = "youtube/history?section=videos&video_ref=local-first";
    assert_eq!(read(&base, operator).await, measurements);
    db.batch_execute("UPDATE youtube SET agents=true; UPDATE youtube_history_jobs SET fetched=now()-interval '29 days'").await.unwrap();
    assert_eq!(read(&base, operator).await["rows"], json!([]));
    assert!(read(&base, strategy).await["youtube"].is_null());
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM agent_reads WHERE tool='editorial_strategy' AND result_count=1",
            &[]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        3
    );
    assert!(read(&base, ig).await["rows"][0]["confirmed_video_ref"].is_null());
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM agent_reads WHERE tool='instagram_history'",
            &[]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        7
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
