use super::{
    App, Error, Json, Path, Reply, Scope, State, Value,
    curation::{self, Item},
    json,
};
use chrono::{Datelike, NaiveDate, NaiveDateTime, Weekday};
mod automatic;
#[cfg(test)]
mod tests;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Goal {
    Growth,
    Engagement,
    Print,
    Licensing,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Language {
    Pl,
    En,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    count: u8,
    pillars: Vec<String>,
    goals: Vec<Goal>,
    language: Language,
}

#[derive(Serialize, Deserialize)]
struct Slot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proposal: Option<automatic::Proposal>,
    day: u8,
    pillar: String,
    goal: Goal,
    language: Language,
    trip: String,
    asset: String,
    revision: String,
}

#[derive(Serialize, Deserialize)]
struct Draft {
    settings: Settings,
    slots: Vec<Slot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    version: String,
    change: Change,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Decide {
        day: u8,
        accepted: bool,
    },
    Time {
        day: u8,
        time: String,
    },
    Generate {
        settings: Settings,
    },
    Move {
        day: u8,
        to: u8,
    },
    Replace {
        day: u8,
        asset: String,
        revision: String,
    },
    Language {
        day: u8,
        language: Language,
    },
    Remove {
        day: u8,
    },
    Approve {
        fingerprint: String,
    },
}

fn theme(pillar: &str) -> (&[&str], &str) {
    match pillar {
        "Przygoda" => (
            &["szlak", "wyprawa", "trekking", "adventure"],
            "Pokaż moment decyzji i jej skutek. Co zaskoczyło Cię w drodze?",
        ),
        "Żeglarstwo" => (
            &["żag", "jacht", "rejs", "sail", "łódź"],
            "Połącz detal z pokładu z szerszym planem. Opowiedz, co zmienił wiatr.",
        ),
        "Krajobraz" => (
            &["pejzaż", "krajobraz", "landscape", "góry", "wybrzeże"],
            "Zacznij od szerokiego kadru i wskaż detal, na który skierowało Cię światło.",
        ),
        "Edukacja" => (
            &["poradnik", "technika", "tutorial"],
            "Pokaż jedną decyzję fotograficzną i jej wpływ na końcowy kadr.",
        ),
        "Kulisy" => (
            &["kulisy", "backstage", "bts"],
            "Zestaw moment pracy z efektem. Pokaż jedną rzecz, której nie widać na zdjęciu.",
        ),
        "Osobiste" => (
            &["osobiste", "portret", "self"],
            "Opowiedz w pierwszej osobie, dlaczego wracasz do tej chwili.",
        ),
        _ => (
            &[],
            "Wybierz detal, który łączy kadr z tematem. Dopisz własne wspomnienie.",
        ),
    }
}

fn matched<'a>(item: &'a Item, pillar: &str) -> Option<&'a str> {
    let needle = pillar.to_lowercase();
    let (keys, _) = theme(pillar);
    [&item.topic, &item.occasion, &item.place]
        .into_iter()
        .chain(&item.labels)
        .find(|s| {
            let text = s.to_lowercase();
            text.contains(&needle) || keys.iter().any(|key| text.contains(key))
        })
        .map(String::as_str)
}

fn brief(pillar: &str, goal: Goal) -> String {
    let ending = match goal {
        Goal::Growth => "Otwórz najmocniejszym obrazem. Dodaj kontekst dla nowych odbiorców.",
        Goal::Engagement => "Na końcu zapytaj o podobne doświadczenia odbiorców.",
        Goal::Print => {
            "Pokaż detal odbitki i zapytaj o preferowany format. Najpierw sprawdź rozdzielczość i prawa do sprzedaży."
        }
        Goal::Licensing => {
            "Zaproponuj konkretne zastosowanie redakcyjne i sposób kontaktu. Zweryfikuj zgody i zakres licencji."
        }
    };
    format!("{} {ending}", theme(pillar).1)
}

fn compatible(item: &Item, goal: Goal) -> bool {
    goal != Goal::Print || item.kind != "video"
}

fn fits(item: &Item, goal: Goal) -> bool {
    match goal {
        Goal::Growth => item.kind == "video",
        Goal::Print | Goal::Licensing => {
            item.kind == "lightroom"
                || item.links.iter().any(|l| {
                    l["kind"] == "portfolio"
                        && l["state"] == "confirmed"
                        && l["revision"] == item.revision
                })
        }
        Goal::Engagement => !item.topic.is_empty() || !item.labels.is_empty(),
    }
}

