use super::*;
#[tokio::test]
async fn database_snapshots_confirmed_windows() {
    use crate::archive::tests::{db_fixture, setup_with_digest};
    if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
        return;
    }
    let (app, mut db, schema) = db_fixture().await;
    let (_dir, cfg) = setup_with_digest(&"a".repeat(64));
    let monday = "2099-01-05".parse().unwrap();
    db.batch_execute(include_str!("../../schema.sql"))
        .await
        .unwrap();
    db.batch_execute("INSERT INTO profile(account_id) VALUES('42');
        INSERT INTO snapshots(media_id,observed_at,published_at,format,title,reach,saves,boosted)
        VALUES('35',now()-interval '28 days',now()-interval '30 days','image','Test',200,3,false),
        ('35',now()-interval '23 days',now()-interval '30 days','image','Test',300,6,false);
        INSERT INTO youtube(channel,credential,agents) VALUES('test','synthetic',false);
        INSERT INTO youtube_history(channel) VALUES('test');
        INSERT INTO youtube_uploads(channel,video,scan) VALUES('test','first',1);
        INSERT INTO youtube_links(channel,video,media_id) VALUES('test','first','35');
        INSERT INTO youtube_history_jobs(channel,section,video,fetched,items)
        VALUES('test','catalog','first',now(),ARRAY[json_build_object('published_at',now()-interval '25 hours','viewCount',70)::text])").await.unwrap();
    db.execute("INSERT INTO weekly_plans(library,monday,trips,draft) VALUES($1,$2,'{1}','{\"slots\":[],\"settings\":{\"count\":1,\"language\":\"pl\",\"goals\":[\"print\"],\"pillars\":[\"Test\"]}}')",&[&cfg.library,&monday]).await.unwrap();
    db.execute(
        "INSERT INTO manual_posts(account,library,monday,day,trips,approval,format,exported_at)
        VALUES('42',$1,$2,1,'{1}','token','image',now()-interval '31 days')",
        &[&cfg.library, &monday],
    )
    .await
    .unwrap();
    let results = |agent| measurements::read(&app, &cfg, monday, agent);
    assert!(results(false).await.unwrap().is_empty());
    db.batch_execute(
        "UPDATE manual_posts SET media='35',published_at=(SELECT min(published_at) FROM snapshots)",
    )
    .await
    .unwrap();
    db.execute("INSERT INTO publication_jobs(library,monday,day,trips,approval,account,local_time,due,next_run,phase,media,live)
        VALUES($1,$2,2,'{1}','dry','42','local',now(),now(),'simulated','35',false)",&[&cfg.library,&monday]).await.unwrap();
    let data = json!(results(false).await.unwrap());
    let ig = &data[0]["windows"];
    assert_eq!(ig[0]["status"], "late");
    assert_eq!(ig[1]["instagram"]["saves"], 6);
    assert_eq!(ig[2]["status"], "missing");
    assert_eq!(data[1]["windows"][0]["youtube"]["views"], 70);
    assert_eq!(results(true).await.unwrap().len(), 1);
    let tx = db.transaction().await.unwrap();
    let next = crate::experiments::strategy::weekly(&tx, &cfg)
        .await
        .unwrap();
    assert!(next.iter().any(|i| i.reason.contains("6 zapisów")));
    tx.commit().await.unwrap();
    db.batch_execute("UPDATE youtube SET agents=true;
        INSERT INTO snapshots(media_id,observed_at,published_at,format,title,saves)
        SELECT '35',min(published_at)+interval '672 hours',min(published_at),'image','Test',0 FROM snapshots").await.unwrap();
    let data = json!(results(true).await.unwrap());
    assert_eq!(data[0]["windows"][2]["instagram"]["saves"], 0);
    assert_eq!(data.as_array().unwrap().len(), 2);
    let week = crate::archive::agent::tests::read_week(app.clone(), cfg.clone(), monday).await;
    assert_eq!(week["publication_results"], data);
    assert!(!week.to_string().contains("token"));
    assert_eq!(
        db.query("SELECT FROM agent_reads WHERE tool='weekly_plan'", &[])
            .await
            .unwrap()
            .len(),
        2
    );
    let other = Config {
        trips: [2].into(),
        ..cfg.clone()
    };
    assert!(
        measurements::read(&app, &other, monday, false)
            .await
            .unwrap()
            .is_empty()
    );
    db.batch_execute("UPDATE youtube SET agents=false")
        .await
        .unwrap();
    assert_eq!(results(true).await.unwrap().len(), 1);
    db.batch_execute("UPDATE youtube SET verified=now()-interval '29 days'")
        .await
        .unwrap();
    assert_eq!(results(false).await.unwrap().len(), 1);
    db.batch_execute(
        "UPDATE manual_posts SET media=NULL,published_at=NULL;UPDATE publication_jobs SET live=true,phase='published'",
    )
    .await
    .unwrap();
    let queued = json!(results(false).await.unwrap());
    assert_eq!(queued[0]["day"], 2);
    assert_eq!(queued[0]["windows"][1]["instagram"]["saves"], 6);
    db.batch_execute("UPDATE instagram SET disabled=true")
        .await
        .unwrap();
    assert!(results(false).await.unwrap().is_empty());
    db.batch_execute("UPDATE instagram SET disabled=false;UPDATE profile SET account_id='43'")
        .await
        .unwrap();
    assert!(results(true).await.unwrap().is_empty());
    db.batch_execute("DELETE FROM profile").await.unwrap();
    assert!(
        db.query("SELECT FROM manual_posts", &[])
            .await
            .unwrap()
            .is_empty()
    );
    db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}
pub(in crate::archive) async fn simulate(app: &App, cfg: Arc<Config>, at: DateTime<Utc>) {
    worker::tick(app, cfg, at).await.unwrap();
}

pub(in crate::archive) async fn queue(
    app: &App,
    cfg: &Config,
    week: NaiveDate,
    card: &Value,
) -> String {
    let request = |body: Value| {
        enqueue(
            State(app.clone()),
            Extension(Some(Arc::new(cfg.clone()))),
            Path(week),
            Json(serde_json::from_value(body).unwrap()),
        )
    };
    let body = json!({"expected":card["expected"]});
    let id = request(body.clone()).await.unwrap().0["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(request(body).await.unwrap().0["id"], id);
    assert!(matches!(
        request(json!({"expected":card["expected"],"live":true})).await,
        Err(Error::Publication)
    ));
    id
}

pub(in crate::archive) async fn dry_run(app: &App, cfg: &Config, week: NaiveDate, card: &Value) {
    let id = queue(app, cfg, week, card).await;
    let cfg = Arc::new(cfg.clone());
    let scope = Extension(Some(cfg.clone()));
    let action = |cmd| control(State(app.clone()), scope.clone(), Json(cmd));
    let jobs = || list(State(app.clone()), scope.clone());
    let due = DateTime::parse_from_rfc3339(card["at"].as_str().unwrap())
        .unwrap()
        .to_utc();
    let tick = |now| worker::tick(app, cfg.clone(), now);
    tick(Utc::now()).await.unwrap();
    let job = jobs().await.unwrap().0;
    assert_eq!(job["jobs"][0]["phase"], "queued");
    assert_eq!(job["jobs"][0]["live"], false);
    assert_eq!(job["jobs"][0]["at"], card["at"]);
    let _ = action(Control::Pause).await.unwrap();
    tick(due).await.unwrap();
    assert_eq!(jobs().await.unwrap().0["jobs"][0]["phase"], "queued");
    let _ = action(Control::Resume).await.unwrap();
    tick(due).await.unwrap();
    assert_eq!(jobs().await.unwrap().0["jobs"][0]["phase"], "simulated");
    assert!(action(Control::Cancel { id }).await.is_err());
}

pub(in crate::archive) async fn stale(app: &App, cfg: &Config) {
    let cfg = Arc::new(cfg.clone());
    worker::tick(app, cfg.clone(), "2099-01-07T22:30:01Z".parse().unwrap())
        .await
        .unwrap();
    let data = list(State(app.clone()), Extension(Some(cfg)))
        .await
        .unwrap()
        .0;
    assert_eq!(data["jobs"][0]["phase"], "blocked");
    assert_eq!(data["jobs"][0]["problem"], "changed");
}

pub(in crate::archive) async fn cancel(app: &App, cfg: &Config, week: NaiveDate, card: &Value) {
    let id = queue(app, cfg, week, card).await;
    let scope = Extension(Some(Arc::new(cfg.clone())));
    let _ = control(
        State(app.clone()),
        scope.clone(),
        Json(Control::Cancel { id }),
    )
    .await
    .unwrap();
    let data = list(State(app.clone()), scope).await.unwrap().0;
    assert_eq!(data["jobs"][0]["phase"], "cancelled");
}
