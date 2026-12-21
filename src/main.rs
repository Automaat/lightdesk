mod analysis;
mod archive;
mod audit;
mod content;
mod data;
mod experiments;
mod growth;
mod inbox;
mod legacy;
mod meta;
mod oauth;
mod ops;
mod sync;
mod traffic;
mod youtube;

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Request, State},
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use data::{Post, Report, report};
use std::{env, fs, sync::Arc};
use tokio::sync::Mutex;
use tokio_postgres::{Client, NoTls};
use tower_http::services::ServeDir;

const EXAMPLE: &str = include_str!("../examples/insights.csv");

#[derive(Debug)]
enum Error {
    Youtube,
    YoutubeDates,
    YoutubeLink,
    YoutubeChanged,
    Revoked,
    Studio,
    CutChanged,
    ReelLinkConflict,
    CutInput,
    StudioBusy,
    Content,
    ContentChanged,
    TopicChanged,
    Invalid,
    Account,
    Database,
    Meta,
    NotConnected,
    Busy,
    Sample,
    Quota(i64),
    Access,
    Storage,
    Temporary,
    History,
    Confirm,
    Week,
    Offline,
    Archive,
    Plan,
    PlanWeek,
    PlanChanged,
    Render,
    Copy,
    Journal,
    Experiment,
    Portfolio,
    PortfolioConflict,
    Interest,
    Partner,
    Kit,
    Master,
    Edition,
    EditionChanged,
    Inbox,
    TestChanged,
    Decision,
    Publication,
    Channel,
    Provider,
    Stale,
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::Youtube => (
                StatusCode::BAD_GATEWAY,
                "Nie udało się pobrać danych YouTube. Sprawdź zgodę, dostęp do obu API i limit zapytań.",
            ),
            Self::YoutubeDates => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Wybierz do 90 zakończonych dni od 2019 r. według czasu pacyficznego.",
            ),
            Self::YoutubeChanged => (
                StatusCode::CONFLICT,
                "Połączenie YouTube uległo zmianie. Sprawdź kanał i ponów próbę.",
            ),
            Self::YoutubeLink => (
                StatusCode::CONFLICT,
                "Odśwież raport. Wybierz dostępny Short i niepowiązaną publikację.",
            ),
            Self::Revoked => (
                StatusCode::PRECONDITION_FAILED,
                "Brak dostępu do kanału. Połącz YouTube ponownie.",
            ),
            Self::Studio => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Sprawdź połączenie ze Studio, narzędzie Cinebase i dostępność renderera. Otwórz ponownie montaż.",
            ),
            Self::CutChanged => (
                StatusCode::CONFLICT,
                "Zmieniono projekt, wybór materiałów lub prawa. Otwórz ponownie montaż i sprawdź wersję.",
            ),
            Self::ReelLinkConflict => (
                StatusCode::CONFLICT,
                "Sprawdź rolkę, zaakceptowaną wersję i dostęp do wyjazdów. Jeśli rolka ma już powiązanie, przywróć dostęp do jego wyjazdu przed zmianą.",
            ),
            Self::CutInput => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź długość napisu, dźwięk i zgodność szablonu z ujęciami.",
            ),
            Self::StudioBusy => (
                StatusCode::CONFLICT,
                "Studio renderuje inny film. Poczekaj na zakończenie i ponów próbę.",
            ),
            Self::Content => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź szkic, datę, źródło i format okładki. Limit kalendarza to 365 wpisów.",
            ),
            Self::ContentChanged => (
                StatusCode::CONFLICT,
                "Termin jest zajęty lub szkic się zmienił. Odśwież kalendarz i sprawdź wpisy.",
            ),
            Self::TopicChanged => (
                StatusCode::CONFLICT,
                "Publikacja lub temat uległy zmianie. Odśwież analizę.",
            ),
            Self::Quota(_) => (
                StatusCode::TOO_MANY_REQUESTS,
                "Limit Meta. Sprawdź termin kolejnej próby w ustawieniach.",
            ),
            Self::Access => (
                StatusCode::FORBIDDEN,
                "Połącz konto ponownie i zezwól na odczyt statystyk.",
            ),
            Self::Storage => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Nie udało się odczytać klucza lub zapisać połączenia.",
            ),
            Self::Temporary => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Meta chwilowo nie odpowiada. Spróbuj później.",
            ),
            Self::History => (StatusCode::CONFLICT, "Brak kolejnej strony historii."),
            Self::Offline => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Nie udało się odczytać wyjazdu. Zachowano ostatni stan archiwum.",
            ),
            Self::PlanWeek => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Podaj datę poniedziałku w formacie RRRR-MM-DD (lata 2000–2100).",
            ),
            Self::Plan => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź tydzień, ustawienia planu i dostępność materiałów.",
            ),
            Self::Channel => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź kanał, kadr, tekst, źródło i zgody. Przygotuj podgląd ponownie.",
            ),
            Self::Publication => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź akceptację, termin, format i kolejkę. Przy braku dostępu pobierz pliki ręcznie.",
            ),
            Self::TestChanged => (
                StatusCode::CONFLICT,
                "Eksperyment zmienił się. Odśwież listę i sprawdź grupy.",
            ),
            Self::Journal => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Nie udało się odczytać dziennika publikacji Cinebase. Sprawdź dane wyjazdu.",
            ),
            Self::Inbox => (
                StatusCode::CONFLICT,
                "Skrzynka się zmieniła. Odśwież widok i sprawdź wiadomości.",
            ),
            Self::Master => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Wybierz dokładnie ten eksport JPEG z Lightrooma, który jest w archiwum. Limit to 128 MiB i 100 megapikseli.",
            ),
            Self::Edition => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź dane oferty, rozdzielczość, akceptację i dostępny nakład.",
            ),
            Self::EditionChanged => (
                StatusCode::CONFLICT,
                "Odśwież oferty i sprawdź wersję zdjęcia, prawa, adres portfolio oraz zajęte formaty.",
            ),
            Self::Portfolio => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź dane portfolio, kwoty i format zdarzeń. Podaj tylko anonimowe identyfikatory.",
            ),
            Self::Partner => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź dane współpracy, etap i daty. Używaj nazw firm bez prywatnych danych kontaktowych.",
            ),
            Self::Kit => (
                StatusCode::CONFLICT,
                "Sprawdź pomiary Meta, wersję współpracy, treść, dostępność zdjęć i zgody. Przygotuj podgląd ponownie.",
            ),
            Self::Interest => (
                StatusCode::CONFLICT,
                "Sprawdź cel, czas realizacji i oznaczenie reklamy. Przed kolejną listą potwierdź popyt na pierwszą ofertę.",
            ),
            Self::PortfolioConflict => (
                StatusCode::CONFLICT,
                "Identyfikator jest zajęty lub dane zmieniły się. Odśwież portfolio i sprawdź wpisy.",
            ),
            Self::Experiment => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź hipotezę, warianty i podział publikacji. Każdy post może należeć tylko do jednej grupy tego testu.",
            ),
            Self::Decision => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź konto, wybrany wariant, zatwierdzenie tekstu i przyszłą godzinę w dniu publikacji.",
            ),
            Self::Copy => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź długość tekstów, opisy materiałów i potwierdzenie źródeł.",
            ),
            Self::Provider => (
                StatusCode::BAD_GATEWAY,
                "Nie udało się odczytać wyboru modelu. Skorzystaj z lokalnych propozycji lub własnego tekstu.",
            ),
            Self::Render => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Nie udało się przygotować podglądu. Sprawdź Cinebase, FFmpeg i kopie materiałów. Możesz ponowić próbę.",
            ),
            Self::PlanChanged => (
                StatusCode::CONFLICT,
                "Plan lub materiały zmieniły się. Odśwież tydzień i sprawdź propozycje oraz prawa.",
            ),
            Self::Archive => (
                StatusCode::BAD_REQUEST,
                "Sprawdź wyjazd, identyfikator i rodzaj powiązania.",
            ),
            Self::Stale => (
                StatusCode::CONFLICT,
                "Stan archiwum uległ zmianie. Odśwież wyjazd i sprawdź wersję materiału.",
            ),
            Self::Week => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Wybierz poniedziałek zakończonego tygodnia z pełnym oknem pomiaru.",
            ),
            Self::Confirm => (StatusCode::BAD_REQUEST, "Potwierdź usunięcie danych."),
            Self::Invalid => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Sprawdź nagłówki, daty, formaty i liczby. Maksymalnie 2000 unikalnych pomiarów z jednego konta.",
            ),
            Self::Sample => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "To plik demonstracyjny. Zastąp przykłady własnymi danymi i identyfikatorem konta.",
            ),
            Self::Account => (
                StatusCode::CONFLICT,
                "To inne konto niż zapisane w tej bazie.",
            ),
            Self::Database => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Baza danych jest niedostępna.",
            ),
            Self::Busy => (StatusCode::CONFLICT, "Synchronizacja już trwa."),
            Self::NotConnected => (
                StatusCode::PRECONDITION_FAILED,
                "Skonfiguruj dostęp do Meta na komputerze.",
            ),
            Self::Meta => (
                StatusCode::BAD_GATEWAY,
                "Nie udało się pobrać danych. Sprawdź token, ID konta, uprawnienia i limit Meta. Nie zapisano częściowego importu.",
            ),
        };
        (status, msg).into_response()
    }
}
impl From<tokio_postgres::Error> for Error {
    fn from(_: tokio_postgres::Error) -> Self {
        Self::Database
    }
}

