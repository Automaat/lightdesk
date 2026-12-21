use super::{Content, Draft, Error, Json, Reply, Review, Text, Value, json};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Provider {
    port: u16,
    model: String,
    cost_per_call_gr: Option<i32>,
}

pub(super) fn provider() -> Option<Provider> {
    let path = crate::config_dir()?.join("copy-provider.json");
    let provider: Provider = serde_json::from_str(&crate::oauth::private_file(&path).ok()?).ok()?;
    (provider.port > 0
        && provider.cost_per_call_gr.is_none_or(|v| v >= 0)
        && !provider.model.trim().is_empty()
        && super::valid(&provider.model, 100))
    .then_some(provider)
}

fn hooks(en: bool, format: &str) -> [&'static str; 3] {
    match (en, format) {
        (true, "carousel") => [
            "One frame or the whole sequence?",
            "Start with the last photograph. Does it change how you see the first?",
            "A second look, frame by frame.",
        ],
        (false, "carousel") => [
            "Jeden kadr czy cała seria?",
            "Zacznij od ostatniego zdjęcia. Czy teraz inaczej patrzysz na pierwsze?",
            "Jeszcze raz, kadr po kadrze.",
        ],
        (true, "makingof") => [
            "Before the shutter.",
            "What changes between the footage and the final photograph?",
            "From a moving scene to a single frame.",
        ],
        (false, "makingof") => [
            "Przed naciśnięciem spustu.",
            "Co zmienia się między nagraniem a gotowym zdjęciem?",
            "Od ruchu do jednego kadru.",
        ],
        (true, "reel" | "story") => [
            "Watch it twice.",
            "If you paused this clip, which moment would you keep?",
            "A few seconds in motion.",
        ],
        (false, "reel" | "story") => [
            "Obejrzyj dwa razy.",
            "Gdyby zatrzymać ten film, który moment warto zachować?",
            "Kilka sekund w ruchu.",
        ],
        (true, _) => [
            "Look closer.",
            "What would you leave outside this frame?",
            "A moment to look again.",
        ],
        (false, _) => [
            "Spójrz bliżej.",
            "Co zostawić poza tym kadrem?",
            "Chwila na drugie spojrzenie.",
        ],
    }
}

fn actions(en: bool, goal: &str) -> [&'static str; 3] {
    match (en, goal) {
        (true, "growth") => [
            "Follow for more travel photography.",
            "Who would you share this view with?",
            "Save this frame for later.",
        ],
        (false, "growth") => [
            "Obserwuj po więcej zdjęć z podróży.",
            "Komu pokażesz ten widok?",
            "Zapisz ten kadr na później.",
        ],
        (true, "print") => [
            "Message me about print options.",
            "Where would you hang this photograph?",
            "Which print size would suit your space?",
        ],
        (false, "print") => [
            "Napisz, jeśli interesuje Cię odbitka.",
            "Gdzie powiesisz to zdjęcie?",
            "Jaki format odbitki pasowałby do Twojego wnętrza?",
        ],
        (true, "licensing") => [
            "Get in touch to discuss usage rights.",
            "Working on a story that needs this image?",
            "Send a brief to discuss licensing.",
        ],
        (false, "licensing") => [
            "Napisz w sprawie praw do wykorzystania materiału.",
            "Szukasz obrazu do swojej publikacji?",
            "Prześlij krótki opis projektu, żeby omówić licencję.",
        ],
        (true, _) => [
            "Tell me which detail stood out.",
            "Where did your eye land first?",
            "What title would you give this image?",
        ],
        (false, _) => [
            "Napisz, który detal przyciągnął Twoją uwagę.",
            "Na co najpierw padł Twój wzrok?",
            "Jaki tytuł pasuje do tego kadru?",
        ],
    }
}

