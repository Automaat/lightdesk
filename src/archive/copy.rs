mod compose;
mod desk;

pub(super) async fn reviewed(app: &App, scope: Scope, week: NaiveDate) -> Result<Value, Error> {
    Ok(desk::list(State(app.clone()), scope, Path(week)).await?.0)
}
use super::{
    App, Config, Error, Json, Path, Reply, Router, Scope, State, Value, get, json, planner, post,
    renders,
};
use axum::extract::Query;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route(
            "/api/plan/{week}/review",
            get(desk::list).post(desk::decide),
        )
        .route("/api/plan/{week}/copy/{day}", get(read).post(save))
        .route("/api/plan/{week}/copy/{day}/draft", post(draft))
        .route("/api/plan/{week}/copy/{day}/speech", post(speech))
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Language {
    language: String,
}

#[derive(Serialize, Clone)]
struct Fact {
    asset: String,
    trip: String,
    revision: String,
    kind: String,
    topic: String,
    place: String,
    camera: Option<String>,
    exposure: Option<String>,
}

struct Review {
    library: String,
    plan: String,
    week: NaiveDate,
    day: i16,
    language: String,
    goal: String,
    binding: String,
    creative: Option<String>,
    audio: Option<String>,
    cover: usize,
    format: String,
    facts: Vec<Fact>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct Text {
    hook: String,
    caption: String,
    alt: Vec<String>,
    cta: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Notes {
    voice: String,
    cue: Option<(String, i64)>,
    visual: Vec<String>,
    technical: bool,
    location: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    notes: Notes,
    text: Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    binding: String,
    expected: String,
    content: Content,
    approve: bool,
}

fn valid(s: &str, limit: usize) -> bool {
    s.chars().count() <= limit && !s.chars().any(|c| c.is_control() && c != '\n')
}

impl Notes {
    fn check(&self, count: usize) -> Result<(), Error> {
        if self.visual.len() != count
            || !valid(&self.voice, 1000)
            || self.visual.iter().any(|s| !valid(s, 500))
        {
            return Err(Error::Copy);
        }
        Ok(())
    }
}

impl Content {
    fn check(&self, count: usize, approve: bool) -> Result<(), Error> {
        self.notes.check(count)?;
        let t = &self.text;
        if t.alt.len() != count
            || !valid(&t.caption, 2200)
            || !valid(&t.hook, 240)
            || !valid(&t.cta, 300)
            || [&t.hook, &t.caption, &t.cta]
                .into_iter()
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
                .chars()
                .count()
                > 2200
            || t.alt.iter().any(|s| !valid(s, 800))
            || (approve
                && (t.caption.trim().is_empty() || t.alt.iter().any(|s| s.trim().is_empty())))
        {
            return Err(Error::Copy);
        }
        Ok(())
    }
}

fn hydrate(cfg: &Config, mut reviews: Vec<Review>) -> Result<Vec<Review>, Error> {
    let mut facts = reviews
        .iter_mut()
        .flat_map(|r| r.facts.iter_mut())
        .collect::<Vec<_>>();
    let db = rusqlite::Connection::open_with_flags(
        &cfg.catalog,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|_| Error::Offline)?;
    let mut query = db
        .prepare(
            "SELECT json_extract(i.metadata,'$.camera'),e.image
         FROM indexed_media i JOIN trip_sources s ON s.collection=i.collection
         LEFT JOIN exports e ON e.asset=i.id WHERE s.trip=? AND i.id=? AND i.start_ms=0",
        )
        .map_err(|_| Error::Offline)?;
    for trip in facts
        .iter()
        .map(|f| f.trip.clone())
        .collect::<BTreeSet<_>>()
    {
        let id = trip.parse().map_err(|_| Error::Archive)?;
        let items = cfg.read(id).map_err(|_| Error::Offline)?;
        for fact in facts.iter_mut().filter(|f| f.trip == trip) {
            let asset = fact.asset.parse::<i64>().map_err(|_| Error::Archive)?;
            if !items
                .get(&asset)
                .is_some_and(|a| a.revision == fact.revision && a.kind == fact.kind)
            {
                return Err(Error::PlanChanged);
            }
            let (camera, exposure) = query
                .query_row([id, asset], |row| {
                    let camera = row.get::<_, Option<String>>(0)?.filter(|s| {
                        !s.trim().is_empty()
                            && valid(s, 64)
                            && s.chars()
                                .all(|c| c.is_alphanumeric() || " ._-()".contains(c))
                    });
                    let label = row
                        .get_ref(1)?
                        .as_blob()
                        .ok()
                        .and_then(cinebase_catalog::exposure_label);
                    Ok((camera, label))
                })
                .map_err(|_| Error::Offline)?;
            fact.camera = camera;
            fact.exposure = exposure;
        }
    }
    for r in &mut reviews {
        r.binding = renders::hash(
            json!([
                r.library, r.week, r.day, r.plan, r.creative, r.language, r.facts
            ])
            .to_string()
            .as_bytes(),
        );
    }
    Ok(reviews)
}

// Resolve a single editor or the whole week from one plan, one set of renders
// and one catalog read per trip, even when cards share carousel slides.
async fn prepare(
    app: &App,
    scope: Scope,
    week: NaiveDate,
    only: Option<(u8, String)>,
) -> Result<Vec<Review>, Error> {
    let cfg = scope.0.clone().ok_or(Error::Archive)?;
    let plan = planner::read(State(app.clone()), scope, Path(week))
        .await?
        .0;
    if plan["approved"] != true {
        return Err(Error::PlanChanged);
    }
    let versions = renders::current_versions(app, &cfg, week, &plan).await?;
    let mut rows = vec![];
    for card in plan["cards"].as_array().ok_or(Error::Plan)? {
        let day = card["slot"]["day"].as_u64().ok_or(Error::Plan)? as u8;
        let language = match &only {
            Some((id, _)) if *id != day => continue,
            Some((_, lang)) => lang.clone(),
            None => card["slot"]["language"]
                .as_str()
                .ok_or(Error::Plan)?
                .to_owned(),
        };
        let selected = versions
            .iter()
            .find(|v| v["chosen"] == true && v["request"]["day"] == day);
        rows.push(prepare_card(
            &cfg, week, &plan, card, day, language, selected,
        )?);
    }
    if rows.is_empty() {
        return Err(Error::Plan);
    }
    tokio::task::spawn_blocking(move || hydrate(&cfg, rows))
        .await
        .map_err(|_| Error::Offline)?
}

async fn review(
    app: &App,
    scope: Scope,
    (week, day): (NaiveDate, u8),
    lang: Language,
) -> Result<Review, Error> {
    if !matches!(lang.language.as_str(), "pl" | "en") {
        return Err(Error::Copy);
    }
    prepare(app, scope, week, Some((day, lang.language)))
        .await?
        .pop()
        .ok_or(Error::Plan)
}

fn prepare_card(
    cfg: &Config,
    week: NaiveDate,
    plan: &Value,
    card: &Value,
    day: u8,
    language: String,
    selected: Option<&Value>,
) -> Result<Review, Error> {
    let order = selected
        .as_ref()
        .and_then(|v| v["request"]["order"].as_array())
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(&card["slot"]));
    let mut facts = Vec::new();
    for r in order {
        let a = plan["choices"]
            .as_array()
            .and_then(|v| {
                v.iter().find(|a| {
                    a["asset"] == r["asset"] && a["revision"] == r["revision"] && a["ready"] == true
                })
            })
            .ok_or(Error::PlanChanged)?;
        let field = |key: &str| a[key].as_str().unwrap_or_default().to_owned();
        facts.push(Fact {
            asset: field("asset"),
            trip: field("trip"),
            revision: field("revision"),
            kind: field("kind"),
            topic: field("topic"),
            place: field("place"),
            camera: None,
            exposure: None,
        });
    }
    let creative = selected
        .as_ref()
        .and_then(|v| v["version"].as_str())
        .map(str::to_owned);
    let format = selected
        .as_ref()
        .and_then(|v| v["request"]["kind"].as_str())
        .unwrap_or("plan")
        .to_owned();
    Ok(Review {
        library: cfg.library.clone(),
        plan: plan["version"].as_str().ok_or(Error::Plan)?.into(),
        week,
        day: day.into(),
        language,
        goal: card["slot"]["goal"].as_str().ok_or(Error::Plan)?.into(),
        binding: String::new(),
        creative,
        cover: selected
            .and_then(|v| v["request"]["cover"].as_u64())
            .map(|n| n as usize)
            .unwrap_or(if format == "makingof" {
                order.len() - 1
            } else {
                0
            }),
        audio: selected
            .and_then(|v| v["request"]["audio"]["mode"].as_str())
            .map(str::to_owned),
        format,
        facts,
    })
}

type Slot = Path<(NaiveDate, u8)>;

async fn read(
    State(app): State<App>,
    scope: Scope,
    Path(pos): Slot,
    Query(lang): Query<Language>,
) -> Reply {
    let r = review(&app, scope, pos, lang).await?;
    let sql =
        "SELECT version::text,content,approved FROM editorial_copy WHERE library=$1 AND binding=$2";
    let row = app
        .connect()
        .await?
        .query_opt(sql, &[&r.library, &r.binding])
        .await?;
    let (version, content, approved) = match row {
        Some(row) => (
            row.get::<_, String>(0),
            Some(serde_json::from_str::<Content>(row.get(1)).map_err(|_| Error::Database)?),
            row.get::<_, bool>(2),
        ),
        None => (String::new(), None, false),
    };
    Ok(Json(
        json!({"binding":r.binding,"plan":r.plan,"creative":r.creative,"format":r.format,
        "facts":r.facts,"version":version,"content":content,"approved":approved,
        "provider":compose::provider().is_some()}),
    ))
}

async fn save(
    State(app): State<App>,
    scope: Scope,
    Path(pos): Slot,
    Query(lang): Query<Language>,
    Json(input): Json<Save>,
) -> Reply {
    let _guard = app.guard()?;
    let r = review(&app, scope, pos, lang).await?;
    if r.binding != input.binding {
        return Err(Error::PlanChanged);
    }
    if input.approve
        && let Some(id) = &r.creative
        && !renders::intact(&app.connect().await?, id).await?
    {
        return Err(Error::PlanChanged);
    }
    input.content.check(r.facts.len(), input.approve)?;
    if let Some((id, start)) = &input.content.notes.cue
        && (*start < 0 || !r.facts.iter().any(|f| f.kind == "video" && f.asset == *id))
    {
        return Err(Error::Copy);
    }
    let trips = r
        .facts
        .iter()
        .map(|f| f.trip.parse::<i64>().map_err(|_| Error::Archive))
        .collect::<Result<Vec<_>, _>>()?;
    let body = serde_json::to_string(&input.content).map_err(|_| Error::Copy)?;
    let sql = "INSERT INTO editorial_copy AS old(library,monday,day,language,trips,plan_version,binding,content,approved)
        SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9 WHERE $10::text='' OR EXISTS(
            SELECT 1 FROM editorial_copy WHERE library=$1 AND binding=$7 AND version::text=$10)
        ON CONFLICT(library,binding) DO UPDATE SET content=excluded.content,approved=excluded.approved,
            version=excluded.version WHERE old.version::text=$10 RETURNING version::text";
    let row = app
        .connect()
        .await?
        .query_opt(
            sql,
            &[
                &r.library,
                &r.week,
                &r.day,
                &r.language,
                &trips,
                &r.plan,
                &r.binding,
                &body,
                &input.approve,
                &input.expected,
            ],
        )
        .await?
        .ok_or(Error::PlanChanged)?;
    Ok(Json(
        json!({"version":row.get::<_,String>(0),"approved":input.approve}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    binding: String,
    notes: Notes,
    provider: bool,
}

async fn draft(
    State(app): State<App>,
    scope: Scope,
    Path(pos): Slot,
    Query(lang): Query<Language>,
    Json(input): Json<Draft>,
) -> Reply {
    let cfg = scope.0.clone().ok_or(Error::Archive)?;
    let r = review(&app, scope, pos, lang).await?;
    if r.binding != input.binding {
        return Err(Error::PlanChanged);
    }
    input.notes.check(r.facts.len())?;
    let trips: Vec<_> = cfg.trips.iter().copied().collect();
    // Learn length and punctuation locally without copying earlier captions into a new story.
    let rows = app
        .connect()
        .await?
        .query(
            "SELECT c.content FROM editorial_copy c
        JOIN weekly_plans p USING(library,monday) WHERE c.library=$1 AND c.language=$2
        AND c.approved AND c.trips <@ $3 AND p.trips <@ $3 AND p.version::text=c.plan_version
        ORDER BY c.version DESC LIMIT 10",
            &[&r.library, &r.language, &trips],
        )
        .await?;
    let examples = rows
        .iter()
        .map(|row| serde_json::from_str::<Content>(row.get(0)).map_err(|_| Error::Database))
        .collect::<Result<Vec<_>, _>>()?;
    compose::generate(&app, &r, &input, &examples).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Speech {
    binding: String,
    asset: String,
}

async fn speech(
    State(app): State<App>,
    scope: Scope,
    Path(pos): Slot,
    Query(lang): Query<Language>,
    Json(input): Json<Speech>,
) -> Reply {
    let cfg = scope.0.clone().ok_or(Error::Archive)?;
    let r = review(&app, scope, pos, lang).await?;
    if r.binding != input.binding
        || !r
            .facts
            .iter()
            .any(|f| f.asset == input.asset && f.kind == "video")
    {
        return Err(Error::PlanChanged);
    }
    let id = input.asset.parse().map_err(|_| Error::Archive)?;
    let cues = tokio::task::spawn_blocking(move || {
        let db = cinebase_catalog::Catalog::read_view(&cfg.catalog)?;
        db.speech(id)
    })
    .await
    .map_err(|_| Error::Offline)?
    .map_err(|_| Error::Offline)?;
    Ok(Json(
        json!({"cues":cues.into_iter().filter(|c|valid(&c.text,500)).take(20).collect::<Vec<_>>()}),
    ))
}