#[derive(Clone)]
struct App {
    db: tokio_postgres::Config,
    meta: Option<Arc<meta::Meta>>,
    oauth: Option<Arc<oauth::OAuth>>,
    sync: Arc<Mutex<()>>,
}
impl App {
    async fn connect(&self) -> Result<Client, tokio_postgres::Error> {
        let (db, conn) = self.db.connect(NoTls).await?;
        tokio::spawn(async move {
            if conn.await.is_err() {
                eprintln!("Database connection closed")
            }
        });
        Ok(db)
    }

    async fn save(&self, rows: &[Post]) -> Result<(), Error> {
        data::validate(rows)?;
        let account = &rows[0].account_id;
        let mut db = self.connect().await?;
        let tx = db.transaction().await?;
        Self::bind(&tx, account).await?;
        Self::insert(&tx, rows).await?;
        tx.commit().await?;
        Ok(())
    }
    async fn bind(tx: &tokio_postgres::Transaction<'_>, account: &str) -> Result<(), Error> {
        if account == "100" {
            return Err(Error::Sample);
        }
        tx.execute(
            "INSERT INTO profile(account_id) VALUES($1) ON CONFLICT DO NOTHING",
            &[&account],
        )
        .await?;
        let current: String = tx
            .query_one("SELECT account_id FROM profile FOR UPDATE", &[])
            .await?
            .get(0);
        if current != account {
            return Err(Error::Account);
        }
        Ok(())
    }
    async fn insert(tx: &tokio_postgres::Transaction<'_>, rows: &[Post]) -> Result<(), Error> {
        let insert = tx.prepare(
            "INSERT INTO snapshots(media_id,observed_at,published_at,format,title,reach,saves,shares,
             follows,watch_ms,duration_s,caption_chars,boosted,audience,language,subject,hook,views,likes,comments,avg_watch_ms,skip_pct)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22) ON CONFLICT(media_id,observed_at) DO UPDATE SET
         published_at=excluded.published_at,format=excluded.format,title=excluded.title,
         reach=excluded.reach,saves=excluded.saves,shares=excluded.shares,
         follows=excluded.follows,
         watch_ms=excluded.watch_ms,
         duration_s=excluded.duration_s,
         caption_chars=excluded.caption_chars,
         boosted=excluded.boosted,
         audience=excluded.audience,
         language=excluded.language,
         subject=excluded.subject,
         hook=excluded.hook,
         views=excluded.views,
         likes=excluded.likes,
         comments=excluded.comments,
         avg_watch_ms=excluded.avg_watch_ms,
         skip_pct=excluded.skip_pct",
        ).await?;
        for p in rows {
            tx.execute(
                &insert,
                &[
                    &p.media_id,
                    &p.observed_at,
                    &p.published_at,
                    &p.format,
                    &p.title,
                    &p.reach,
                    &p.saves,
                    &p.shares,
                    &p.follows,
                    &p.watch_ms,
                    &p.duration_s,
                    &p.caption_chars,
                    &p.boosted,
                    &p.audience,
                    &p.language,
                    &p.subject,
                    &p.hook,
                    &p.views,
                    &p.likes,
                    &p.comments,
                    &p.avg_watch_ms,
                    &p.skip_pct,
                ],
            )
            .await?;
        }

        Ok(())
    }
}
fn post_row(r: tokio_postgres::Row) -> Post {
    Post {
        account_id: r.get("account_id"),
        media_id: r.get("media_id"),
        format: r.get("format"),
        title: r.get("title"),
        published_at: r.get("published_at"),
        observed_at: r.get("observed_at"),
        reach: r.get("reach"),
        saves: r.get("saves"),
        shares: r.get("shares"),
        follows: r.get("follows"),
        watch_ms: r.get("watch_ms"),
        duration_s: r.get("duration_s"),
        caption_chars: r.get("caption_chars"),
        boosted: r.get("boosted"),
        audience: r.get("audience"),
        language: r.get("language"),
        subject: r.get("subject"),
        hook: r.get("hook"),
        views: r.get("views"),
        likes: r.get("likes"),
        comments: r.get("comments"),
        avg_watch_ms: r.get("avg_watch_ms"),
        skip_pct: r.get("skip_pct"),
    }
}

