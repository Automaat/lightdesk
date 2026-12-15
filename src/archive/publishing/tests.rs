use super::*;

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
