mod kit;
#[cfg(test)]
mod tests;

use super::{App, Error, Json, Reply, Scope, State, Value, json};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use tokio_postgres::Transaction;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Details {
    organization: String,
    fit: String,
    offer: String,
    rights: String,
    stage: String,
    follow_up: Option<NaiveDate>,
    deadline: Option<NaiveDate>,
}

fn line(s: &str, limit: usize) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars().count() <= limit
        && !s.contains(char::is_control)
        && !s.contains('@')
}

impl Details {
    fn valid(&self) -> bool {
        line(&self.organization, 80)
            && line(&self.fit, 240)
            && line(&self.offer, 240)
            && line(&self.rights, 240)
            && matches!(
                self.stage.as_str(),
                "qualified" | "proposal" | "negotiation" | "won" | "lost"
            )
            && [self.deadline, self.follow_up]
                .into_iter()
                .flatten()
                .all(|d| (2000..=2100).contains(&chrono::Datelike::year(&d)))
            && self
                .follow_up
                .zip(self.deadline)
                .is_none_or(|(a, b)| a <= b)
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Create {
        details: Details,
        enquiry: Option<String>,
    },
    Edit {
        id: String,
        version: String,
        details: Details,
    },
    Remove {
        id: String,
        version: String,
    },
    Preview {
        proposal: kit::Proposal,
    },
    Approve {
        proposal: kit::Proposal,
        expected: String,
        confirmed: bool,
        commercial: bool,
    },
}

pub(super) async fn example() -> Json<Value> {
    Json(json!({"content":kit::example()}))
}

pub(super) async fn list(State(app): State<App>) -> Reply {
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let today = Utc::now().date_naive();
    let rows = tx
        .query(
            "SELECT * FROM partners ORDER BY stage IN ('won','lost'),
        least(follow_up,deadline) NULLS LAST,id DESC",
            &[],
        )
        .await?;
    let mut leads = Vec::with_capacity(rows.len());
    for r in rows {
        let organization: &str = r.get("organization");
        let fit: &str = r.get("fit");
        let offer: &str = r.get("offer");
        let rights: &str = r.get("rights");
        let stage: &str = r.get("stage");
        let follow_up: Option<NaiveDate> = r.get("follow_up");
        let deadline: Option<NaiveDate> = r.get("deadline");
        let due = !matches!(stage, "won" | "lost")
            && [follow_up, deadline]
                .into_iter()
                .flatten()
                .any(|d| d <= today);
        let draft = format!(
            "Dzień dobry,

mam propozycję współpracy dla {organization}. {fit}

Proponowany materiał
{offer}

Zakres wykorzystania do uzgodnienia
{rights}

Czy możemy omówić szczegóły i budżet projektu?"
        );
        leads.push(json!({
            "id": r.get::<_,i64>("id").to_string(),
            "version": r.get::<_,i64>("version").to_string(),
            "enquiry": r.get::<_,Option<&str>>("enquiry"),
            "due": due, "draft": draft,
            "last_approval": r.get::<_,Option<DateTime<Utc>>>("last_approval"),
            "details": {
                "organization": organization, "fit": fit, "offer": offer, "rights": rights,
                "stage": stage, "follow_up": follow_up, "deadline": deadline
            }
        }));
    }
    let sql = "SELECT e.event_id,e.day,c.slug FROM portfolio_events e
        LEFT JOIN portfolio_campaigns c USING(tag)
        WHERE e.kind='enquiry' AND e.qualified
          AND NOT EXISTS(SELECT 1 FROM partners p WHERE p.enquiry=e.event_id)
        ORDER BY e.day DESC,e.seq DESC LIMIT 100";
    let rows = tx.query(sql, &[]).await?;
    let sources: Vec<_> = rows
        .iter()
        .map(|r| {
            json!({
                "event": r.get::<_,&str>(0), "day": r.get::<_,NaiveDate>(1),
                "campaign": r.get::<_,Option<&str>>(2)
            })
        })
        .collect();
    let metrics = kit::metrics(&tx, today).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"today":today,"leads":leads,"sources":sources,"metrics":metrics}),
    ))
}

async fn save(
    tx: &Transaction<'_>,
    details: Details,
    edit: Option<(String, String)>,
    enquiry: Option<String>,
) -> Result<Value, Error> {
    if !details.valid() {
        return Err(Error::Partner);
    }
    let d = details;
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[
        &d.organization,
        &d.fit,
        &d.offer,
        &d.rights,
        &d.stage,
        &d.follow_up,
        &d.deadline,
    ];
    let mut params = args.to_vec();
    let row = if let Some((id, version)) = edit {
        params.push(&id);
        params.push(&version);
        tx.query_opt(
            "UPDATE partners SET organization=$1,fit=$2,offer=$3,rights=$4,stage=$5,
            follow_up=$6,deadline=$7,version=version+1,last_approval=NULL
            WHERE id::text=$8 AND version::text=$9 RETURNING id",
            &params,
        )
        .await?
    } else {
        params.push(&enquiry);
        tx.query_opt(
            "INSERT INTO partners(organization,fit,offer,rights,stage,follow_up,deadline,enquiry)
            SELECT $1,$2,$3,$4,$5,$6,$7,$8 WHERE (SELECT count(*) FROM partners)<1000
            AND ($8::text IS NULL OR EXISTS (SELECT 1 FROM portfolio_events
                WHERE event_id=$8 AND kind='enquiry' AND qualified))
            ON CONFLICT DO NOTHING RETURNING id",
            &params,
        )
        .await?
    }
    .ok_or(Error::PortfolioConflict)?;
    Ok(json!({"id":row.get::<_,i64>(0).to_string()}))
}

pub(super) async fn change(State(app): State<App>, scope: Scope, body: String) -> Reply {
    let change: Change = serde_json::from_str(&body).map_err(|_| Error::Partner)?;
    let _guard = app.guard()?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let result = match change {
        Change::Create { details, enquiry } => save(&tx, details, None, enquiry).await?,
        Change::Edit {
            id,
            version,
            details,
        } => save(&tx, details, Some((id, version)), None).await?,
        Change::Remove { id, version } => {
            if tx
                .execute(
                    "DELETE FROM partners WHERE id::text=$1 AND version::text=$2",
                    &[&id, &version],
                )
                .await?
                != 1
            {
                return Err(Error::PortfolioConflict);
            }
            json!({"removed":true})
        }
        Change::Preview { proposal } => kit::prepare(&tx, scope, proposal, None).await?,
        Change::Approve {
            proposal,
            expected,
            confirmed: true,
            commercial: true,
        } => kit::prepare(&tx, scope, proposal, Some(expected)).await?,
        Change::Approve { .. } => return Err(Error::Kit),
    };
    tx.commit().await?;
    Ok(Json(result))
}
