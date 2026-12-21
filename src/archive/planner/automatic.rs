use super::*;
use crate::experiments::strategy::{self, Suggestion};
use chrono::Duration;
use tokio_postgres::Transaction;

#[derive(Serialize, Deserialize)]
pub(super) struct Proposal {
    pub time: String,
    pub format: String,
    pub accepted: bool,
}

pub(super) fn monday(now: NaiveDateTime) -> NaiveDate {
    now.date() - Duration::days(now.weekday().num_days_from_monday().into())
}

type Occupied = BTreeSet<(u8, String)>;

pub(super) async fn occupied(
    tx: &Transaction<'_>,
    week: NaiveDate,
    library: &str,
) -> Result<Occupied, Error> {
    let rows = tx.query(
        "SELECT day-$1::date,slot FROM content_drafts WHERE day BETWEEN $1 AND $1::date+6
         UNION SELECT day-$1::date,slot FROM editorial_slots WHERE day BETWEEN $1 AND $1::date+6 AND library<>$2
         UNION SELECT day::int,substring(local_time,12,5) FROM publication_jobs
            WHERE monday=$1 AND library<>$2 AND phase NOT IN ('cancelled','blocked')
         UNION SELECT day::int,substring(slot_time,12,5) FROM post_reviews
            WHERE monday=$1 AND library<>$2 AND decision='approve'", &[&week,&library]).await?;
    Ok(rows
        .iter()
        .map(|r| (r.get::<_, i32>(0) as u8, r.get(1)))
        .collect())
}

fn times(now: NaiveDateTime, occupied: &Occupied) -> Vec<(u8, String)> {
    let first = now.weekday().num_days_from_monday() as u8;
    let clock = now.format("%H:%M").to_string();
    let mut free = Vec::new();
    for day in first..7 {
        if let Some(time) = ["18:00", "12:00", "20:00", "09:00", "21:30"]
            .into_iter()
            .find(|&t| (day > first || t > clock.as_str()) && !occupied.contains(&(day, t.into())))
        {
            free.push((day, time.to_owned()));
        }
    }
    let count = free.len().min(3);
    (0..count)
        .map(|i| free[(2 * i + 1) * free.len() / (2 * count)].clone())
        .collect()
}

pub(super) fn format_for(item: &Item) -> String {
    if item.kind == "video" {
        "reel"
    } else {
        "image"
    }
    .into()
}

fn motion(format: &str) -> bool {
    matches!(format, "reel" | "video")
}

pub(super) fn generate(
    pool: &Pool,
    now: NaiveDateTime,
    occupied: &Occupied,
    ideas: &[Suggestion],
) -> Draft {
    let pillars = ["Edukacja", "Przygoda", "Kulisy"];
    let mut slots: Vec<Slot> = Vec::new();
    for (i, (day, time)) in times(now, occupied).into_iter().enumerate() {
        let pillar = pillars[i];
        let preferred = ideas
            .get(i)
            .map(|idea| idea.format.as_str())
            .unwrap_or(["image", "reel", "carousel"][i]);
        let item = pool
            .items
            .iter()
            .filter(|a| !slots.iter().any(|s| s.overlaps(a)))
            .min_by_key(|a| {
                (
                    !a.ready,
                    pool.reused(a),
                    (a.kind == "video") != motion(preferred),
                    matched(a, pillar).is_none(),
                    !a.has_preview,
                    -a.score,
                )
            });
        let format = match item {
            Some(a) if (a.kind == "video") != motion(preferred) => format_for(a),
            _ if motion(preferred) => "reel".into(),
            _ if preferred == "carousel" => "carousel".into(),
            _ => "image".into(),
        };
        let mut slot = Slot {
            day,
            pillar: pillar.into(),
            language: Language::Pl,
            goal: if motion(&format) {
                Goal::Growth
            } else {
                Goal::Engagement
            },
            proposal: Some(Proposal {
                time,
                format,
                accepted: false,
            }),
            trip: String::new(),
            asset: String::new(),
            revision: String::new(),
        };
        if let Some(a) = item {
            slot.choose(a);
        }
        slots.push(slot);
    }
    Draft {
        settings: Settings {
            count: 3,
            pillars: pillars.map(String::from).to_vec(),
            goals: vec![Goal::Growth, Goal::Engagement],
            language: Language::Pl,
        },
        slots,
    }
}

// Refresh expiring advice independently of saved choices and approval fingerprints.
pub(super) async fn describe(
    tx: &Transaction<'_>,
    cards: &mut [Value],
    pool: &Pool,
    week: NaiveDate,
) -> Result<(), Error> {
    if !cards.iter().any(|c| c["slot"]["proposal"].is_object()) {
        return Ok(());
    }
    let mut ideas = if week + Duration::days(6) >= chrono::Local::now().date_naive() {
        strategy::weekly(tx).await?
    } else {
        Vec::new()
    };
    for card in cards {
        let slot = &card["slot"];
        let Some(format) = slot["proposal"]["format"].as_str() else {
            continue;
        };
        let preview = pool
            .items
            .iter()
            .any(|a| a.asset == slot["asset"] && a.revision == slot["revision"] && a.has_preview);
        let reason = ideas
            .iter()
            .position(|idea| idea.format == format)
            .or_else(|| {
                ideas
                    .iter()
                    .position(|idea| motion(&idea.format) == motion(format))
            })
            .map(|idx| ideas.remove(idx).reason)
            .unwrap_or_else(|| {
                match slot["pillar"].as_str() {
                    Some("Edukacja") => {
                        "Pokaż technikę, którą odbiorca może wypróbować przy kolejnym zdjęciu."
                    }
                    Some("Przygoda") => {
                        "Opowiedz o zmianie planów na trasie, żeby zachęcić do wymiany doświadczeń."
                    }
                    _ => "Pokaż proces pracy, by wyjaśnić, jak powstało ujęcie.",
                }
                .into()
            });
        card["reason"] = json!(reason);
        card["preview"] = json!(preview);
    }
    Ok(())
}
