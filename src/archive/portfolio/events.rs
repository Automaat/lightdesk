use super::{Error, MAX_GR, Transaction, Value, json};
use chrono::{NaiveDate, Utc};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    event_id: String,
    day: NaiveDate,
    kind: String,
    utm_content: Option<String>,
    qualified: Option<bool>,
    revenue_gr: Option<i64>,
    cost_gr: Option<i64>,
}

fn opaque(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

impl Event {
    fn valid(&self, today: NaiveDate) -> bool {
        let priced = |n: Option<i64>| n.is_some_and(|x| (0..=MAX_GR).contains(&x));
        let unpriced = self.revenue_gr.is_none() && self.cost_gr.is_none();
        opaque(&self.event_id)
            && self.utm_content.as_deref().is_none_or(opaque)
            && self.day <= today
            && self.day >= NaiveDate::from_ymd_opt(2000, 1, 1).unwrap()
            && match self.kind.as_str() {
                "enquiry" => unpriced && self.qualified.is_some(),
                "signup" => unpriced && self.qualified.is_none(),
                "order" => {
                    priced(self.revenue_gr) && priced(self.cost_gr) && self.qualified.is_none()
                }
                _ => false,
            }
    }
}

pub(super) async fn batch(
    tx: &Transaction<'_>,
    events: Vec<Event>,
    write: bool,
) -> Result<Value, Error> {
    let today = Utc::now().date_naive();
    let mut ids = BTreeSet::new();
    if !(1..=1000).contains(&events.len())
        || events
            .iter()
            .any(|e| !e.valid(today) || !ids.insert(e.event_id.clone()))
    {
        return Err(Error::Portfolio);
    }
    let ids = ids.into_iter().collect::<Vec<_>>();
    let rows = tx
        .query(
            "SELECT event_id,fingerprint FROM portfolio_events WHERE event_id=ANY($1)",
            &[&ids],
        )
        .await?;
    let existing = rows
        .into_iter()
        .map(|r| (r.get::<_, String>(0), r.get::<_, Vec<u8>>(1)))
        .collect::<BTreeMap<_, _>>();
    let count: i64 = tx
        .query_one("SELECT count(*) FROM portfolio_events", &[])
        .await?
        .get(0);
    if count + (events.len() - existing.len()) as i64 > 100_000 {
        return Err(Error::Portfolio);
    }
    let rows = tx
        .query(
            "SELECT tag,(created AT TIME ZONE 'UTC')::date FROM portfolio_campaigns",
            &[],
        )
        .await?;
    let tags = rows
        .into_iter()
        .map(|r| (r.get::<_, String>(0), r.get::<_, NaiveDate>(1)))
        .collect::<BTreeMap<_, _>>();
    let mut keys = Vec::new();
    let mut days = Vec::new();
    let mut kinds = Vec::new();
    let mut qualified = Vec::new();
    let mut revenue = Vec::new();
    let mut costs = Vec::new();
    let mut credited = Vec::new();
    let mut fingerprints = Vec::new();
    let mut added = 0;
    let mut unknown = 0;
    let mut totals = Totals::default();
    for event in &events {
        let fingerprint = digest(
            &SHA256,
            &serde_json::to_vec(event).map_err(|_| Error::Portfolio)?,
        );
        if let Some(old) = existing.get(&event.event_id) {
            if old != fingerprint.as_ref() {
                return Err(Error::PortfolioConflict);
            }
            continue;
        }
        let tag = event
            .utm_content
            .as_ref()
            .filter(|key| tags.get(*key).is_some_and(|date| event.day >= *date));
        if tag.is_none() {
            unknown += 1;
        }
        if write {
            keys.push(&event.event_id);
            days.push(event.day);
            kinds.push(&event.kind);
            qualified.push(event.qualified);
            revenue.push(event.revenue_gr);
            costs.push(event.cost_gr);
            credited.push(tag);
            fingerprints.push(fingerprint.as_ref().to_vec());
        }
        added += 1;
        match event.kind.as_str() {
            "enquiry" => {
                totals.enquiries += 1;
                totals.qualified += i64::from(event.qualified == Some(true));
            }
            "signup" => totals.signups += 1,
            "order" => {
                totals.orders += 1;
                totals.revenue_gr += event.revenue_gr.unwrap_or_default();
                totals.cost_gr += event.cost_gr.unwrap_or_default();
            }
            _ => return Err(Error::Portfolio),
        }
    }
    if !keys.is_empty() {
        let sql = "INSERT INTO portfolio_events(event_id,day,kind,qualified,revenue_gr,cost_gr,tag,fingerprint)
            SELECT * FROM unnest($1::text[],$2::date[],$3::text[],$4::boolean[],
                $5::bigint[],$6::bigint[],$7::text[],$8::bytea[])";
        tx.execute(
            sql,
            &[
                &keys,
                &days,
                &kinds,
                &qualified,
                &revenue,
                &costs,
                &credited,
                &fingerprints,
            ],
        )
        .await?;
    }
    Ok(
        json!({"saved":write,"added":added,"unknown":unknown,"unchanged":existing.len(),"results":totals}),
    )
}

#[derive(Default, Serialize, Clone, Copy)]
pub(super) struct Totals {
    enquiries: i64,
    qualified: i64,
    signups: i64,
    orders: i64,
    revenue_gr: i64,
    pub(super) cost_gr: i64,
}

impl Totals {
    pub(super) fn hourly(&self, minutes: Option<i32>) -> Option<i64> {
        let minutes = i64::from(minutes?);
        Some((self.revenue_gr * 60 + minutes / 2) / minutes)
    }

    pub(super) fn add(&mut self, other: Self) {
        self.enquiries += other.enquiries;
        self.qualified += other.qualified;
        self.signups += other.signups;
        self.orders += other.orders;
        self.revenue_gr += other.revenue_gr;
        self.cost_gr += other.cost_gr;
    }
}

pub(super) async fn totals(
    tx: &Transaction<'_>,
) -> Result<BTreeMap<Option<String>, Totals>, Error> {
    let rows=tx.query("SELECT tag,count(*) FILTER (WHERE kind='enquiry'),count(*) FILTER (WHERE qualified),
        count(*) FILTER (WHERE kind='signup'),count(*) FILTER (WHERE kind='order'),
        coalesce(sum(revenue_gr),0)::bigint,coalesce(sum(cost_gr),0)::bigint FROM portfolio_events GROUP BY tag",&[]).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.get(0),
                Totals {
                    enquiries: row.get(1),
                    qualified: row.get(2),
                    signups: row.get(3),
                    orders: row.get(4),
                    revenue_gr: row.get(5),
                    cost_gr: row.get(6),
                },
            )
        })
        .collect())
}

