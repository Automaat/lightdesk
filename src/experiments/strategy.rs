use super::*;
use crate::{analysis, audit, growth, latest_in, youtube::history};
use chrono::Timelike;
use schemars::JsonSchema;

#[derive(Serialize, JsonSchema)]
pub(crate) struct Report {
    version: u8,
    state: &'static str,
    protocol: &'static str,
    reference: Option<Reference>,
    #[serde(flatten)]
    update: growth::Update,
    pub ideas: Vec<Idea>,
    youtube: Option<Youtube>,
}

#[derive(Serialize, JsonSchema)]
struct Reference {
    published_at: String,
    format: String,
    untrusted_title: Option<String>,
    untrusted_topic: Option<String>,
    withheld: Vec<&'static str>,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct Idea {
    #[serde(skip)]
    confirmed_result: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    untrusted_trend: Option<growth::Item>,
    observation: String,
    limitation: &'static str,
    design: Design,
    repeat_test: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct Youtube {
    untrusted_title: Option<String>,
    published_at: Option<String>,
    fetched_at: String,
    video_ref: String,
    views: Option<u64>,
    hypothesis: &'static str,
    test: &'static str,
}

fn proposal(format: &str, factor: Factor, observation: String, limitation: &'static str) -> Idea {
    let (hypothesis, metric, a, b) = match factor {
        Factor::Series => (
            "Czy kolejny odcinek o tym samym temacie zachęci do zapisu?",
            Metric::Saves,
            "Odcinek z numerem serii",
            "Samodzielna historia",
        ),
        Factor::Opening => (
            "Czy pokazanie gotowego zdjęcia na początku wydłuży oglądanie?",
            Metric::Watch,
            "Gotowe zdjęcie na początku",
            "Najpierw scena w terenie",
        ),
        Factor::Exif => (
            "Czy podanie ustawień aparatu zachęci do zapisu?",
            Metric::Saves,
            "Z parametrami ekspozycji",
            "Bez parametrów ekspozycji",
        ),
        Factor::Presence => (
            "Czy obecność fotografa w kadrze zachęci do udostępnienia?",
            Metric::Shares,
            "Fotograf w kadrze",
            "Sam krajobraz",
        ),
        Factor::Timing => (
            "Czy zmiana pory publikacji wpłynie na liczbę zapisów?",
            Metric::Saves,
            "06–09 UTC",
            "18–21 UTC",
        ),
    };
    Idea {
        confirmed_result: false,
        untrusted_trend: None,
        observation,
        limitation,
        repeat_test: None,
        design: Design {
            format: format.into(),
            factor,
            hypothesis: hypothesis.into(),
            metric,
            variants: [a.into(), b.into()],
        },
    }
}

fn from_radar(mut items: Vec<growth::Item>) -> Vec<Idea> {
    use growth::Focus;
    items.sort_by_key(|item| item.age_days);
    let mut ideas = Vec::new();
    for focus in [Focus::Photography, Focus::Travel] {
        let Some(index) = items
            .iter()
            .position(|item| item.trend.focus == Some(focus))
        else {
            continue;
        };
        let item = items.remove(index);
        let (format, factor, fit) = match (focus, item.trend.metric.as_str()) {
            (Focus::Photography, "skip") => (
                "reel",
                Factor::Opening,
                "Fotografia · pokaż efekt sesji przed kulisami. Sprawdź czas oglądania osobno od pominięć.",
            ),
            (Focus::Travel, "skip") => (
                "reel",
                Factor::Opening,
                "Podróże · porównaj widok z celu wyprawy z początkiem trasy. Mierz czas oglądania osobno od pominięć.",
            ),
            (Focus::Photography, "shares") => (
                "image",
                Factor::Presence,
                "Fotografia · w tej samej kompozycji użyj sylwetki fotografa jako punktu odniesienia dla skali.",
            ),
            (Focus::Travel, "shares") => (
                "carousel",
                Factor::Presence,
                "Podróże · sprawdź, czy obecność autora w pierwszym kadrze pomaga opowiedzieć o miejscu.",
            ),
            (Focus::Photography, _) => (
                "carousel",
                Factor::Exif,
                "Fotografia · do zdjęć z sesji dodaj ustawienia, które pozwolą odtworzyć efekt. Sprawdź zapisy.",
            ),
            (Focus::Travel, _) => (
                "carousel",
                Factor::Series,
                "Podróże · podziel trasę na etapy. Sprawdź zapisy relacji oznaczonych numerem odcinka.",
            ),
        };
        let mut idea = proposal(
            format,
            factor,
            fit.into(),
            "Sygnał z rynku. Nie opisuje wyników konta. Test mierzy tylko wskazaną miarę na Instagramie.",
        );
        if focus == Focus::Travel && factor == Factor::Opening {
            idea.design.hypothesis =
                "Czy widok z celu wyprawy na początku wydłuży oglądanie?".into();
            idea.design.variants = [
                "Najpierw widok z celu".into(),
                "Najpierw początek trasy".into(),
            ];
        }
        idea.untrusted_trend = Some(item);
        ideas.push(idea);
    }
    ideas
}

fn from_history(post: &Post, topic: Option<&str>, posts: &[Post]) -> (Reference, Idea) {
    let mut withheld = Vec::new();
    let title = analysis::label(
        &post.media_id,
        "untrusted_title",
        Some(&post.title),
        &mut withheld,
    );
    let topic = analysis::label(
        &post.media_id,
        "untrusted_topic",
        topic.or(post.subject.as_deref()),
        &mut withheld,
    );
    let recurring = title.as_ref().is_some_and(|label| {
        !label.trim().is_empty()
            && posts.iter().any(|other| {
                other.media_id != post.media_id
                    && other.boosted != Some(true)
                    && other.format == post.format
                    && analysis::label(
                        &other.media_id,
                        "untrusted_title",
                        Some(&other.title),
                        &mut Vec::new(),
                    )
                    .as_ref()
                        == Some(label)
            })
    });
    let (factor, observation) = if topic.is_some() {
        (
            Factor::Series,
            "Publikacja ma opisany temat. Wróć do niego w kolejnych materiałach.",
        )
    } else if recurring {
        (
            Factor::Series,
            "Ten sam początek tytułu występuje w co najmniej dwóch publikacjach tego formatu. Sprawdź, czy to temat na serię.",
        )
    } else if title.as_ref().is_some_and(|s| s.contains('?'))
        && matches!(post.format.as_str(), "reel" | "video")
    {
        (
            Factor::Opening,
            "W tytule filmu jest pytanie. Sprawdź dwa sposoby pokazania odpowiedzi.",
        )
    } else {
        (
            Factor::Timing,
            "Punktem wyjścia jest pora publikacji. Powtórz temat w porównywalne dni tygodnia.",
        )
    };
    let mut idea = proposal(
        &post.format,
        factor,
        observation.into(),
        "Tytuł, temat i data nie potwierdzają efektu ani treści pierwszego kadru.",
    );
    if factor == Factor::Timing {
        let start = post.published_at.hour() / 3 * 3;
        let window = |h| format!("{h:02}–{:02} UTC", h + 3);
        idea.design.variants = [window(start), window((start + 12) % 24)];
    }
    (
        Reference {
            published_at: post.published_at.to_rfc3339(),
            format: post.format.clone(),
            untrusted_title: title,
            untrusted_topic: topic,
            withheld,
        },
        idea,
    )
}

// Keep the editor's free-form hypotheses and variant labels in the operator UI.
fn repeat(test: &Value) -> Option<Idea> {
    let i = test["repeat"].as_u64()? as usize;
    let [a, b] = [&test["arms"][0], &test["arms"][1]];
    let id = test["id"].as_str()?;
    let design = &test["design"];
    let variant = ["A", "B"][i];
    Some(Idea {
        confirmed_result: false,
        untrusted_trend: None,
        observation: format!(
            "Test {id} · mediany po 7 dniach: A {:.2} (n={}), B {:.2} (n={}). Wyższe wartości w grupie {variant}, zakresy bez części wspólnej.",
            a["median"].as_f64()?,
            a["n"],
            b["median"].as_f64()?,
            b["n"]
        ),
        limitation: "Opis przypisanych grup. Różnice mogą wynikać z doboru materiałów.",
        repeat_test: Some(id.into()),
        design: Design {
            format: design["format"].as_str()?.into(),
            factor: serde_json::from_value(design["factor"].clone()).ok()?,
            metric: serde_json::from_value(design["metric"].clone()).ok()?,
            hypothesis: format!(
                "Czy wariant {variant} z testu {id} ponownie uzyska wyższą medianę na nowych publikacjach?"
            ),
            variants: ["A", "B"].map(|arm| format!("Wariant {arm} z testu {id}")),
        },
    })
}

async fn youtube(app: &App) -> Result<Option<Youtube>, Error> {
    let page = history::read(
        app,
        history::Args {
            section: Some("catalog".into()),
            ..Default::default()
        },
    )
    .await?;
    Ok(page.rows.iter().find_map(|row| {
        if row["state"] != "available" {
            return None;
        }
        Some(Youtube {
            untrusted_title: row["untrusted_title"].as_str().map(String::from),
            published_at: row["published_at"].as_str().map(String::from),
            fetched_at: row["fetched_at"].as_str()?.into(),
            video_ref: row["video_ref"].as_str()?.into(),
            views: row["viewCount"].as_u64(),
            hypothesis: "Czy w kolejnym filmie na ten temat widzowie zostaną do prezentacji zdjęcia?",
            test: "Pokaż zdjęcie przed opisem miejsca. Po 7 dniach sprawdź dostępne punkty retencji w YouTube. Sam katalog nie wyjaśnia zachowania widzów.",
        })
    }))
}

pub(super) async fn panel(State(app): State<App>) -> Result<Json<Report>, Error> {
    read(&app).await.map(Json)
}

pub(crate) async fn read(app: &App) -> Result<Report, Error> {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let cfg = crate::archive::Config::load().ok().flatten();
    let mut report = instagram(&tx, cfg.as_ref()).await?;
    tx.commit().await?;
    report.youtube = youtube(app).await?;
    Ok(report)
}

pub(crate) struct Suggestion {
    pub format: String,
    pub reason: String,
}

pub(crate) async fn weekly(
    tx: &tokio_postgres::Transaction<'_>,
    cfg: &crate::archive::Config,
) -> Result<Vec<Suggestion>, Error> {
    let mut ideas = instagram(tx, Some(cfg)).await?.ideas;
    ideas.sort_by_key(|idea| idea.untrusted_trend.is_none());
    Ok(ideas
        .into_iter()
        .map(|idea| Suggestion {
            format: idea.design.format,
            reason: if idea.untrusted_trend.is_some() {
                format!("Radar · {}", idea.observation)
            } else if idea.confirmed_result {
                idea.observation
            } else {
                format!("Hipoteza z historii konta · {}", idea.design.hypothesis)
            },
        })
        .collect())
}

async fn follow_up(
    tx: &tokio_postgres::Transaction<'_>,
    cfg: &crate::archive::Config,
) -> Result<Option<Idea>, Error> {
    let trips: Vec<_> = cfg.trips.iter().copied().collect();
    let row=tx.query_opt("SELECT s.format,s.saves,s.reach FROM confirmed_posts p
        CROSS JOIN LATERAL (SELECT format,saves,reach,boosted FROM snapshots WHERE media_id=p.media AND published_at=p.published_at
            AND observed_at BETWEEN p.published_at+interval '168 hours' AND least(now(),p.published_at+interval '180 hours')
            AND num_nonnulls(reach,saves,shares)>0 ORDER BY observed_at LIMIT 1) s
        WHERE p.library=$1 AND p.trips <@ $2 AND s.boosted IS FALSE AND s.reach>0 AND s.saves IS NOT NULL
        ORDER BY p.published_at DESC,p.media LIMIT 1",&[&cfg.library,&trips]).await?;
    Ok(row.map(|r| {
        let mut idea = proposal(
            r.get(0),
            Factor::Series,
            format!(
                "Po 7 dniach · {} zapisów, zasięg {}. Sprawdź kolejny odcinek z numerem serii.",
                r.get::<_, i64>(1),
                r.get::<_, i64>(2)
            ),
            "Jedna potwierdzona publikacja organiczna. Nie dowodzi skuteczności serii.",
        );
        idea.confirmed_result = true;
        idea
    }))
}

async fn instagram(
    tx: &tokio_postgres::Transaction<'_>,
    cfg: Option<&crate::archive::Config>,
) -> Result<Report, Error> {
    let posts = latest_in(tx).await?;
    let mut ideas = Vec::new();
    if let Some(cfg) = cfg
        && let Some(idea) = follow_up(tx, cfg).await?
    {
        ideas.push(idea);
    }
    let mut reference = None;
    let mut state = "insufficient";
    if let Some(post) = posts.iter().find(|p| p.boosted != Some(true)) {
        let topic = tx
            .query_opt(
                "SELECT topic FROM post_topics WHERE media_id=$1",
                &[&post.media_id],
            )
            .await?;
        let (source, idea) = from_history(post, topic.as_ref().map(|r| r.get(0)), &posts);
        reference = Some(source);
        let tests = results(tx).await?;
        if let Some(retest) = tests.iter().find_map(repeat) {
            ideas.push(retest);
        }
        if let Some((format, up, observation)) = audit::saves_signal(tx).await? {
            ideas.push(proposal(
                &format,
                if up { Factor::Series } else { Factor::Exif },
                observation,
                "Zmiana tygodniowa nie wskazuje przyczyny. Tematy i odbiorcy mogli się różnić.",
            ));
        }
        if let Some((signal, observation)) = growth::signal(&posts) {
            ideas.push(proposal(
                "reel",
                if signal == "opening" {
                    Factor::Opening
                } else {
                    Factor::Exif
                },
                observation,
                "Najnowsze pomiary mają różny wiek. To wskazówka do testu, bez dowodu wpływu.",
            ));
        }
        if !ideas.is_empty() {
            state = "observations";
        }
        ideas.push(idea);
    }
    let radar = growth::research(tx).await?;
    ideas.extend(from_radar(radar.trends));
    Ok(Report {
        version: 1,
        state,
        reference,
        update: radar.update,
        ideas,
        protocol: "Instagram · dla każdej hipotezy przygotuj po 3 nowe publikacje na wariant. Zmieniaj tylko wskazany czynnik, naprzemiennie A/B. Porównaj mediany po 7 dniach (±12 h), bez promocji. Zapisy, udostępnienia i obserwacje na 1000 odbiorców, oglądanie w sekundach na odbiorcę.",
        youtube: None,
    })
}