fn options(r: &Review, input: &Draft) -> [Text; 3] {
    let en = r.language == "en";
    let n = &input.notes;
    let mut details = vec![];
    let mut alt = vec![];
    for (i, f) in r.facts.iter().enumerate() {
        let mut line = vec![];
        if n.location && !f.place.is_empty() {
            line.push(f.place.as_str());
        }
        if n.technical {
            line.extend(f.camera.as_deref());
            line.extend(f.exposure.as_deref());
        }
        if !line.is_empty() {
            let info = line.join(" · ");
            details.push(if r.facts.len() > 1 {
                format!("{} · {info}", i + 1)
            } else {
                info
            });
        }
        alt.push(n.visual[i].trim().to_owned());
    }
    let voice = n.voice.trim();
    let mut scene = String::new();
    for visual in alt.iter().filter(|v| !v.is_empty()) {
        if scene.chars().count() + visual.chars().count() + 1 > 1600 {
            break;
        }
        if !scene.is_empty() {
            scene.push(' ');
        }
        scene.push_str(visual);
    }
    let specs = details.join("\n");
    let open = hooks(en, &r.format);
    let framing = match (en, r.format.as_str()) {
        (true, "carousel") => "Try reading these pictures in reverse order.",
        (false, "carousel") => "Obejrzyj te zdjęcia w odwrotnej kolejności.",
        (true, "makingof") => "Watch how the moving image gives way to the final photograph.",
        (false, "makingof") => "Zobacz, jak ruch przechodzi w gotowe zdjęcie.",
        (true, "reel" | "story") => "Pause on a detail you missed the first time.",
        (false, "reel" | "story") => {
            "Zatrzymaj film na szczególe, który umknął przy pierwszym oglądaniu."
        }
        (true, _) => "Start at the edges of the frame and work your way in.",
        (false, _) => "Zacznij od krawędzi kadru i powoli przenieś wzrok do środka.",
    };
    let end = actions(en, &r.goal);
    std::array::from_fn(|i| {
        let parts = match i {
            0 => [if voice.is_empty() { &scene } else { voice }, &specs, ""],
            1 => [voice, &scene, &specs],
            _ => [&scene, &specs, voice],
        };
        let mut caption = String::new();
        for part in parts.into_iter().filter(|p| !p.is_empty()) {
            let sep = if caption.is_empty() { "" } else { "\n\n" };
            if caption.chars().count() + part.chars().count() + sep.len() <= 1800 {
                caption.push_str(sep);
                caption.push_str(part);
            }
        }
        if caption.is_empty() {
            caption = framing.into();
        }
        Text {
            hook: open[i].into(),
            caption,
            alt: alt.clone(),
            cta: end[i].into(),
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    choice: usize,
}

fn choice(content: &str) -> Result<usize, Error> {
    let selected: Selection = serde_json::from_str(content).map_err(|_| Error::Provider)?;
    if selected.choice >= 3 {
        return Err(Error::Provider);
    }
    Ok(selected.choice)
}

async fn pick(p: Provider, prompt: Value) -> Result<usize, Error> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|_| Error::Provider)?;
    let body = json!({"model":p.model,"messages":[
            {"role":"system","content":"Choose the best numbered pair for the objective and style. Return only JSON with key choice and integer 0, 1 or 2."},
            {"role":"user","content":prompt.to_string()}]});
    let mut response = client
        .post(format!("http://127.0.0.1:{}/v1/chat/completions", p.port))
        .json(&body)
        .send()
        .await
        .map_err(|_| Error::Provider)?;
    if !response.status().is_success() {
        return Err(Error::Provider);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Provider)? {
        if bytes.len() + chunk.len() > 32768 {
            return Err(Error::Provider);
        }
        bytes.extend_from_slice(&chunk);
    }
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Provider)?;
    choice(
        data["choices"][0]["message"]["content"]
            .as_str()
            .ok_or(Error::Provider)?,
    )
}

fn prompt(r: &Review, variants: &[Text; 3], style: &Value) -> Value {
    let pairs: Vec<_> = variants
        .iter()
        .enumerate()
        .map(|(i, t)| json!({"index":i,"hook":t.hook,"cta":t.cta}))
        .collect();
    json!({"language":r.language,"goal":r.goal,"pairs":pairs,"style":style})
}