impl Slot {
    fn choose(&mut self, a: &Item) {
        self.trip = a.trip.clone();
        self.asset = a.asset.clone();
        self.revision = a.revision.clone();
    }
    fn overlaps(&self, a: &Item) -> bool {
        self.asset == a.asset || self.revision == a.revision
    }
    fn current<'a>(&self, items: &'a [Item]) -> Option<&'a Item> {
        items
            .iter()
            .find(|a| self.asset == a.asset && self.trip == a.trip && self.revision == a.revision)
    }
}

struct Pool {
    items: Vec<Item>,
    prior: Vec<Slot>,
    previous_settings: Option<Settings>,
}

impl Pool {
    fn reused(&self, item: &Item) -> bool {
        self.prior.iter().any(|s| s.overlaps(item))
    }

    fn suggestions(&self, slot: &Slot, slots: &[Slot]) -> Vec<Value> {
        let mut candidates: Vec<_> = self
            .items
            .iter()
            .filter(|a| compatible(a, slot.goal) && !slots.iter().any(|s| s.overlaps(a)))
            .collect();
        let video = slot
            .proposal
            .as_ref()
            .map_or(slot.goal == Goal::Growth, |p| p.format == "reel");
        candidates.sort_by_key(|a| {
            (
                !a.ready,
                self.reused(a),
                (a.kind == "video") != video,
                matched(a, &slot.pillar).is_none(),
                !fits(a, slot.goal),
                !a.has_preview,
            )
        });
        let mut seen = BTreeSet::new();
        candidates.into_iter().filter(|a| seen.insert(&a.revision)).take(3)
            .map(|a| {
                let reason = if matched(a, &slot.pillar).is_some() {
                    "Opis pasuje do tematu propozycji"
                } else if a.kind == "lightroom" {
                    "Gotowy eksport z Lightroom"
                } else if a.kind == "video" {
                    "Klip do montażu rolki"
                } else {
                    "Zdjęcie do publikacji lub karuzeli"
                };
                json!({"trip":a.trip,"asset":a.asset,"revision":a.revision,"kind":a.kind,
                    "preview_available":a.has_preview,"rights_review_required":!a.ready,
                    "confirmed_publications":a.uses,"recently_planned":self.reused(a),"reason":reason})
            }).collect()
    }

    fn generate(&self, settings: Settings, week: NaiveDate) -> Result<Draft, Error> {
        if !(1..=7).contains(&settings.count)
            || !(1..=12).contains(&settings.pillars.len())
            || settings
                .pillars
                .iter()
                .any(|p| p.trim() != p || p.is_empty() || !curation::valid_tag(p))
            || settings
                .pillars
                .iter()
                .map(|s| s.to_lowercase())
                .collect::<BTreeSet<_>>()
                .len()
                != settings.pillars.len()
            || settings.goals.is_empty()
            || settings.goals.iter().collect::<BTreeSet<_>>().len() != settings.goals.len()
        {
            return Err(Error::Plan);
        }
        let offset = week.num_days_from_ce().div_euclid(7) as usize;
        let mut slots: Vec<Slot> = Vec::new();
        let count = usize::from(settings.count);
        // Reserve photos for print before filling slots that can also use video.
        let mut order: Vec<_> = (0..count).collect();
        order.sort_by_key(|i| settings.goals[(offset + i) % settings.goals.len()] != Goal::Print);
        for i in order {
            let pillar = &settings.pillars[(offset + i) % settings.pillars.len()];
            let goal = settings.goals[(offset + i) % settings.goals.len()];
            let goal = if goal == Goal::Print
                && !self
                    .items
                    .iter()
                    .any(|a| compatible(a, goal) && !slots.iter().any(|s| s.overlaps(a)))
            {
                settings
                    .goals
                    .iter()
                    .copied()
                    .find(|g| *g != Goal::Print)
                    .unwrap_or(goal)
            } else {
                goal
            };
            let best = self
                .items
                .iter()
                .filter(|a| compatible(a, goal) && !slots.iter().any(|s| s.overlaps(a)))
                .min_by_key(|a| {
                    (
                        !a.ready,
                        self.reused(a),
                        matched(a, pillar).is_none(),
                        !fits(a, goal),
                        -a.score,
                    )
                });
            if let Some(a) = best {
                slots.push(Slot {
                    proposal: None,
                    day: ((2 * i + 1) * 7 / (2 * count)) as u8,
                    pillar: pillar.clone(),
                    goal,
                    language: settings.language,
                    trip: a.trip.clone(),
                    asset: a.asset.clone(),
                    revision: a.revision.clone(),
                });
            }
        }
        if slots.is_empty() {
            return Err(Error::Plan);
        }
        slots.sort_by_key(|s| s.day);
        Ok(Draft { settings, slots })
    }
}