async fn latest(app: &App) -> Result<Vec<Post>, Error> {
    let db = app.connect().await?;
    latest_in(&db).await
}

async fn latest_in(db: &impl tokio_postgres::GenericClient) -> Result<Vec<Post>, Error> {
    history_in(db, Some(2000)).await
}

async fn history_in(
    db: &impl tokio_postgres::GenericClient,
    limit: Option<i64>,
) -> Result<Vec<Post>, Error> {
    let rows = db
        .query(
            "SELECT * FROM (SELECT DISTINCT ON(media_id) * FROM snapshots
      ORDER BY media_id, observed_at DESC) latest CROSS JOIN profile
      ORDER BY published_at DESC,media_id LIMIT $1",
            &[&limit],
        )
        .await?;
    Ok(rows.into_iter().map(post_row).collect())
}

async fn dashboard(State(app): State<App>) -> Result<Json<Report>, Error> {
    let posts = latest(&app).await?;
    Ok(Json(report(posts, app.ready().await?, false)))
}
async fn import(State(app): State<App>, body: String) -> Result<Json<Report>, Error> {
    let _guard = app.guard()?;
    app.save(&data::parse(&body)?).await?;
    dashboard(State(app)).await
}
async fn demo(State(app): State<App>) -> Result<Json<Report>, Error> {
    Ok(Json(report(
        data::parse(EXAMPLE)?,
        app.ready().await?,
        true,
    )))
}
fn denied(req: &Request<Body>) -> bool {
    let header = |name: &str| req.headers().get(name).and_then(|v| v.to_str().ok());
    !matches!(header("host"), Some("127.0.0.1:8790" | "localhost:8790"))
        || (matches!(header("sec-fetch-site"), Some("cross-site" | "same-site"))
            && !(req.method() == Method::GET && req.uri().path() == "/"))
        || (req.method() == Method::POST && header("x-lightdesk") != Some("1"))
}
async fn local(req: Request<Body>, next: Next) -> Response {
    if denied(&req) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

async fn private_headers(req: Request<Body>, next: Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert("referrer-policy", "no-referrer".parse().unwrap());
    res.headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    res.headers_mut()
        .insert("x-frame-options", "DENY".parse().unwrap());
    res.headers_mut()
        .insert("x-content-type-options", "nosniff".parse().unwrap());
    res
}

fn config_dir() -> Option<std::path::PathBuf> {
    env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config/lightdesk"))
}

fn database() -> Result<tokio_postgres::Config> {
    let mut db = tokio_postgres::Config::new();
    let password = env::var("LIGHTDESK_DB_PASSWORD")
        .ok()
        .or_else(|| {
            let content = fs::read_to_string(config_dir()?.join("db.env")).ok()?;
            Some(
                content
                    .trim()
                    .strip_prefix("LIGHTDESK_DB_PASSWORD=")?
                    .to_owned(),
            )
        })
        .context("run mise run setup first")?;
    let port = 55439;
    #[cfg(test)]
    let port = env::var("LIGHTDESK_TEST_DB_PORT").map_or(Ok(port), |s| s.parse())?;
    db.host("127.0.0.1")
        .port(port)
        .user("lightdesk")
        .dbname("lightdesk")
        .password(password);
    Ok(db)
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [] => {}
        [arg] if arg == "mcp" => return archive::agent::serve(database()?).await,
        [arg] if arg == "legacy-preview" => return legacy::run(),
        [arg] if arg == "backup" => return ops::backup::run(None),
        [arg, id] if arg == "restore" => return ops::backup::run(Some(id)),
        _ => anyhow::bail!("usage: lightdesk [mcp | legacy-preview | backup | restore ID]"),
    }
    let db = database()?;
    let app = App {
        db,
        oauth: oauth::OAuth::load()?.map(Arc::new),
        meta: meta::Meta::from_env()?.map(Arc::new),
        sync: Arc::default(),
    };
    let mut waiting = false;
    let db = loop {
        match app.connect().await {
            Ok(client) => break client,
            Err(error) if error.as_db_error().is_some() => {
                anyhow::bail!("PostgreSQL rejected startup")
            }
            Err(_) => {
                if !waiting {
                    eprintln!("Waiting for local PostgreSQL");
                    waiting = true;
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        }
    };
    db.batch_execute(include_str!("schema.sql"))
        .await
        .map_err(|_| anyhow::anyhow!("Lightdesk schema migration failed"))?;
    drop(db);
    let archive = archive::Config::load()?;
    let youtube = youtube::Service::load();
    let routes = Router::new()
        .merge(youtube.routes())
        .route(
            "/api/agent/instagram-history",
            get(archive::agent::instagram_history),
        )
        .route("/api/agent/youtube-history", get(archive::agent::history))
        .route(
            "/api/agent/editorial-strategy",
            get(archive::agent::strategy),
        )
        .route(
            "/api/agent/cross-platform-insights",
            get(archive::agent::cross_platform),
        )
        .route("/api/health", get(ops::health))
        .route("/api/operations", get(ops::status))
        .merge(archive::studio::routes(archive::studio::Studio::load()?))
        .layer(axum::Extension(archive.clone().map(Arc::new)))
        .route("/api/report", get(dashboard))
        .route("/api/analysis", get(analysis::read))
        .route("/api/growth", get(growth::read))
        .route("/api/trends", post(growth::update))
        .route("/api/traffic", post(traffic::refresh))
        .route("/api/topics", post(analysis::save))
        .route("/api/audit", get(audit::weekly))
        .route("/api/demo", get(demo))
        .route("/api/import", post(import))
        .merge(content::routes())
        .merge(experiments::routes())
        .merge(inbox::routes())
        .merge(sync::routes().layer(axum::Extension(youtube.clone())))
        .merge(archive::routes(
            archive.clone(),
            archive::renders::Engine::load()?,
        ))
        .route(
            "/example.csv",
            get(|| async {
                (
                    [
                        ("content-type", "text/csv; charset=utf-8"),
                        ("content-disposition", "attachment; filename=lightdesk.csv"),
                    ],
                    EXAMPLE,
                )
            }),
        )
        .fallback_service(ServeDir::new("web/build"))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .layer(middleware::from_fn(private_headers))
        .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8790").await?;
    ops::access::start(&app, routes.clone()).await?;
    let routes = routes.layer(middleware::from_fn(local));
    inbox::start(&app).await?;
    if let Some(cfg) = archive {
        tokio::spawn(archive::publishing::worker(app.clone(), Arc::new(cfg)));
    }
    tokio::spawn(youtube::worker(app.clone(), youtube));
    tokio::spawn(traffic::worker(app.clone()));
    tokio::spawn(sync::worker(app));
    println!("Lightdesk http://127.0.0.1:8790");
    axum::serve(listener, routes).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_same_origin_writes() {
        let mut r = Request::builder()
            .method("POST")
            .header("Host", "localhost:8790")
            .body(Body::empty())
            .unwrap();
        assert!(denied(&r));
        r.headers_mut().insert("x-lightdesk", "1".parse().unwrap());
        assert!(!denied(&r));
        r.headers_mut()
            .insert("sec-fetch-site", "cross-site".parse().unwrap());
        assert!(denied(&r));
        r.headers_mut()
            .insert("host", "example.invalid".parse().unwrap());
        r.headers_mut().remove("sec-fetch-site");
        assert!(denied(&r));
    }
    #[test]
    fn only_landing_accepts_external_navigation() {
        for (path, allowed) in [
            (oauth::CALLBACK, false),
            ("/", true),
            ("/api/export", false),
            ("/api/instagram", false),
        ] {
            let request = Request::builder()
                .uri(path)
                .header("host", "127.0.0.1:8790")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap();
            assert_eq!(!denied(&request), allowed);
        }
    }
    #[tokio::test]
    async fn database_snapshots() {
        if env::var_os("LIGHTDESK_DB_TEST").is_none() {
            return;
        }
        let mut db = database().unwrap();
        let schema = format!("test_{}", chrono::Utc::now().timestamp_micros());
        db.options(format!("-c search_path={schema}"));
        let app = App {
            db,
            meta: None,
            oauth: None,
            sync: Arc::default(),
        };
        let client = app.connect().await.unwrap();
        client
            .batch_execute(&format!("CREATE SCHEMA {schema}"))
            .await
            .unwrap();
        client
            .batch_execute(include_str!("schema.sql"))
            .await
            .unwrap();
        let mut rows = data::parse(EXAMPLE).unwrap();
        assert!(matches!(app.save(&rows).await, Err(Error::Sample)));
        for row in &mut rows {
            row.account_id = "101".into();
        }
        app.save(&rows).await.unwrap();
        app.save(&rows).await.unwrap();
        let mut revised = rows[0].clone();
        revised.observed_at += chrono::Duration::days(1);
        revised.saves = Some(240);
        app.save(&[revised]).await.unwrap();
        app.save(&rows).await.unwrap();
        let latest = dashboard(State(app.clone())).await.unwrap().0;
        assert_eq!(latest.posts.len(), 9);
        assert_eq!(latest.posts[0].saves, Some(240));
        rows[0].account_id = "102".into();
        assert!(matches!(app.save(&rows[..1]).await, Err(Error::Account)));
        let n: i64 = client
            .query_one("SELECT count(*) FROM snapshots", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(n, 10);
        client
            .batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
            .await
            .unwrap();
    }
}