pub(super) async fn page(
    tx: &Transaction<'_>,
    page: u16,
    interest: Option<&str>,
) -> Result<(Vec<Value>, bool), Error> {
    let offset = i64::from(page) * 25;
    let rows = tx
        .query(
            "SELECT event_id,day,kind,qualified,revenue_gr,cost_gr,slug,seq::text
        FROM portfolio_events e LEFT JOIN (SELECT tag,slug FROM portfolio_campaigns) c USING(tag)
        WHERE $2::text IS NULL OR (e.kind='enquiry' AND e.tag=$2
            AND EXISTS (SELECT 1 FROM interest_offers WHERE tag=$2))
        ORDER BY day DESC, e.seq DESC LIMIT 26 OFFSET $1",
            &[&offset, &interest],
        )
        .await?;
    let mut result = Vec::new();
    for row in rows.iter().take(25) {
        result.push(json!({
            "event_id":row.get::<_,&str>(0),"day":row.get::<_,NaiveDate>(1),"kind":row.get::<_,&str>(2),
            "qualified":row.get::<_,Option<bool>>(3),"revenue_gr":row.get::<_,Option<i64>>(4),"cost_gr":row.get::<_,Option<i64>>(5),
            "campaign":row.get::<_,Option<&str>>(6),"version":row.get::<_,&str>(7)
        }));
    }
    Ok((result, rows.len() > 25))
}