impl Draft {
    fn edit(&mut self, change: Change, pool: &Pool) -> Result<(), Error> {
        let day = match &change {
            Change::Move { day, .. }
            | Change::Decide { day, .. }
            | Change::Time { day, .. }
            | Change::Replace { day, .. }
            | Change::Language { day, .. }
            | Change::Remove { day } => *day,
            _ => return Err(Error::Plan),
        };
        let idx = self
            .slots
            .iter()
            .position(|s| s.day == day)
            .ok_or(Error::Plan)?;
        match change {
            Change::Decide { accepted, .. } => {
                self.slots[idx]
                    .proposal
                    .as_mut()
                    .ok_or(Error::Plan)?
                    .accepted = accepted;
                return Ok(());
            }
            Change::Time { time, .. } => {
                let parsed =
                    chrono::NaiveTime::parse_from_str(&time, "%H:%M").map_err(|_| Error::Plan)?;
                if parsed.format("%H:%M").to_string() != time {
                    return Err(Error::Plan);
                }
                self.slots[idx].proposal.as_mut().ok_or(Error::Plan)?.time = time;
            }
            Change::Move { to, .. } if to < 7 => {
                if let Some(other) = self.slots.iter_mut().find(|s| s.day == to) {
                    other.day = day;
                    if let Some(p) = &mut other.proposal {
                        p.accepted = false;
                    }
                }
                self.slots[idx].day = to;
            }
            Change::Replace {
                asset, revision, ..
            } => {
                let a = pool
                    .items
                    .iter()
                    .find(|a| a.asset == asset && a.revision == revision)
                    .ok_or(Error::PlanChanged)?;
                if !compatible(a, self.slots[idx].goal)
                    || self.slots.iter().any(|s| s.day != day && s.overlaps(a))
                {
                    return Err(Error::Plan);
                }
                self.slots[idx].choose(a);
                if let Some(p) = &mut self.slots[idx].proposal {
                    p.format = automatic::format_for(a);
                }
            }
            Change::Language { language, .. } => self.slots[idx].language = language,
            Change::Remove { .. } if self.slots.len() > 1 || self.slots[idx].proposal.is_some() => {
                self.slots.remove(idx);
                return Ok(());
            }
            _ => return Err(Error::Plan),
        }
        if let Some(p) = &mut self.slots[idx].proposal {
            p.accepted = false;
        }
        self.slots.sort_by_key(|s| s.day);
        Ok(())
    }
}

fn card(slot: &Slot, pool: &Pool, week: NaiveDate) -> Value {
    let item = slot.current(&pool.items);
    let mut why = Vec::new();
    let mut warnings = Vec::new();
    if let Some(a) = item {
        if let Some(label) = matched(a, &slot.pillar) {
            why.push(format!("Pasujący opis · {label}"));
        } else {
            warnings.push("Temat do sprawdzenia. Brak zgodnej etykiety.".to_owned());
        }
        if fits(a, slot.goal) {
            why.push(
                match slot.goal {
                    Goal::Growth => "Film do krótkiej rolki dla nowych odbiorców.",
                    Goal::Engagement => "Opis kadru daje punkt wyjścia do rozmowy.",
                    _ => "Eksport z Lightroom lub potwierdzony wybór do portfolio.",
                }
                .to_owned(),
            );
        }
        if a.uses > 0 {
            warnings.push(format!(
                "Ponowne użycie · potwierdzone publikacje · {}",
                a.uses
            ));
        }
        if pool.reused(a) {
            warnings.push("Ten materiał występuje w innym planie z ostatnich 12 tygodni.".into());
        }
        if !a.ready {
            warnings.push("Potwierdź prawa do tej wersji w archiwum.".into());
        }
        why.extend(a.reasons[..a.capture_reason_count].iter().cloned());
    } else {
        warnings
            .push("Wersja zmieniona lub niedostępna. Wymień materiał albo usuń pozycję.".into());
    }
    json!({"slot":slot,"date":week+chrono::Duration::days(slot.day.into()),
        "kind":item.map(|a|&a.kind),"ready":item.is_some_and(|a|a.ready),
        "decisions":item.map(|a|(a.curation_version,a.rights_version)),
        "why":why,"warnings":warnings,"brief":brief(&slot.pillar,slot.goal)})
}

#[derive(Default)]
struct Plan {
    version: String,
    draft: Option<Draft>,
    approval: Option<String>,
}

