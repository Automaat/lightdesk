use super::*;
use crate::oauth::OAuth;
use ring::hmac;
use std::sync::Arc;

#[test]
fn separates_questions_and_deadlines_from_sales() {
    assert_eq!(classify("What lens did you use?"), ("question", false));
    assert_eq!(classify("I need a print tomorrow"), ("lead", true));
    assert_eq!(classify("Czy można kupić odbitkę?"), ("lead", false));
    assert_eq!(classify("Great light today!"), ("other", true));
    assert_eq!(demo()["threads"][0]["urgent"], true);
    assert!(serde_json::from_value::<Change>(json!({"action":"send"})).is_err());
    let mut cfg = fixture();
    cfg.verify_token = cfg.signing_secret.clone();
    assert!(cfg.validate().is_err());
}

fn signed(http: &reqwest::Client, url: &str, payload: &Value) -> reqwest::RequestBuilder {
    let bytes = serde_json::to_vec(payload).unwrap();
    let key = hmac::Key::new(hmac::HMAC_SHA256, fixture().signing_secret.as_bytes());
    let tag = hmac::sign(&key, &bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    http.post(url)
        .header("x-hub-signature-256", format!("sha256={tag}"))
        .body(bytes)
}

#[tokio::test]
async fn database_snapshots_inbox() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let mut config = crate::database().unwrap();
    let schema = format!("inbox_{}", Utc::now().timestamp_micros());
    config.options(format!("-c search_path={schema}"));
    let auth = OAuth::stub("https://example.invalid").with_inbox(fixture());
    let binding = auth.inbox_binding();
    let app = App {
        db: config,
        oauth: Some(Arc::new(auth)),
        meta: None,
        sync: Default::default(),
    };
    let db = app.connect().await.unwrap();
    db.batch_execute(&format!("CREATE SCHEMA {schema}"))
        .await
        .unwrap();
    db.batch_execute(include_str!("../schema.sql"))
        .await
        .unwrap();
    db.batch_execute("INSERT INTO profile(account_id) VALUES('42');
        UPDATE instagram SET credential='test',expires_at=now()+interval '2 days',inbox_since=now()-interval '2 days'").await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let url = format!("{base}/webhooks/instagram");
    let router = webhook::routes(app.clone());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    assert_eq!(
        http.get(format!("{base}/api/inbox"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let verify = |token: &str| {
        http.get(format!(
            "{url}?hub.mode=subscribe&hub.challenge=123&hub.verify_token={token}"
        ))
        .send()
    };
    assert_eq!(verify("bad").await.unwrap().status(), 403);
    assert_eq!(
        verify(&fixture().verify_token)
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "123"
    );

    let now = Utc::now();
    let comment = |id: &str, author: &str| json!({"field":"comments","value":{"id":id,"from":{"id":author,"username":"photo_test"},"media":{"id":"55"},"text":"Which lens?"}});
    let mut reply = comment("12", "77");
    reply["value"]["parent_id"] = json!("11");
    let msg = |id: &str| json!({"sender":{"id":"99"},"recipient":{"id":"42"},"timestamp":now.timestamp_millis(),"message":{"mid":id,"text":"Pilnie kupię wydruk na jutro!"}});
    let mut echo = msg("echo");
    echo["message"]["is_echo"] = json!(true);
    let mut wrong = msg("other");
    wrong["recipient"]["id"] = json!("404");
    let mut inquiry = msg("a");
    inquiry["message"]["text"] = json!("Czy kupię wydruk?");
    let mut deadline = msg("b");
    deadline["message"]["text"] = json!("Na jutro.");
    let payload = json!({"object":"instagram","entry":[
        {"id":"42","time":now.timestamp(),"changes":[reply,comment("11","66"),comment("13","42")]},
        {"id":"42","time":now.timestamp_millis(),"messaging":[inquiry,deadline,echo,wrong]},
        {"id":"41","time":now.timestamp(),"changes":[comment("99","77")]},
        {"id":"42","time":now.timestamp()-90000,"changes":[comment("98","77")]},
        {"id":"42","time":now.timestamp()+600,"changes":[comment("97","77")]}
    ]});
    let read = |done| {
        list(
            State(app.clone()),
            Query(Options {
                done,
                ..Default::default()
            }),
        )
    };
    let post = |v: &Value| signed(&http, &url, v).send();
    assert_eq!(
        http.post(&url)
            .json(&payload)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        signed(&http, &url, &payload)
            .body("{}")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(post(&payload).await.unwrap().status(), 200);
    assert_eq!(read(false).await.unwrap().0["open"], 0);
    db.execute("UPDATE instagram SET inbox_binding=$1", &[&binding])
        .await
        .unwrap();
    let (a, b) = tokio::join!(post(&payload), post(&payload));
    assert_eq!(a.unwrap().status(), 200);
    assert_eq!(b.unwrap().status(), 200);
    let data = read(false).await.unwrap().0;
    let questions = list(
        State(app.clone()),
        Query(Options {
            category: "question".into(),
            ..Default::default()
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(questions["threads"].as_array().unwrap().len(), 1);
    assert_eq!(questions["threads"][0]["category"], "question");
    assert_eq!(data["open"], 2);
    assert_eq!(data["urgent"], 1);
    let dm = &data["threads"][0];
    assert_eq!(dm["count"], 2);
    assert_eq!(dm["category"], "lead");
    assert_eq!(data["threads"][1]["count"], 2);
    assert_eq!(data["threads"][1]["messages"][0]["media"], "55");
    let summary = list(
        State(app.clone()),
        Query(Options {
            summary: true,
            ..Default::default()
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(summary, json!({"open":2,"urgent":1}));
    let act = |t: &Value, action: &str| {
        change(
            State(app.clone()),
            Json(
                serde_json::from_value(
                    json!({"action":action,"id":t["id"],"version":t["version"]}),
                )
                .unwrap(),
            ),
        )
    };
    assert!(act(dm, "resolve").await.is_ok());
    assert_eq!(read(true).await.unwrap().0["threads"][0]["count"], 2);
    assert_eq!(read(false).await.unwrap().0["urgent"], 0);
    let mut follow = payload.clone();
    follow["entry"][1]["messaging"] = json!([msg("c")]);
    assert_eq!(post(&follow).await.unwrap().status(), 200);
    assert!(act(dm, "delete").await.is_err());
    assert_eq!(read(false).await.unwrap().0["threads"][0]["count"], 3);
    follow["entry"][1]["messaging"][0]["message"] = json!({"mid":"c","is_deleted":true});
    assert_eq!(post(&follow).await.unwrap().status(), 200);
    let closed = read(true).await.unwrap().0;
    assert_eq!(closed["threads"][0]["count"], 2);
    assert!(act(dm, "delete").await.is_err());
    assert!(act(&closed["threads"][0], "reopen").await.is_ok());
    assert!(act(dm, "delete").await.is_ok());
    assert_eq!(post(&payload).await.unwrap().status(), 200);
    assert_eq!(read(false).await.unwrap().0["open"], 1);
    db.batch_execute("UPDATE inbox_items SET happened=now()-interval '8 days'")
        .await
        .unwrap();
    assert!(
        change(
            State(app.clone()),
            Json(Change::Retention {
                days: 7,
                previous: 30
            })
        )
        .await
        .is_ok()
    );
    assert_eq!(read(false).await.unwrap().0["open"], 0);
    assert!(
        change(
            State(app.clone()),
            Json(Change::Retention {
                days: 1,
                previous: 30
            })
        )
        .await
        .is_err()
    );
    db.batch_execute("UPDATE instagram SET disabled=true")
        .await
        .unwrap();
    follow["entry"][1]["messaging"] = json!([msg("d")]);
    assert_eq!(post(&follow).await.unwrap().status(), 200);
    assert_eq!(read(false).await.unwrap().0["open"], 0);
    db.batch_execute("UPDATE instagram SET disabled=false")
        .await
        .unwrap();
    assert_eq!(post(&follow).await.unwrap().status(), 200);
    assert_eq!(read(false).await.unwrap().0["open"], 1);
    db.batch_execute("DELETE FROM profile").await.unwrap();
    assert_eq!(read(false).await.unwrap().0["open"], 0);
    assert_eq!(
        db.query_one("SELECT count(*) FROM inbox_receipts", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    task.abort();
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
