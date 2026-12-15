use super::*;
use chrono::Utc;
use cinebase_catalog::{Catalog, Export, Metadata, Moment, Trip, inventory};
use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;

fn moment() -> Moment {
    Moment {
        start_ms: 0,
        end_ms: 1,
        transcript: "private speech".into(),
        labels: String::new(),
        preview: vec![255, 216, 1, 255, 217],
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
    let directory = tempfile::tempdir().unwrap();
    let catalog = directory.path().join("catalog.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    let library = db.studio_namespace().unwrap();
    assert_eq!(photo(&mut db, "secret/final.jpg", &"a".repeat(64)), 1);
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

#[tokio::test]
async fn database_snapshots_archive() {
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (_dir, cfg) = setup();
    let cfg = Arc::new(cfg);
    let mut db = crate::database().unwrap();
    let schema = format!("archive_{}", Utc::now().timestamp_micros());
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