impl Plan {
    fn present(&self, week: NaiveDate, pool: &Pool) -> Value {
        let slots = self.draft.iter().flat_map(|d| &d.slots);
        let mut cards: Vec<_> = slots.clone().map(|s| card(s, pool, week)).collect();
        let fingerprint_for =
            |cards: &[Value]| super::renders::hash(json!([week, cards]).to_string().as_bytes());
        let fingerprint = fingerprint_for(&cards);
        // Series scores describe the surrounding archive, not the selected version.
        for (slot, card) in slots.zip(&mut cards) {
            if let Some(item) = slot.current(&pool.items)
                && let Some(why) = card["why"].as_array_mut()
            {
                why.extend(
                    item.reasons[item.capture_reason_count..]
                        .iter()
                        .cloned()
                        .map(Value::String),
                );
            }
        }
        let ready = !cards.is_empty()
            && cards
                .iter()
                .all(|c| c["ready"] == true && c["slot"]["proposal"]["accepted"] != false);
        // Previously stored approvals included all displayed reasons.
        let approved = ready
            && self
                .approval
                .as_ref()
                .is_some_and(|saved| saved == &fingerprint || saved == &fingerprint_for(&cards));
        let choices: Vec<_> = pool
            .items
            .iter()
            .map(|a| {
                json!({
                    "asset":a.asset,"revision":a.revision,"trip":a.trip,"kind":a.kind,
                    "decisions":[a.curation_version,a.rights_version],
                    "preview":a.has_preview,"uses":a.uses,"recently_planned":pool.reused(a),
                    "reasons":a.reasons,
                    "ready":a.ready,"topic":a.topic,"place":a.place,"used":a.uses>0||pool.reused(a)
                })
            })
            .collect();
        json!({"week":week,"version":self.version,"settings":self.draft.as_ref().map(|d|&d.settings).or(pool.previous_settings.as_ref()),
            "cards":cards,"choices":choices,"fingerprint":fingerprint,"ready":ready,"approved":approved,
            "invalidated":self.approval.is_some() && !approved})
    }

    fn apply(&mut self, req: Request, pool: &Pool, week: NaiveDate) -> Result<(), Error> {
        if self.version != req.version {
            return Err(Error::PlanChanged);
        }
        match req.change {
            Change::Approve { fingerprint } => {
                let review = self.present(week, pool);
                if review["ready"] != true || review["fingerprint"] != fingerprint {
                    return Err(Error::PlanChanged);
                }
                self.approval = Some(fingerprint);
                return Ok(());
            }
            Change::Generate { settings } => self.draft = Some(pool.generate(settings, week)?),
            change => self.draft.as_mut().ok_or(Error::Plan)?.edit(change, pool)?,
        }
        self.approval = None;
        Ok(())
    }
}

pub(super) async fn read(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
) -> Reply {
    access(app, scope, week, None, None).await
}

pub(super) async fn update(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
    Json(req): Json<Request>,
) -> Reply {
    access(app, scope, week, Some(req), None).await
}

pub(super) async fn prepare(State(app): State<App>, scope: Scope) -> Reply {
    if scope.0.is_none() {
        return Ok(Json(json!({"week":null})));
    }
    let now = chrono::Local::now().naive_local();
    access(app, scope, automatic::monday(now), None, Some(now)).await
}

#[cfg(test)]
pub(super) async fn monday_fixture(app: App, scope: Scope, week: NaiveDate) -> Reply {
    access(app, scope, week, None, week.and_hms_opt(8, 0, 0)).await
}

