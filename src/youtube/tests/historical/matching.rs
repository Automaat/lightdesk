use super::*;

#[tokio::test]
async fn database_snapshots_historical_matches() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, db, schema) = crate::archive::tests::db_fixture().await;
    let (_, _, base) = setup(&app, &db).await;
    db.batch_execute("INSERT INTO profile(account_id) VALUES('99999999999');
        INSERT INTO youtube_history(channel,scanned_at) SELECT channel,now() FROM youtube;
        INSERT INTO youtube_uploads(channel,video,scan)
          SELECT channel,'Hidden_'||lpad(i::text,4,'0'),1 FROM youtube CROSS JOIN generate_series(1,6)i;
        INSERT INTO youtube_history_jobs(channel,video,section,items,fetched)
          SELECT channel,video,'classification',ARRAY[CASE WHEN video='Hidden_0006' THEN 'VIDEO_ON_DEMAND' ELSE 'SHORTS' END],now() FROM youtube_uploads
          UNION ALL SELECT channel,video,'catalog',ARRAY[json_build_object(
            'untrusted_title',(ARRAY['Północne światło Islandii','Dolina we mgle','Dolina we mgle','Most kolejowy','Na nartach','Zupełnie inny film'])[right(video,1)::int],
            'published_at','2021-01-02T03:00:00Z','visibility','unlisted')::text],now() FROM youtube_uploads;
        INSERT INTO snapshots(media_id,observed_at,published_at,format,title)
        SELECT '6123456789'||n,now(),'2021-01-02T05:30:00Z',CASE WHEN n=7 THEN 'image' ELSE 'reel' END,t
        FROM unnest(ARRAY['Północne światło Islandii','Dolina we mgle','Most kolejowy','Most kolejowy','Wiosenne kwiaty','Zupełnie inny film','Na nartach','https://youtu.be/Hidden_0001']) WITH ORDINALITY AS p(t,n);
        INSERT INTO snapshots(media_id,observed_at,published_at,format,title)
        VALUES ('61234567891','2021-01-03','2021-01-02','reel','Most kolejowy')").await.unwrap();
    let client = Client::new();
    let status = || async {
        client
            .get(format!("{base}/api/youtube"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()["matches"]
            .clone()
    };
    let decide = |board: &Value, pair: &Value, reject: bool| {
        client.post(format!("{base}/api/youtube/match")).json(&json!({
        "video_ref":pair["video_ref"],"post_ref":pair["post_ref"],"revision":board["revision"],"reject":reject}))
    };
    let first = status().await;
    for private in ["Hidden_", "6123456789", CHANNEL, "youtu.be", "99999999999"] {
        assert!(!first.to_string().contains(private));
    }
    assert_eq!(first["confirmed"].as_array().unwrap().len(), 1);
    assert_eq!(first["confirmed"][0]["source"], "automatic");
    assert_eq!(first["suggested"].as_array().unwrap().len(), 4);
    let automatic = &first["confirmed"][0];
    let history = async || {
        client
            .get(format!(
                "{base}/api/agent/instagram-history?dimension=hook&metric=skip"
            ))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let instagram = history().await;
    assert_eq!(instagram["summary"]["count"], 8);
    assert_eq!(instagram["coverage"]["hook"], 0);
    assert_eq!(instagram["summary"]["n"], 0);
    assert!(!instagram.to_string().contains("Hidden_"));
    let linked: Vec<_> = instagram["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| !r["confirmed_video_ref"].is_null())
        .collect();
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0]["confirmed_video_ref"], automatic["video_ref"]);
    for key in ["untrusted_topic", "untrusted_hook", "duration_s", "value"] {
        assert!(linked[0][key].is_null())
    }
    db.batch_execute(
        "UPDATE snapshots SET title='Północne światło Islandii 🌫️🌫️🌫️🌫️🌫️🌫️ Część 2'
        WHERE media_id='61234567891' AND observed_at>'2021-01-03'",
    )
    .await
    .unwrap();
    let truncated = status().await;
    assert_eq!(truncated["confirmed"], json!([]));
    assert!(
        history().await["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["confirmed_video_ref"].is_null())
    );
    assert!(
        truncated["suggested"]
            .as_array()
            .unwrap()
            .iter()
            .any(|pair| pair["video_ref"] == automatic["video_ref"]
                && pair["reasons"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("weak_title")))
    );
    db.batch_execute(
        "UPDATE snapshots SET title='Północne światło Islandii'
        WHERE media_id='61234567891' AND observed_at>'2021-01-03'",
    )
    .await
    .unwrap();
    let confirmed = page(&base, "confirmed", "", 20).await;
    assert_eq!(confirmed["rows"][0]["video_ref"], automatic["video_ref"]);
    assert_eq!(
        confirmed["rows"][0]["reasons"],
        json!(["same_title", "within_24h"])
    );
    let one = page(&base, "suggested", "", 1).await;
    let cursor = format!("&cursor={}", one["next_cursor"].as_str().unwrap());
    db.batch_execute(
        "UPDATE youtube_history_jobs SET fetched=now(); UPDATE youtube_uploads SET seen=now()",
    )
    .await
    .unwrap();
    let others = page(&base, "suggested", &cursor, 20).await;
    assert_eq!(others["rows"].as_array().unwrap().len(), 3);
    assert_eq!(status().await, first);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM agent_reads WHERE tool='youtube_history'",
            &[]
        )
        .await
        .unwrap()
        .get::<_, i64>(0),
        3
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM youtube_links", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    crate::archive::agent::tests::check_matches(app.clone(), confirmed, one.clone()).await;
    let suggestion = &one["rows"][0];
    assert!(
        suggestion["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("alternatives"))
    );
    decide(&first, suggestion, true)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(
        decide(&first, suggestion, false)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        page(&base, "suggested", &cursor, 20).await["state"],
        "changed"
    );
    let next = status().await;
    assert_eq!(next["suggested"].as_array().unwrap().len(), 3);
    assert_eq!(next["confirmed"].as_array().unwrap().len(), 1);
    let chosen = &next["suggested"][0];
    let conflict = json!({"video_ref":chosen["video_ref"],"post_ref":automatic["post_ref"]});
    assert_eq!(
        decide(&next, &conflict, false)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    decide(&next, chosen, false)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let third = status().await;
    assert!(
        third["confirmed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["source"] == "manual" && p["video_ref"] == chosen["video_ref"])
    );
    let unrelated = third["posts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["untrusted_title"] == "Wiosenne kwiaty")
        .unwrap();
    let correction = json!({"video_ref":automatic["video_ref"],"post_ref":unrelated["reference"]});
    decide(&third, &correction, false)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let fourth = status().await;
    assert!(
        fourth["confirmed"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["source"] == "manual")
    );
    decide(&fourth, &correction, true)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(status().await["confirmed"].as_array().unwrap().len(), 1);
    db.batch_execute("UPDATE youtube SET agents=false")
        .await
        .unwrap();
    assert_eq!(page(&base, "confirmed", "", 10).await["state"], "private");
    db.batch_execute("UPDATE youtube SET agents=true,verified=now()-interval '29 days'")
        .await
        .unwrap();
    assert!(status().await.is_null());
    assert_eq!(page(&base, "suggested", "", 10).await["state"], "expired");
    db.batch_execute("UPDATE youtube SET verified=now(); UPDATE youtube_history_jobs SET fetched=now()-interval '29 days' WHERE section='catalog'").await.unwrap();
    assert_eq!(page(&base, "confirmed", "", 10).await["rows"], json!([]));
    db.batch_execute("DELETE FROM youtube").await.unwrap();
    assert_eq!(
        page(&base, "confirmed", "", 10).await["state"],
        "disconnected"
    );
    assert_eq!(
        decide(&fourth, &correction, false)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert!(db.query_one("SELECT NOT EXISTS(SELECT FROM youtube_links) AND NOT EXISTS(SELECT FROM youtube_rejections)", &[]).await.unwrap().get::<_,bool>(0));
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
