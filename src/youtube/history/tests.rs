use super::*;

#[test]
fn words_are_not_video_ids() {
    for s in [
        "Sunrise photography in Iceland",
        "Backpacking Switzerland",
        "documentary @ dawn",
    ] {
        assert_eq!(safe_label(s, &[]).as_deref(), Some(s));
    }
    for s in [
        "abcdefghijk",
        "https://youtu.be/abcd1234567",
        "user@example.com",
        "Short_12345",
    ] {
        assert_eq!(safe_label(s, &["abcdefghijk"]), None);
    }
}

fn page(range: std::ops::RangeInclusive<usize>, total: i32, next: Option<&str>) -> fetch::Page {
    serde_json::from_value(json!({"pageInfo":{"totalResults":total},"nextPageToken":next,
        "items":range.map(|i|json!({"contentDetails":{"videoId":format!("Hidden_{i:04}")}})).collect::<Vec<_>>()})).unwrap()
}

#[tokio::test]
async fn database_snapshots_shifted_uploads() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (_, mut db, schema) = crate::archive::tests::db_fixture().await;
    db.batch_execute(
        "INSERT INTO youtube(channel,credential) VALUES('private','fake');
        INSERT INTO youtube_history(channel,binding) VALUES('private','test')",
    )
    .await
    .unwrap();
    let save = async |db: &mut Client, p| save_page(db, "test", Ok(p)).await.unwrap();
    save(&mut db, page(1..=50, 60, Some("next"))).await;
    save(&mut db, page(51..=60, 60, None)).await;
    db.batch_execute(
        "UPDATE youtube_history_jobs SET items=ARRAY['cached'] WHERE video='Hidden_0051'",
    )
    .await
    .unwrap();
    let reference = async |db: &Client| {
        db.query_one(
            "SELECT ref FROM youtube_uploads WHERE video='Hidden_0051'",
            &[],
        )
        .await
        .unwrap()
        .get::<_, String>(0)
    };
    let before = reference(&db).await;
    // Page two shifts left after a deletion, with a matching reported total.
    save(&mut db, page(1..=50, 59, Some("next"))).await;
    save(&mut db, page(52..=60, 59, None)).await;
    assert_eq!(reference(&db).await, before);
    let jobs=db.query_one("SELECT count(*) FROM youtube_history_jobs WHERE video='Hidden_0051' AND items[1]='cached'",&[]).await.unwrap();
    assert_eq!(jobs.get::<_, i64>(0), 4);
    for _ in 0..2 {
        save(&mut db, page(2..=51, 59, Some("next"))).await;
        save(&mut db, page(52..=60, 59, None)).await;
    }
    assert_eq!(reference(&db).await, before);
    assert_eq!(
        db.query_one("SELECT count(*) FROM youtube_uploads", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        59
    );
    for _ in 0..2 {
        save(&mut db, page(2..=51, 60, Some("next"))).await;
        save(&mut db, page(52..=60, 60, None)).await;
    }
    assert!(
        db.query_one(
            "SELECT gaps=2 AND page_due>now()+interval '119 minutes' FROM youtube_history",
            &[]
        )
        .await
        .unwrap()
        .get::<_, bool>(0)
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