async fn access(
    app: App,
    scope: Scope,
    week: NaiveDate,
    request: Option<Request>,
    prepare: Option<NaiveDateTime>,
) -> Reply {
    if week.weekday() != Weekday::Mon || !(2000..=2100).contains(&week.year()) {
        return Err(Error::Plan);
    }
    let cfg = scope.0.ok_or(Error::Archive)?;
    let writing = request.is_some() || prepare.is_some();
    let _guard = request.as_ref().map(|_| app.guard()).transpose()?;
    let trips: Vec<_> = cfg.trips.iter().copied().collect();
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(!writing)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    if writing {
        // Take the calendar writer lock before the repeatable-read snapshot.
        tx.batch_execute("LOCK TABLE weekly_plans IN SHARE ROW EXCLUSIVE MODE")
            .await?;
    }
    let rows = tx
        .query(
            "SELECT monday,version::text,draft,approval,trips <@ $3 FROM weekly_plans
        WHERE library=$1 AND monday BETWEEN ($2::date - 84) AND $2 ORDER BY monday",
            &[&cfg.library, &week, &trips],
        )
        .await?;
    let mut plan = Plan::default();
    let mut prior = Vec::new();
    let mut previous_settings = None;
    for row in rows {
        let current = row.get::<_, NaiveDate>(0) == week;
        if !row.get::<_, bool>(4) {
            if current {
                return Err(Error::Archive);
            }
            continue;
        }
        let draft: Draft = serde_json::from_str(row.get(2)).map_err(|_| Error::Database)?;
        if current {
            plan = Plan {
                version: row.get(1),
                draft: Some(draft),
                approval: row.get(3),
            };
        } else {
            previous_settings = Some(draft.settings);
            prior.extend(draft.slots);
        }
    }
    if prepare.is_some() && plan.draft.is_some() {
        return Ok(Json(json!({"week":week,"created":false})));
    }
    let _preparing = prepare.map(|_| app.guard()).transpose()?;
    let pool = Pool {
        items: curation::verified_candidates(&tx, cfg.clone(), None).await?,
        prior,
        previous_settings,
    };
    if writing {
        let occupied = automatic::occupied(&tx, week, &cfg.library).await?;
        if let Some(now) = prepare {
            let ideas = crate::experiments::strategy::weekly(&tx, &cfg).await?;
            let draft = automatic::generate(&pool, now, &occupied, &ideas);
            if draft.slots.is_empty() {
                return Ok(Json(json!({"week":week,"created":false})));
            }
            plan.draft = Some(draft);
        } else if let Some(req) = request {
            plan.apply(req, &pool, week)?;
        }
        let draft = plan.draft.as_ref().ok_or(Error::Plan)?;
        if draft.slots.iter().any(|s| {
            s.proposal
                .as_ref()
                .is_some_and(|p| occupied.contains(&(s.day, p.time.clone())))
        }) {
            return Err(Error::PlanChanged);
        }
        let owners: BTreeSet<_> = draft
            .slots
            .iter()
            .filter(|s| !s.trip.is_empty())
            .map(|s| s.trip.parse::<i64>().map_err(|_| Error::Plan))
            .collect::<Result<_, _>>()?;
        let owners: Vec<_> = owners.into_iter().collect();
        let body = serde_json::to_string(draft).map_err(|_| Error::Plan)?;
        let sql = "INSERT INTO weekly_plans AS w(library,monday,trips,draft,approval) VALUES($1,$2,$3,$4,$5)
            ON CONFLICT(library,monday) DO UPDATE SET trips=excluded.trips,draft=excluded.draft,
            approval=excluded.approval,version=excluded.version WHERE w.version::text=$6 RETURNING version::text";
        plan.version = tx
            .query_opt(
                sql,
                &[
                    &cfg.library,
                    &week,
                    &owners,
                    &body,
                    &plan.approval,
                    &plan.version,
                ],
            )
            .await?
            .ok_or(Error::PlanChanged)?
            .get(0);
    }
    if prepare.is_some() {
        tx.commit().await?;
        return Ok(Json(json!({"week":week,"created":true})));
    }
    let mut response = plan.present(week, &pool);
    if let Some(draft) = &plan.draft
        && let Some(cards) = response["cards"].as_array_mut()
    {
        // Alternatives and preview availability are outside the approval fingerprint.
        for (card, slot) in cards.iter_mut().zip(&draft.slots) {
            let item = slot.current(&pool.items);
            card["preview"] = json!(item.is_some_and(|a| a.has_preview));
            card["uses"] = json!(item.map(|a| a.uses));
            card["recently_planned"] = json!(item.is_some_and(|a| pool.reused(a)));
            card["alternatives"] = json!(pool.suggestions(slot, &draft.slots));
        }
        automatic::describe(&tx, cards, week, &cfg).await?;
    }
    // Advice is separate from the approval fingerprint and never edits a saved plan.
    let today = chrono::Utc::now().date_naive();
    if plan.draft.is_some()
        && response["approved"] != true
        && week + chrono::Duration::days(6) >= today
    {
        let today = today.to_string();
        let hints = crate::experiments::hints(&tx).await?;
        if let Some(cards) = response["cards"].as_array_mut() {
            for card in cards {
                if card["date"]
                    .as_str()
                    .is_none_or(|date| date < today.as_str())
                    || card["kind"].is_null()
                {
                    continue;
                }
                let video = card["kind"] == "video";
                if let Some(hint) = hints
                    .iter()
                    .find(|h| video == matches!(h["format"].as_str(), Some("reel" | "video")))
                {
                    card["suggestion"] = hint.clone();
                }
            }
        }
    }
    tx.commit().await?;
    Ok(Json(response))
}
