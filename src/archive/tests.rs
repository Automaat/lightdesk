use super::*;
use chrono::Utc;
use cinebase_catalog::{Catalog, Export, Metadata, Moment, Trip, inventory};
use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;

fn moment() -> Moment {
    let mut preview = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut preview)
        .encode_image(&image::RgbImage::new(32, 24))
        .unwrap();
    Moment {
        start_ms: 0,
        end_ms: 1,
        transcript: "private speech".into(),
        labels: String::new(),
        preview,
        embedding: vec![1.0],
    }
}

fn photo(db: &mut Catalog, name: &str, digest: &str) -> i64 {
    db.publish_export(
        "photos",
        Export {
            path: name,
            size: 400,
            digest,
            metadata: Metadata::default(),
            image: b"unused",
            moment: moment(),
            model: "test",
        },
    )
    .unwrap()
}

fn setup() -> (tempfile::TempDir, Config) {
    setup_with_digest(&"a".repeat(64))
}

pub(super) fn setup_with_digest(digest: &str) -> (tempfile::TempDir, Config) {
    let directory = tempfile::tempdir().unwrap();
    let catalog = directory.path().join("catalog.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    let library = db.studio_namespace().unwrap();
    assert_eq!(photo(&mut db, "secret/final.jpg", digest), 1);
    photo(&mut db, "copy.jpeg", &"a".repeat(64));
    let entries =
        inventory(&b"25\x00private.arw\x0020\x00other.png\x0025\x00clip.mov\x00"[..]).unwrap();
    db.import("photos", &entries).unwrap();
    for asset in 3..=5 {
        db.replace_moments(asset, "test", &[moment()]).unwrap()
    }
    db.import("other", &inventory(&b"32\x00outsider.jpg\x00"[..]).unwrap())
        .unwrap();
    db.replace_moments(6, "test", &[moment()]).unwrap();
    let trip = db
        .save_trip(
            &Trip {
                id: 0,
                version: 0,
                name: "Test".into(),
                offset: 0,
                cover: None,
                collections: BTreeSet::from(["photos".into()]),
            },
            None,
        )
        .unwrap();
    let db = rusqlite::Connection::open(&catalog).unwrap();
    let metadata = serde_json::json!({"captured":"2025-11-24T11:00:00Z"}).to_string();
    db.execute(
        "INSERT INTO links(id,owner,target,role,collection,stem,metadata)
        VALUES(7,5,7,'proxy','photos','clip',?)",
        [metadata],
    )
    .unwrap();
    db.execute("INSERT INTO projects(trip,kind,title,goal,source,assets,version) VALUES(1,'album','test','','','[1,2]',3)",[]).unwrap();
    (
        directory,
        Config {
            library,
            catalog,
            trips: BTreeSet::from([trip]),
        },
    )
}

#[test]
fn scoped_reads_filter_raw_and_unrelated_files() {
    let (_dir, mut cfg) = setup();
    let info = cfg.catalog.metadata().unwrap();
    let legacy = format!("L-{}-{}", info.dev(), info.ino());
    for library in [cfg.library.clone(), legacy] {
        cfg.library = library;
        let items = cfg.read(1).unwrap();
        assert_eq!(items.keys().copied().collect::<Vec<_>>(), [1, 2, 5]);
        assert_eq!(items[&1].edits, ["1@3"]);
        assert_eq!(items[&1].kind, "lightroom");
        assert_eq!(items[&5].kind, "video");
        assert!(items[&5].captured.is_some());
        assert!(cfg.read(2).is_err());
    }
    cfg.library = "L-0-0".into();
    assert!(cfg.read(1).is_err());
}

async fn change(
    app: &App,
    cfg: &Arc<Config>,
    action: &str,
    kind: &str,
    target: &str,
    expected: &str,
) -> Reply {
    review(
        State(app.clone()),
        Extension(Some(cfg.clone())),
        Path(1),
        Json(Review {
            asset: "1".into(),
            revision: "a".repeat(64),
            action: action.into(),
            kind: (!kind.is_empty()).then(|| kind.into()),
            target: target.into(),
            expected: expected.into(),
        }),
    )
    .await
}

async fn items(app: &App, cfg: &Arc<Config>) -> Value {
    let response = list(State(app.clone()), Extension(Some(cfg.clone())), Path(1))
        .await
        .unwrap()
        .0;
    for private in [
        "secret",
        "private",
        "speech",
        "final.jpg",
        "catalog.sqlite",
        "outsider",
    ] {
        assert!(!response.to_string().contains(private))
    }
    response
}

async fn selection(app: &App, cfg: &Arc<Config>, options: Value) -> Value {
    curation::shortlist(
        State(app.clone()),
        Extension(Some(cfg.clone())),
        axum::extract::Query(serde_json::from_value(options).unwrap()),
    )
    .await
    .unwrap()
    .0["assets"]
        .take()
}

async fn check_curation(app: &App, cfg: &Arc<Config>) {
    let save = |trip, version, disposition: &str, topic: &str| {
        let edit = serde_json::from_value(json!({
            "asset":"1","revision":"a".repeat(64),"version":version,"disposition":disposition,
            "topic":topic,"place":"Łódź","occasion":"Regaty"
        }))
        .unwrap();
        curation::curate(
            State(app.clone()),
            Extension(Some(cfg.clone())),
            Path(trip),
            Json(edit),
        )
    };
    assert!(matches!(
        save(2, 0, "normal", "Test").await,
        Err(Error::Archive)
    ));
    assert!(matches!(
        save(1, 0, "normal", "/private/photo.jpg").await,
        Err(Error::Archive)
    ));
    assert!(matches!(
        save(1, 0, "invalid", "Test").await,
        Err(Error::Archive)
    ));
    let _ = save(1, 0, "hidden", "Żagle").await.unwrap();
    assert!(matches!(
        save(1, 0, "pinned", "Test").await,
        Err(Error::Stale)
    ));
    assert_eq!(
        selection(app, cfg, json!({"mode":"print"}))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let _ = save(1, 1, "pinned", "Żagle").await.unwrap();
    sync(app, cfg.clone(), 1).await.unwrap();
    for q in ["żag", "ŁÓDŹ", "regaty"] {
        let rows = selection(app, cfg, json!({"q":q,"history":"unused","mode":"series"})).await;
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["disposition"], "pinned");
        assert_eq!(rows[0]["curation_version"], 2);
        assert_eq!(rows[0]["ready"], false);
    }
    assert_eq!(selection(app, cfg, json!({"ready":true})).await, json!([]));
    let _ = save(1, 2, "normal", "Żagle").await.unwrap();
    let season = selection(app, cfg, json!({"mode":"season","month":11})).await;
    assert_eq!(season[0]["asset"], "5");
    assert_eq!(season[0]["score"], 65);
    let _ = change(app, cfg, "rights", "", "blocked", "unknown")
        .await
        .unwrap();
    let _ = save(1, 3, "pinned", "Żagle").await.unwrap();
    assert_eq!(
        selection(app, cfg, json!({"mode":"series","q":"żagle"})).await,
        json!([])
    );
    let _ = change(app, cfg, "rights", "", "unknown", "blocked")
        .await
        .unwrap();
    let _ = save(1, 4, "normal", "Żagle").await.unwrap();
}

pub(crate) async fn db_fixture() -> (App, tokio_postgres::Client, String) {
    let mut db = crate::database().unwrap();
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let schema = format!(
        "archive_{}_{}_{}",
        std::process::id(),
        Utc::now().timestamp_micros(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    db.options(format!("-c search_path={schema}"));
    let app = App {
        db,
        oauth: None,
        meta: None,
        sync: Default::default(),
    };
    let client = app.connect().await.unwrap();
    client
        .batch_execute(&format!("CREATE SCHEMA {schema}"))
        .await
        .unwrap();
    client
        .batch_execute(include_str!("../schema.sql"))
        .await
        .unwrap();
    (app, client, schema)
}

#[tokio::test]
async fn database_snapshots_archive() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (_dir, cfg) = setup();
    let cfg = Arc::new(cfg);
    let (app, client, schema) = db_fixture().await;
    let mut posts = crate::data::parse(crate::EXAMPLE).unwrap();
    for p in &mut posts {
        p.account_id = "42".into()
    }
    app.save(&posts).await.unwrap();
    sync(&app, cfg.clone(), 1).await.unwrap();
    assert!(matches!(
        sync(&app, cfg.clone(), 2).await,
        Err(Error::Archive)
    ));
    check_curation(&app, &cfg).await;
    let first = items(&app, &cfg).await;
    assert_eq!(first["assets"][0]["unpublished"], true);
    assert_eq!(first["assets"][0]["eligible"], false);
    assert!(
        change(&app, &cfg, "confirm", "publication", "109", "")
            .await
            .is_err()
    );
    assert!(
        change(&app, &cfg, "suggest", "publication", "999", "")
            .await
            .is_err()
    );
    assert!(
        change(&app, &cfg, "suggest", "portfolio", "/private/path", "")
            .await
            .is_err()
    );
    let _ = change(&app, &cfg, "rights", "", "allowed", "unknown")
        .await
        .unwrap();
    for id in ["109", "108"] {
        let _ = change(&app, &cfg, "suggest", "publication", id, "")
            .await
            .unwrap();
        assert_eq!(items(&app, &cfg).await["assets"][0]["eligible"], false);
        assert_eq!(
            selection(&app, &cfg, json!({"mode":"print","q":"żagle"})).await,
            json!([])
        );
        let _ = change(&app, &cfg, "confirm", "publication", id, "suggested")
            .await
            .unwrap();
    }
    let _ = change(&app, &cfg, "suggest", "portfolio", "port-42", "")
        .await
        .unwrap();
    let _ = change(&app, &cfg, "confirm", "portfolio", "port-42", "suggested")
        .await
        .unwrap();
    sync(&app, cfg.clone(), 1).await.unwrap();
    let linked = items(&app, &cfg).await;
    assert_eq!(linked["assets"][0]["repeat"], true);
    assert_eq!(linked["assets"][0]["uses"], 2);
    assert_eq!(linked["assets"][1]["uses"], 2);
    assert_eq!(linked["assets"][0]["eligible"], true);
    client
        .execute(
            "INSERT INTO archive_sync(library,trip) VALUES($1,2)",
            &[&cfg.library],
        )
        .await
        .unwrap();
    client
        .execute(
            "UPDATE archive_assets SET trip=2 WHERE library=$1 AND asset=2",
            &[&cfg.library],
        )
        .await
        .unwrap();
    let both = Arc::new(Config {
        catalog: cfg.catalog.clone(),
        library: cfg.library.clone(),
        trips: BTreeSet::from([1, 2]),
    });
    client
        .execute(
            "UPDATE archive_sync SET offline=false,refreshed=now() WHERE trip=2",
            &[],
        )
        .await
        .unwrap();
    client
        .execute(
            "UPDATE snapshots SET published_at=now()-CASE media_id
              WHEN '109' THEN interval '10 days' ELSE interval '120 days' END",
            &[],
        )
        .await
        .unwrap();
    let cooling = selection(&app, &both, json!({"history":"cooling","days":90})).await;
    assert_eq!(cooling.as_array().unwrap().len(), 2);
    assert_eq!(cooling[0]["last_published"], cooling[1]["last_published"]);
    assert_eq!(cooling[0]["ready"], false);
    assert_eq!(
        selection(&app, &both, json!({"mode":"print"})).await,
        json!([])
    );
    let prints = selection(
        &app,
        &both,
        json!({"mode":"print","days":0,"history":"repeat"}),
    )
    .await;
    assert_eq!(prints.as_array().unwrap().len(), 2);
    assert_eq!(prints[0]["ready"], true);
    assert_eq!(prints[0]["score"], 52);
    assert_eq!(prints[1]["ready"], false);
    let _ = change(&app, &cfg, "reject", "publication", "109", "confirmed")
        .await
        .unwrap();
    let corrected = selection(
        &app,
        &both,
        json!({"mode":"print","days":90,"history":"used"}),
    )
    .await;
    assert_eq!(corrected[0]["ready"], true);
    assert_eq!(corrected[1]["uses"], 1);
    assert_ne!(corrected[1]["last_published"], cooling[1]["last_published"]);
    let _ = change(&app, &cfg, "suggest", "publication", "109", "rejected")
        .await
        .unwrap();
    let _ = change(&app, &cfg, "confirm", "publication", "109", "suggested")
        .await
        .unwrap();
    let view = list(State(app.clone()), Extension(Some(both)), Path(2))
        .await
        .unwrap()
        .0;
    assert_eq!(view["assets"][0]["uses"], 2);
    let only = Arc::new(Config {
        catalog: cfg.catalog.clone(),
        library: cfg.library.clone(),
        trips: BTreeSet::from([2]),
    });
    let view = list(State(app.clone()), Extension(Some(only)), Path(2))
        .await
        .unwrap()
        .0;
    assert_eq!(view["assets"][0]["uses"], 0);
    let moved = cfg.catalog.with_extension("offline");
    std::fs::rename(&cfg.catalog, &moved).unwrap();
    assert!(matches!(
        sync(&app, cfg.clone(), 1).await,
        Err(Error::Offline)
    ));
    let cached = items(&app, &cfg).await;
    assert_eq!(cached["offline"], true);
    assert_eq!(
        selection(&app, &cfg, json!({"mode":"season"})).await,
        json!([])
    );
    assert_eq!(cached["assets"][0]["eligible"], false);
    assert_eq!(cached["assets"][0]["present"], true);
    std::fs::rename(moved, &cfg.catalog).unwrap();
    let mut catalog = Catalog::open(&cfg.catalog).unwrap();
    assert_eq!(photo(&mut catalog, "secret/final.jpg", &"b".repeat(64)), 1);
    sync(&app, cfg.clone(), 1).await.unwrap();
    let edited = items(&app, &cfg).await;
    assert_eq!(edited["assets"][0]["changed"], true);
    assert_eq!(edited["assets"][0]["rights"], "unknown");
    assert_eq!(edited["assets"][0]["uses"], 2);
    assert_eq!(edited["assets"][1]["uses"], 2);
    assert!(matches!(
        change(&app, &cfg, "rights", "", "allowed", "unknown").await,
        Err(Error::Stale)
    ));
    assert!(
        preview(
            State(app.clone()),
            Extension(Some(cfg.clone())),
            Path((1, 1, "a".repeat(64)))
        )
        .await
        .is_err()
    );
    let _ = change(&app, &cfg, "reject", "publication", "109", "confirmed")
        .await
        .unwrap();
    rusqlite::Connection::open(&cfg.catalog)
        .unwrap()
        .execute("DELETE FROM moments WHERE asset=1", [])
        .unwrap();
    sync(&app, cfg.clone(), 1).await.unwrap();
    let deleted = items(&app, &cfg).await;
    let missing = deleted["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["asset"] == "1")
        .unwrap();
    assert_eq!(missing["uses"], 1);
    assert_eq!(missing["present"], false);
    assert!(
        preview(
            State(app.clone()),
            Extension(Some(cfg.clone())),
            Path((1, 1, "b".repeat(64)))
        )
        .await
        .is_err()
    );
    let _ = forget(
        State(app.clone()),
        Extension(Some(cfg.clone())),
        Path(1),
        "FORGET".into(),
    )
    .await
    .unwrap();
    assert_eq!(items(&app, &cfg).await["assets"], json!([]));
    client
        .batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

async fn check_copy(http: &reqwest::Client, base: &str) {
    let url = format!("{base}?language=pl");
    let read = || async {
        http.get(&url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let initial = read().await;
    assert_eq!(initial["facts"][0]["asset"], "1");
    assert_eq!(initial["facts"][0]["camera"], Value::Null);
    for s in [
        "secret",
        "private",
        "speech",
        "final.jpg",
        "catalog.sqlite",
        "outsider",
        "gps",
    ] {
        assert!(!initial.to_string().contains(s));
    }
    let en = http
        .get(format!("{base}?language=en"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_ne!(en["binding"], initial["binding"]);
    let notes = json!({"voice":"Test autorski","visual":["Granatowe niebo"],"technical":true,"location":false});
    let draft = |lang: &str, context: &Value| {
        http.post(format!("{base}/draft?language={lang}"))
            .header("X-Lightdesk", "1")
            .json(&json!({"binding":context["binding"],"notes":notes,"provider":false}))
            .send()
    };
    let choices = draft("pl", &initial)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let english = draft("en", &en)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let first = &choices["variants"][0];
    assert_eq!(first["caption"], "Test autorski");
    assert_eq!(first["alt"][0], "Granatowe niebo");
    assert_ne!(first["hook"], english["variants"][0]["hook"]);
    assert_eq!(choices["style"]["examples"], 0);
    assert_eq!(draft("pl", &en).await.unwrap().status(), 409);
    let content = json!({"notes":notes,"text":first});
    let save = |v: &Value, body: &Value, approve: bool| {
        http.post(&url).header("X-Lightdesk","1")
        .json(&json!({"binding":v["binding"],"expected":v["version"],"content":body,"approve":approve})).send()
    };
    let mut incomplete = content.clone();
    incomplete["text"]["alt"] = json!([""]);
    assert_eq!(
        save(&initial, &incomplete, true).await.unwrap().status(),
        422
    );
    save(&initial, &incomplete, false)
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(save(&initial, &content, true).await.unwrap().status(), 409);
    save(&read().await, &content, true)
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let stored = read().await;
    assert_eq!(stored["approved"], true);
    assert_eq!(stored["content"]["text"], *first);
    let next = draft("pl", &initial)
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(next["style"]["examples"], 1);
    let english = draft("en", &en)
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(english["style"]["examples"], 0);
    assert_eq!(
        http.post(format!("{base}/speech?language=pl"))
            .json(&json!({"binding":initial["binding"],"asset":"5"}))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
}

#[tokio::test]
async fn database_snapshots_planner_series_approval() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (_dir, cfg) = setup();
    let (app, db, schema) = db_fixture().await;
    let cfg = Arc::new(cfg);
    sync(&app, cfg.clone(), 1).await.unwrap();
    db.batch_execute("UPDATE archive_assets SET topic='port' WHERE asset IN (1,2)")
        .await
        .unwrap();
    let _ = change(&app, &cfg, "rights", "", "allowed", "unknown")
        .await
        .unwrap();
    let scope = Extension(Some(cfg.clone()));
    let week = "2099-01-05".parse().unwrap();
    let read = || planner::read(State(app.clone()), scope.clone(), Path(week));
    let update = |v: Value| {
        planner::update(
            State(app.clone()),
            scope.clone(),
            Path(week),
            Json(serde_json::from_value(v).unwrap()),
        )
    };
    let draft = update(
        json!({"version":"","change":{"action":"generate","settings":{
            "count":1,"language":"pl","goals":["print"],"pillars":["Port"]
        }}}),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(draft["cards"][0]["slot"]["asset"], "1");
    assert!(draft["cards"][0]["why"].to_string().contains("razem 2"));
    let approve = |v: &Value| {
        update(
            json!({"version":v["version"],"change":{"action":"approve","fingerprint":v["fingerprint"]}}),
        )
    };
    assert_eq!(approve(&draft).await.unwrap().0["approved"], true);
    let export =
        |path, digest: &str| photo(&mut Catalog::open(&cfg.catalog).unwrap(), path, digest);
    assert_eq!(export("copy.jpeg", &"b".repeat(64)), 2);
    let unrelated = read().await.unwrap().0;
    assert_eq!(unrelated["approved"], true);
    assert!(
        !unrelated["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["asset"] == "2")
    );
    sync(&app, cfg.clone(), 1).await.unwrap();
    assert_eq!(read().await.unwrap().0["approved"], true);
    let sibling_rights = |expected: &str, target: &str| {
        review(
            State(app.clone()),
            scope.clone(),
            Path(1),
            Json(Review {
                asset: "2".into(),
                revision: "b".repeat(64),
                action: "rights".into(),
                kind: None,
                target: target.into(),
                expected: expected.into(),
            }),
        )
    };
    let _ = sibling_rights("unknown", "blocked").await.unwrap();
    let blocked = read().await.unwrap().0;
    assert!(!blocked["cards"][0]["why"].to_string().contains("razem 2"));
    assert_eq!(blocked["fingerprint"], draft["fingerprint"]);
    assert_eq!(blocked["approved"], true);
    let _ = sibling_rights("blocked", "unknown").await.unwrap();
    assert!(
        read().await.unwrap().0["cards"][0]["why"]
            .to_string()
            .contains("razem 2")
    );
    rusqlite::Connection::open(&cfg.catalog)
        .unwrap()
        .execute("DELETE FROM moments WHERE asset=2", [])
        .unwrap();
    sync(&app, cfg.clone(), 1).await.unwrap();
    let removed = read().await.unwrap().0;
    assert!(!removed["cards"][0]["why"].to_string().contains("razem 2"));
    assert_eq!(removed["fingerprint"], draft["fingerprint"]);
    assert_eq!(removed["approved"], true);
    let _ = change(&app, &cfg, "rights", "", "unknown", "allowed")
        .await
        .unwrap();
    let revoked = read().await.unwrap().0;
    assert_eq!(revoked["approved"], false);
    assert!(matches!(approve(&revoked).await, Err(Error::PlanChanged)));
    let _ = change(&app, &cfg, "rights", "", "allowed", "unknown")
        .await
        .unwrap();
    let approved = approve(&read().await.unwrap().0).await.unwrap().0;
    assert_eq!(approved["approved"], true);
    assert_eq!(export("secret/final.jpg", &"c".repeat(64)), 1);
    let selected = read().await.unwrap().0;
    assert_eq!(selected["invalidated"], true);
    assert!(selected["cards"][0]["kind"].is_null());
    assert!(matches!(approve(&approved).await, Err(Error::PlanChanged)));
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

#[tokio::test]
async fn database_snapshots_planner() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (_dir, cfg) = setup();
    let (app, client, schema) = db_fixture().await;
    let cfg = Arc::new(cfg);
    sync(&app, cfg.clone(), 1).await.unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api/plan", listener.local_addr().unwrap());
    let week = format!("{base}/2027-01-04");
    let router = routes(
        Some(Config {
            library: cfg.library.clone(),
            catalog: cfg.catalog.clone(),
            trips: cfg.trips.clone(),
        }),
        None,
    )
    .with_state(app.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let read = || async {
        http.get(&week)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let post = |v: &Value, change: Value| {
        http.post(&week)
            .header("X-Lightdesk", "1")
            .json(&json!({"version":v["version"],"change":change}))
            .send()
    };
    let approve = |v: &Value| {
        post(
            v,
            json!({"action":"approve","fingerprint":v["fingerprint"]}),
        )
    };
    assert_eq!(
        http.get(format!("{base}/2027-01-05"))
            .send()
            .await
            .unwrap()
            .status(),
        422
    );
    let initial = read().await;
    assert_eq!(initial["cards"], json!([]));
    let settings = json!({"action":"generate","settings":{"count":4,"language":"pl","goals":["growth","print"],"pillars":["Żeglarstwo","Krajobraz"]}});
    let generated = post(&initial, settings.clone())
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(generated["cards"].as_array().unwrap().len(), 2);
    assert_eq!(generated["ready"], false);
    for choice in generated["choices"].as_array().unwrap() {
        assert_eq!(choice["ready"], false);
        assert_eq!(choice["preview"], true);
        let thumb = http
            .get(format!(
                "{}/archive/1/preview/{}/{}",
                base.trim_end_matches("/plan"),
                choice["asset"].as_str().unwrap(),
                choice["revision"].as_str().unwrap()
            ))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        assert_eq!(thumb.headers()["content-type"], "image/jpeg");
        let image = image::load_from_memory(&thumb.bytes().await.unwrap()).unwrap();
        assert_eq!((image.width(), image.height()), (32, 24));
    }
    assert_eq!(approve(&generated).await.unwrap().status(), 409);
    assert_eq!(
        post(&initial, settings.clone()).await.unwrap().status(),
        409
    );
    let slots = generated["cards"].as_array().unwrap();
    let printed = slots.iter().find(|c| c["slot"]["goal"] == "print").unwrap();
    assert_eq!(printed["kind"], "lightroom");
    let day = &printed["slot"]["day"];
    let video = slots.iter().find(|c| c["kind"] == "video").unwrap();
    let other = &video["slot"]["day"];
    let replace = |day: &Value, asset: &Value, revision: &Value| json!({"action":"replace","day":day,"asset":asset,"revision":revision});
    assert_eq!(
        post(
            &generated,
            replace(day, &video["slot"]["asset"], &video["slot"]["revision"])
        )
        .await
        .unwrap()
        .status(),
        422
    );
    assert_eq!(
        post(
            &generated,
            replace(other, &json!("2"), &json!("a".repeat(64)))
        )
        .await
        .unwrap()
        .status(),
        422
    );
    assert_eq!(
        post(&generated, replace(day, &json!("1"), &json!("old")))
            .await
            .unwrap()
            .status(),
        409
    );
    post(&generated, json!({"action":"move","day":day,"to":other}))
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let swapped = read().await;
    assert_ne!(swapped["cards"][0]["kind"], generated["cards"][0]["kind"]);
    post(&swapped, json!({"action":"remove","day":day}))
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let single = read().await;
    assert_eq!(single["cards"].as_array().unwrap().len(), 1);
    let _ = change(&app, &cfg, "rights", "", "allowed", "unknown")
        .await
        .unwrap();
    assert_eq!(approve(&single).await.unwrap().status(), 409);
    let ready = read().await;
    assert_eq!(ready["ready"], true);
    let allowed: Vec<_> = ready["choices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["ready"] == true)
        .map(|a| &a["asset"])
        .collect();
    assert_eq!(allowed, [&json!("1")]);
    let offline = cfg.catalog.with_extension("offline");
    std::fs::rename(&cfg.catalog, &offline).unwrap();
    assert_eq!(approve(&ready).await.unwrap().status(), 409);
    let unavailable = read().await;
    assert_eq!(unavailable["choices"], json!([]));
    assert!(unavailable["cards"][0]["kind"].is_null());
    assert_eq!(unavailable["cards"][0]["preview"], false);
    std::fs::rename(offline, &cfg.catalog).unwrap();
    approve(&ready).await.unwrap().error_for_status().unwrap();
    let ok = read().await;
    assert_eq!(ok["approved"], true);
    let url = format!("{week}/copy/{other}");
    check_copy(&http, &url).await;
    let review = format!("{week}/review");
    let board = http
        .get(&review)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let item = &board["cards"][0];
    assert_eq!(item["day"], *other);
    assert_eq!(item["ready"], false);
    assert_eq!(item["creative"], Value::Null);
    let decide = |action: &str| {
        http.post(&review)
            .header("X-Lightdesk", "1")
            .json(&json!({"day":other,"expected":item["expected"],"action":action}))
            .send()
    };
    decide("defer").await.unwrap().error_for_status().unwrap();
    let _ = change(&app, &cfg, "rights", "", "blocked", "allowed")
        .await
        .unwrap();
    assert_eq!(read().await["approved"], false);
    assert_eq!(http.get(&review).send().await.unwrap().status(), 409);
    assert_eq!(decide("reject").await.unwrap().status(), 409);
    assert_eq!(
        http.get(format!("{url}?language=pl"))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    let _ = change(&app, &cfg, "rights", "", "allowed", "blocked")
        .await
        .unwrap();
    assert_eq!(read().await["invalidated"], true);
    approve(&read().await)
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    post(
        &read().await,
        json!({"action":"language","day":other,"language":"en"}),
    )
    .await
    .unwrap()
    .error_for_status()
    .unwrap();
    let updated = read().await;
    assert_eq!(updated["approved"], false);
    assert_eq!(updated["cards"][0]["slot"]["language"], "en");
    post(
        &updated,
        replace(other, &json!("2"), &json!("a".repeat(64))),
    )
    .await
    .unwrap()
    .error_for_status()
    .unwrap();
    assert_eq!(read().await["cards"][0]["slot"]["asset"], "2");
    let before = read().await;
    {
        let mut catalog = Catalog::open(&cfg.catalog).unwrap();
        assert_eq!(photo(&mut catalog, "copy.jpeg", &"c".repeat(64)), 2);
    }
    let stale = read().await;
    assert_eq!(stale["cards"][0]["ready"], false);
    assert!(stale["cards"][0]["kind"].is_null());
    assert_eq!(approve(&before).await.unwrap().status(), 409);
    let grant = http.post(format!("{}/archive/1/review", base.trim_end_matches("/plan")))
        .header("X-Lightdesk","1")
        .json(&json!({"action":"rights","asset":"2","revision":"a".repeat(64),"target":"allowed","expected":"unknown"}))
        .send().await.unwrap();
    assert_eq!(grant.status(), 409);
    let empty = http
        .get(format!("{base}/2027-01-11"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(empty["cards"], json!([]));
    assert_eq!(empty["settings"], settings["settings"]);
    let next = http
        .post(format!("{base}/2027-01-11"))
        .header("X-Lightdesk", "1")
        .json(&json!({"version":"","change":settings}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(next["cards"].to_string().contains("12 tygodni"));
    let narrow = Config {
        library: cfg.library.clone(),
        catalog: cfg.catalog.clone(),
        trips: BTreeSet::from([2]),
    };
    assert!(matches!(
        planner::read(
            State(app.clone()),
            Extension(Some(Arc::new(narrow))),
            Path("2027-01-04".parse().unwrap())
        )
        .await,
        Err(Error::Archive)
    ));
    let _ = forget(State(app), Extension(Some(cfg)), Path(1), "FORGET".into())
        .await
        .unwrap();
    assert_eq!(read().await["cards"], json!([]));
    assert_eq!(
        client
            .query_one("SELECT count(*) FROM editorial_copy", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    task.abort();
    client
        .batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

#[tokio::test]
async fn database_snapshots_experiments() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (_dir, cfg) = setup();
    let (app, db, schema) = db_fixture().await;
    let cfg = Arc::new(cfg);
    sync(&app, cfg.clone(), 1).await.unwrap();
    let router = routes(Some((*cfg).clone()), None)
        .merge(crate::experiments::routes())
        .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!("{base}/experiments");
    let list = || async {
        http.get(&url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let update = |v: Value| http.post(&url).header("X-Lightdesk", "1").json(&v).send();
    let create = json!({"action":"create","design":{"factor":"exif","hypothesis":"Test exposure data","metric":"saves","format":"image","variants":["EXIF","No EXIF"]},"cohorts":{"groups":[["1","2","3"],["4","5","6"]]}});
    let sample = http
        .get(format!("{url}?sample=true"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(sample["tests"][0]["arms"][0]["n"], 2);
    assert!(sample["tests"][0]["repeat"].is_null());
    assert_eq!(list().await["tests"], json!([]));
    assert_eq!(update(create.clone()).await.unwrap().status(), 422);
    let mut posts = Vec::new();
    for id in 1..=6 {
        let mut p = crate::data::parse(crate::EXAMPLE).unwrap().remove(2);
        p.account_id = "42".into();
        p.media_id = id.to_string();
        p.reach = Some(1000);
        p.saves = Some(if id < 4 { 20 } else { 3 });
        posts.push(p.clone());
        p.observed_at += chrono::Duration::hours(1);
        p.saves = Some(100);
        posts.push(p);
    }
    app.save(&posts).await.unwrap();
    let mut invalid = create.clone();
    invalid["cohorts"]["groups"][1][1] = json!("1");
    assert_eq!(update(invalid).await.unwrap().status(), 422);
    update(create.clone())
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let record = list().await["tests"][0].clone();
    assert_eq!(record["repeat"], 0);
    assert_eq!(record["arms"][0]["median"], 20.);
    let week = format!("{base}/plan/2099-01-05");
    let plan=http.post(&week).header("X-Lightdesk","1").json(&json!({"version":"","change":{"action":"generate","settings":{"count":1,"goals":["print"],"pillars":["Test"],"language":"pl"}}})).send().await.unwrap().error_for_status().unwrap().json::<Value>().await.unwrap();
    assert_eq!(plan["cards"][0]["suggestion"]["variant"], "EXIF");
    let assign = json!({"action":"assign","id":record["id"],"version":record["version"],"cohorts":{"groups":[["1","2"],["4"]]}});
    update(assign.clone())
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(update(assign).await.unwrap().status(), 409);
    let next = http
        .get(&week)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(next["cards"][0]["suggestion"].is_null());
    assert_eq!(plan["fingerprint"], next["fingerprint"]);
    assert_eq!(plan["version"], next["version"]);
    posts[1].boosted = Some(true);
    app.save(&posts[1..2]).await.unwrap();
    assert_eq!(
        list().await["tests"][0]["arms"][0]["observations"][0]["reason"],
        "paid"
    );
    assert_eq!(update(create).await.unwrap().status(), 422);
    db.batch_execute("DELETE FROM profile").await.unwrap();
    assert_eq!(list().await["tests"], json!([]));
    task.abort();
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

#[tokio::test]
async fn scoped_journal_import_omits_urls_and_unpublished_metrics() {
    let (_dir, cfg) = setup();
    let db = rusqlite::Connection::open(&cfg.catalog).unwrap();
    let scope = Extension(Some(Arc::new(cfg)));
    let load = |trip| references::import(scope.clone(), Path(trip), "IMPORT".into());
    assert_eq!(load(1).await.unwrap().0["available"], false);
    assert!(load(2).await.is_err());
    db.execute_batch("CREATE TABLE publication_journals(trip INTEGER PRIMARY KEY,revision INTEGER NOT NULL,document TEXT NOT NULL)").unwrap();
    let now = Utc::now().date_naive();
    let mut doc = json!({"references":{"2":{"title":"Hook","url":"https://example.invalid/private","asset":1,"opening":"photo","hook":"Wide","seconds":[2,5,4]}},
        "calendar":{"1-3":{"reference":2,"title":"hidden","day":now,"published":true,"metrics":{"retention":75.5,"saves":0}},
        "1-4":{"reference":2,"day":now-chrono::Duration::days(30),"published":true,"metrics":{"retention":40.0,"shares":3}},
        "1-5":{"reference":2,"day":now,"published":false,"metrics":{"shares":88}}}});
    db.execute(
        "INSERT INTO publication_journals VALUES(1,5,?)",
        [doc.to_string()],
    )
    .unwrap();
    let view = load(1).await.unwrap().0;
    assert!(!view.to_string().contains("private"));
    assert!(!view.to_string().contains("hidden"));
    assert!(view["references"][0]["asset"].is_null());
    assert_eq!(view["references"][0]["results"]["posts"], 2);
    assert_eq!(view["trends"][0]["current"]["saves"]["median"], 0.);
    assert_eq!(view["trends"][0]["current"]["shares"]["n"], 0);
    assert_eq!(view["trends"][0]["previous"]["retention"]["median"], 40.);
    doc["calendar"]["1-3"]["metrics"]["retention"] = json!(101);
    db.execute(
        "UPDATE publication_journals SET document=?",
        [doc.to_string()],
    )
    .unwrap();
    assert!(load(1).await.is_err());
}
