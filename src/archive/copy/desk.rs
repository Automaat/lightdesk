use super::{
    App, Content, Error, Json, NaiveDate, Path, Reply, Review, Scope, State, json, prepare, renders,
};
use chrono::{DateTime, FixedOffset, Timelike, Utc};
use serde::Deserialize;
use tokio_postgres::Client;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    day: i16,
    expected: String,
    action: String,
    at: Option<DateTime<FixedOffset>>,
}

struct Item {
    review: Review,
    channel: Option<&'static str>,
    ready: bool,
    intact: bool,
    copy_approved: bool,
    count: usize,
    text: Option<super::Text>,
    evidence: String,
    version: String,
    state: String,
    at: Option<String>,
}

impl Item {
    fn token(&self) -> String {
        renders::hash(json!([self.evidence, self.version]).to_string().as_bytes())
    }

    fn proof(&self, action: &str, at: Option<&str>) -> String {
        renders::hash(json!([self.evidence, action, at]).to_string().as_bytes())
    }

    async fn load(db: &Client, review: Review, account: Option<&str>) -> Result<Self, Error> {
        let r = &review;
        let channel = match r.format.as_str() {
            "still" | "carousel" => Some("feed"),
            "makingof" | "reel" => Some("reels"),
            "story" => Some("stories"),
            _ => None,
        };
        let row = db.query_one(
            "SELECT c.version::text,c.content,c.approved,p.version::text,p.decision,p.slot_time,p.proof
             FROM (SELECT 1) AS anchor
             LEFT JOIN editorial_copy c ON c.library=$1 AND c.binding=$2
             LEFT JOIN post_reviews p ON p.library=$1 AND p.monday=$3 AND p.day=$4",
            &[&r.library,&r.binding,&r.week,&r.day]).await?;
        let text = row
            .get::<_, Option<&str>>(1)
            .map(serde_json::from_str::<Content>)
            .transpose()
            .map_err(|_| Error::Database)?
            .map(|c| c.text);
        let approved = row.get::<_, Option<bool>>(2) == Some(true);
        let intact = match &r.creative {
            Some(id) => renders::intact(db, id).await?,
            None => false,
        };
        let ready = approved && account.is_some() && channel.is_some() && text.is_some() && intact;
        let evidence = renders::hash(
            json!([
                "review-v1",
                r.binding,
                r.creative,
                r.format,
                channel,
                account,
                row.get::<_, Option<&str>>(0),
                approved,
                text
            ])
            .to_string()
            .as_bytes(),
        );
        let mut item = Self {
            copy_approved: approved,
            count: review.facts.len(),
            review,
            channel,
            ready,
            intact,
            text,
            evidence,
            version: row.get::<_, Option<String>>(3).unwrap_or_default(),
            state: "pending".into(),
            at: None,
        };
        if let Some(action) = row.get::<_, Option<&str>>(4) {
            let at = row.get::<_, Option<&str>>(5);
            if item.proof(action, at) == row.get::<_, &str>(6) && (action != "approve" || ready) {
                if action != "reset" {
                    item.state = action.into();
                    item.at = at.map(str::to_owned);
                }
            } else if action == "approve" {
                item.state = "changed".into();
            }
        }
        Ok(item)
    }

    async fn save(&self, db: &Client, decision: Decision) -> Result<(), Error> {
        if self.token() != decision.expected {
            return Err(Error::PlanChanged);
        }
        let r = &self.review;
        let at = match (decision.action.as_str(), decision.at) {
            ("approve", Some(at)) if self.ready && valid_time(at, r.week, r.day) => {
                Some(at.to_rfc3339())
            }
            ("reset" | "reject" | "defer", None) => None,
            _ => return Err(Error::Decision),
        };
        let proof = self.proof(&decision.action, at.as_deref());
        let trips = r
            .facts
            .iter()
            .map(|f| f.trip.parse::<i64>().map_err(|_| Error::Archive))
            .collect::<Result<Vec<_>, _>>()?;
        let sql = "INSERT INTO post_reviews AS old(library,monday,day,trips,decision,slot_time,proof)
            SELECT $1,$2,$3,$4,$5,$6,$7 WHERE $8::text='' OR EXISTS(
                SELECT 1 FROM post_reviews WHERE library=$1 AND monday=$2 AND day=$3 AND version::text=$8)
            ON CONFLICT(library,monday,day) DO UPDATE SET trips=excluded.trips,
                decision=excluded.decision,slot_time=excluded.slot_time,proof=excluded.proof,
                version=excluded.version WHERE old.version::text=$8";
        if db
            .execute(
                sql,
                &[
                    &r.library,
                    &r.week,
                    &r.day,
                    &trips,
                    &decision.action,
                    &at,
                    &proof,
                    &self.version,
                ],
            )
            .await?
            != 1
        {
            return Err(Error::PlanChanged);
        }
        Ok(())
    }
}

fn valid_time(at: DateTime<FixedOffset>, week: NaiveDate, day: i16) -> bool {
    at.date_naive() == week + chrono::Duration::days(day.into())
        && at.second() == 0
        && at.nanosecond() == 0
        && at.offset().local_minus_utc().abs() <= 14 * 3600
        && at > Utc::now()
}

async fn account(db: &Client) -> Result<Option<String>, Error> {
    let sql = "SELECT account_id FROM profile JOIN instagram USING(one)
        WHERE NOT disabled AND account_id<>'100'";
    Ok(db.query_opt(sql, &[]).await?.map(|row| row.get(0)))
}

pub(super) async fn list(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
) -> Reply {
    let rows = prepare(&app, scope, week, None).await?;
    let db = app.connect().await?;
    let account = account(&db).await?;
    let mut cards = Vec::new();
    for row in rows {
        let item = Item::load(&db, row, account.as_deref()).await?;
        let r = &item.review;
        cards.push(
            json!({"day":r.day,"plan":r.plan,"creative":r.creative,"format":r.format,
            "intact":item.intact,"order": r.facts.iter().map(|f| &f.asset).collect::<Vec<_>>(), "cover":r.cover,"audio":r.audio,"channel":item.channel,"count":item.count,"copyApproved":item.copy_approved,"text":item.text,"ready":item.ready,"expected":item.token(),
            "state":item.state,"at":item.at}),
        );
    }
    Ok(Json(json!({"account":account,"cards":cards})))
}

pub(super) async fn decide(
    State(app): State<App>,
    scope: Scope,
    Path(week): Path<NaiveDate>,
    Json(input): Json<Decision>,
) -> Reply {
    let _guard = app.guard()?;
    let row = prepare(&app, scope, week, None)
        .await?
        .into_iter()
        .find(|r| r.day == input.day)
        .ok_or(Error::Plan)?;
    let db = app.connect().await?;
    let account = account(&db).await?;
    Item::load(&db, row, account.as_deref())
        .await?
        .save(&db, input)
        .await?;
    Ok(Json(json!({"saved":true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_past_times_and_client_provided_account_or_channel() {
        let week = "2020-01-06".parse().unwrap();
        assert!(!valid_time(
            "2020-01-06T09:30:00+01:00".parse().unwrap(),
            week,
            0
        ));
        for key in ["account", "channel", "creative", "text", "ready"] {
            let mut value =
                json!({"action":"approve","day":0,"expected":"test","at":"2099-01-05T18:00:00Z"});
            value[key] = json!("override");
            assert!(serde_json::from_value::<Decision>(value).is_err());
        }
    }
}