pub(super) async fn generate(
    app: &super::App,
    r: &Review,
    input: &Draft,
    examples: &[Content],
) -> Reply {
    let variants = options(r, input);
    let mean = examples
        .iter()
        .map(|e| e.text.hook.chars().count())
        .sum::<usize>()
        .checked_div(examples.len());
    let questions = examples
        .iter()
        .filter(|e| e.text.cta.trim_end().ends_with('?'))
        .count();
    let style = json!({"examples":examples.len(),"hook_length":mean,"questions":questions});
    let selected = if input.provider {
        // Only generic hook/CTA pairs and aggregate style leave this process.
        let p = provider().ok_or(Error::Provider)?;
        let cost = p.cost_per_call_gr;
        crate::ops::meter(app, cost, pick(p, prompt(r, &variants, &style))).await?
    } else if let Some(len) = mean {
        (0..3)
            .min_by_key(|i| {
                let t = &variants[*i];
                let mismatch = t.cta.ends_with('?') != (questions * 2 >= examples.len());
                (mismatch, t.hook.chars().count().abs_diff(len))
            })
            .unwrap_or(0)
    } else {
        0
    };
    Ok(Json(
        json!({"variants":variants,"selected":selected,"style":style}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::copy::{Fact, Notes};

    #[test]
    fn metadata_requires_consent_and_the_provider_cannot_write_prose() {
        let review = Review {
            library: "hidden".into(),
            plan: "hidden".into(),
            week: "2027-01-04".parse().unwrap(),
            day: 1,
            language: "en".into(),
            goal: "print".into(),
            binding: "hidden".into(),
            creative: Some("hidden".into()),
            audio: None,
            cover: 0,
            format: "still".into(),
            facts: vec![Fact {
                asset: "123".into(),
                trip: "99".into(),
                revision: "hidden".into(),
                kind: "jpeg".into(),
                place: "Private Bay".into(),
                topic: "private topic".into(),
                camera: Some("Camera A".into()),
                exposure: Some("ISO 200".into()),
            }],
        };
        let mut d = Draft {
            binding: "hidden".into(),
            provider: false,
            notes: Notes {
                visual: vec![String::new()],
                ..Notes::default()
            },
        };
        let empty = options(&review, &d);
        for text in empty {
            assert_eq!(text.alt, [""]);
            assert!(!text.caption.contains("Private"));
            assert!(!text.caption.contains("Camera"));
            assert!(!text.caption.contains("I "));
        }
        d.notes.voice = "My voice note".into();
        d.notes.visual[0] = "A sailboat".into();
        d.notes.technical = true;
        d.notes.location = true;
        let variants = options(&review, &d);
        assert!(
            variants[0]
                .caption
                .contains("Private Bay · Camera A · ISO 200")
        );
        assert!(variants[0].caption.contains("My voice note"));
        assert_eq!(variants[0].alt, ["A sailboat"]);
        let payload = prompt(&review, &variants, &json!({"examples":1})).to_string();
        for secret in [
            "Private",
            "ISO",
            "Camera",
            "sailboat",
            "voice note",
            "hidden",
            "123",
            "99",
        ] {
            assert!(!payload.contains(secret));
        }
        assert_eq!(choice(r#"{"choice":2}"#).unwrap(), 2);
        for bad in [
            r#"{"choice":1,"caption":"I was there"}"#,
            r#"{"choice":3}"#,
            "I was there",
            "-1",
        ] {
            assert!(choice(bad).is_err());
        }
    }

    #[tokio::test]
    async fn local_selection_is_bounded() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let router = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(|| async {
                Json(json!({"choices":[{"message":{"content":json!({"choice":1}).to_string()}}]}))
            }),
        );
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        assert_eq!(
            pick(
                Provider {
                    port,
                    model: "synthetic".into(),
                    cost_per_call_gr: None
                },
                json!({})
            )
            .await
            .unwrap(),
            1
        );
        task.abort();
    }
}
