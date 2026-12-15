mod master;
#[cfg(test)]
mod tests;

use super::{
    App, Config, Error, Json, Path, Reply, Router, Scope, State, Value, authorized, get, json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio_postgres::Transaction;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/api/editions", get(list).post(change))
        .route("/api/editions/example/{quantity}", get(example))
        .route(
            "/api/editions/master/{trip}/{asset}/{revision}",
            get(master::preview).post(master::upload),
        )
}

pub(super) async fn invalidate(
    tx: &Transaction<'_>,
    library: &str,
    trip: i64,
) -> Result<(), Error> {
    tx.execute("UPDATE editions e SET approved_at=NULL,approved_rights=NULL,available=false,version=version+1
        WHERE e.library=$1 AND e.approved_at IS NOT NULL
          AND (e.trip=$2 OR EXISTS (
              SELECT 1 FROM archive_assets a WHERE a.library=e.library AND a.asset=e.asset AND a.trip=$2
          )) AND NOT EXISTS (
            SELECT 1 FROM edition_sources s WHERE (s.library,s.trip,s.asset,s.revision,s.destination,s.rights_version)
                =(e.library,e.trip,e.asset,e.revision,e.destination,e.approved_rights))",&[&library,&trip]).await?;
    Ok(())
}

pub(super) async fn current(
    cfg: Arc<Config>,
    trip: i64,
    asset: i64,
    revision: &str,
) -> Result<(), Error> {
    let actual = tokio::task::spawn_blocking(move || cfg.read(trip))
        .await
        .map_err(|_| Error::Offline)?
        .map_err(|_| Error::Offline)?;
    if !actual
        .get(&asset)
        .is_some_and(|a| a.revision == revision && a.kind == "lightroom")
    {
        return Err(Error::EditionChanged);
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Design {
    title: String,
    price_gr: i64,
    terms: Terms,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Terms {
    Print {
        width_mm: i32,
        height_mm: i32,
        paper: String,
        limit: Option<i32>,
        checkout: bool,
    },
    License {
        usage: String,
        territory: String,
        months: i32,
        exclusive: bool,
    },
}

fn text(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.chars().count() <= 120 && !s.contains(char::is_control)
}

impl Design {
    fn dimensions(&self, px: [i32; 2]) -> Result<(Option<String>, Option<i64>), Error> {
        if !text(&self.title) || !(1..=1_000_000_000).contains(&self.price_gr) {
            return Err(Error::Edition);
        }
        match &self.terms {
            Terms::Print {
                width_mm: w,
                height_mm: h,
                paper,
                limit,
                ..
            } => {
                if !text(paper)
                    || !(30..=3000).contains(w)
                    || !(30..=3000).contains(h)
                    || limit.is_some_and(|n| !(1..=100_000).contains(&n))
                {
                    return Err(Error::Edition);
                }
                // A centered crop uses the lower of the two native pixel densities.
                let density = |pixels: i32, mm: i32| i64::from(pixels) * 254 / (10 * i64::from(mm));
                let ppi = density(px[0], *w).min(density(px[1], *h));
                if ppi < 240 {
                    return Err(Error::Edition);
                }
                Ok((Some(format!("{w}x{h}")), Some(ppi)))
            }
            Terms::License {
                usage,
                territory,
                months,
                ..
            } => {
                if !text(usage) || !text(territory) || !(1..=120).contains(months) {
                    return Err(Error::Edition);
                }
                Ok((None, None))
            }
        }
    }
    fn remaining(&self, sold: i32) -> Option<i32> {
        match self.terms {
            Terms::Print { limit, .. } => limit.map(|n| n - sold),
            _ => None,
        }
    }
    fn handoff(&self, quantity: i32, sold: i32, url: &str) -> Result<Value, Error> {
        if !(1..=100).contains(&quantity)
            || self.remaining(sold).is_some_and(|left| left < quantity)
        {
            return Err(Error::Edition);
        }
        let (mode, details) = match &self.terms {
            Terms::Print {
                width_mm,
                height_mm,
                paper,
                limit,
                checkout,
            } => {
                let edition =
                    limit.map_or("edycja otwarta".into(), |n| format!("edycja do {n} szt."));
                (
                    if *checkout { "checkout" } else { "quote" },
                    format!("{width_mm} × {height_mm} mm · {paper} · {edition} · {quantity} szt."),
                )
            }
            Terms::License {
                usage,
                territory,
                months,
                exclusive,
            } => {
                if quantity != 1 {
                    return Err(Error::Edition);
                }
                let scope = if *exclusive {
                    "wyłączna"
                } else {
                    "niewyłączna"
                };
                (
                    "quote",
                    format!("Licencja {scope} · {usage} · {territory} · {months} mies."),
                )
            }
        };
        let total = self.price_gr * i64::from(quantity);
        let note = format!(
            "{}\n{details}\n{},{:02} PLN\n{url}",
            self.title,
            total / 100,
            total % 100
        );
        Ok(
            json!({"mode":mode,"quantity":quantity,"total_gr":total,"summary":note,"url":url,"charged":false}),
        )
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Create {
        asset: String,
        revision: String,
        destination: String,
        design: Design,
    },
    Approve {
        id: String,
        version: String,
        commercial: bool,
        proof: bool,
    },
    Pause {
        id: String,
        version: String,
    },
    Resume {
        id: String,
        version: String,
    },
    Test {
        id: String,
        version: String,
        quantity: i32,
    },
    Record {
        id: String,
        version: String,
        quantity: i32,
        confirmed: bool,
    },
    Remove {
        id: String,
        version: String,
    },
}

async fn example(Path(quantity): Path<i32>) -> Reply {
    let design = Design {
        title: "Zatoka o świcie".into(),
        price_gr: 35000,
        terms: Terms::Print {
            width_mm: 450,
            height_mm: 300,
            paper: "Cotton".into(),
            limit: Some(10),
            checkout: true,
        },
    };
    let url = "https://example.invalid/prints/01";
    let receipt = design.handoff(quantity, 7, url)?;
    Ok(Json(
        json!({"offer":{"id":"demo","version":"0","destination":"demo","design":design,
        "sold":7,"remaining":3,"state":"ready","url":url,"pixels":[5400,3600],"ppi":304},
        "receipt":receipt}),
    ))
}

async fn list(State(app): State<App>, scope: Scope) -> Reply {
    let Some(cfg) = scope.0 else {
        return Ok(Json(json!({"sources":[],"offers":[]})));
    };
    let trips = cfg.trips.iter().copied().collect::<Vec<_>>();
    let mut db = app.connect().await?;
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let rows = tx
        .query(
            "SELECT trip,asset,revision,destination,page_kind,url,width_px,height_px
        FROM edition_sources LEFT JOIN edition_masters USING(library,trip,asset,revision)
        WHERE library=$1 AND trip=ANY($2) ORDER BY destination,asset",
            &[&cfg.library, &trips],
        )
        .await?;
    let sources=rows.iter().map(|r|json!({
        "trip":r.get::<_,i64>(0).to_string(),"asset":r.get::<_,i64>(1).to_string(),
        "revision":r.get::<_,&str>(2),"destination":r.get::<_,&str>(3),"kind":r.get::<_,&str>(4),"url":r.get::<_,&str>(5),
        "width":r.get::<_,Option<i32>>(6),"height":r.get::<_,Option<i32>>(7)
    })).collect::<Vec<_>>();
    let rows = tx
        .query(
            "SELECT e.id,e.version,e.trip,e.asset,e.revision,e.destination,e.design,e.sold,
            e.approved_at,e.available,m.width_px,m.height_px,s.url,
            coalesce(s.rights_version=e.approved_rights,false)
        FROM editions e JOIN edition_masters m USING(library,trip,asset,revision)
        LEFT JOIN edition_sources s USING(library,trip,asset,revision,destination)
        WHERE e.library=$1 AND e.trip=ANY($2) ORDER BY e.destination,e.id DESC",
            &[&cfg.library, &trips],
        )
        .await?;
    let mut offers = vec![];
    for row in rows {
        let design: Design = serde_json::from_str(row.get(6)).map_err(|_| Error::Database)?;
        let sold: i32 = row.get(7);
        let approved: Option<DateTime<Utc>> = row.get(8);
        let pixels = [row.get(10), row.get(11)];
        let url: Option<&str> = row.get(12);
        let left = design.remaining(sold);
        let state = if url.is_none() {
            "blocked"
        } else if left == Some(0) {
            "sold"
        } else if approved.is_none() || !row.get::<_, bool>(13) {
            "draft"
        } else if !row.get::<_, bool>(9) {
            "paused"
        } else {
            "ready"
        };
        offers.push(
            json!({"id":row.get::<_,i64>(0).to_string(),"version":row.get::<_,i64>(1).to_string(),
            "trip":row.get::<_,i64>(2).to_string(),"asset":row.get::<_,i64>(3).to_string(),
            "revision":row.get::<_,&str>(4),"destination":row.get::<_,&str>(5),"design":design,
            "sold":sold,"remaining":left,"approved":approved,"state":state,"pixels":pixels,
            "ppi":design.dimensions(pixels)?.1,"url":url}),
        );
    }
    tx.commit().await?;
    Ok(Json(json!({"sources":sources,"offers":offers})))
}

async fn apply(tx: &Transaction<'_>, cfg: Arc<Config>, input: Change) -> Result<Value, Error> {
    let trips = cfg.trips.iter().copied().collect::<Vec<_>>();
    let library = &cfg.library;
    let (id, version) = match &input {
        Change::Create {
            asset,
            revision,
            destination,
            design,
        } => {
            let asset = asset.parse::<i64>().map_err(|_| Error::Edition)?;
            let row = tx
                .query_opt(
                    "SELECT trip,width_px,height_px,page_kind FROM edition_sources
                JOIN edition_masters USING(library,trip,asset,revision)
                WHERE library=$1 AND trip=ANY($2) AND asset=$3 AND revision=$4 AND destination=$5",
                    &[library, &trips, &asset, revision, destination],
                )
                .await?
                .ok_or(Error::EditionChanged)?;
            let trip = row.get(0);
            let (size, _) = design.dimensions([row.get(1), row.get(2)])?;
            if matches!(design.terms, Terms::Print { checkout: true, .. })
                && row.get::<_, &str>(3) != "product"
            {
                return Err(Error::Edition);
            }
            current(cfg.clone(), trip, asset, revision).await?;
            let body = serde_json::to_string(design).map_err(|_| Error::Edition)?;
            let row=tx.query_opt("INSERT INTO editions(library,trip,asset,revision,destination,design,print_size)
                VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING RETURNING id",
                &[library,&trip,&asset,revision,destination,&body,&size]).await?.ok_or(Error::EditionChanged)?;
            return Ok(json!({"id":row.get::<_,i64>(0).to_string()}));
        }
        Change::Approve { id, version, .. }
        | Change::Pause { id, version }
        | Change::Resume { id, version }
        | Change::Test { id, version, .. }
        | Change::Record { id, version, .. }
        | Change::Remove { id, version } => (id, version),
    };
    let id = id.parse::<i64>().map_err(|_| Error::Edition)?;
    let row = tx
        .query_opt(
            "SELECT e.trip,e.asset,e.revision,e.design,e.sold,e.available,
        s.rights_version,s.url,e.approved_rights FROM editions e
        LEFT JOIN edition_sources s USING(library,trip,asset,revision,destination)
        WHERE e.library=$1 AND e.trip=ANY($2) AND e.id=$3 AND e.version::text=$4 FOR UPDATE OF e",
            &[library, &trips, &id, version],
        )
        .await?
        .ok_or(Error::EditionChanged)?;
    let sold: i32 = row.get(4);
    let available: bool = row.get(5);
    if matches!(input, Change::Remove { .. }) {
        if sold != 0 || available {
            return Err(Error::Edition);
        }
        tx.execute("DELETE FROM editions WHERE id=$1", &[&id])
            .await?;
    } else if matches!(input, Change::Pause { .. }) {
        if !available {
            return Err(Error::Edition);
        }
        tx.execute(
            "UPDATE editions SET available=false,version=version+1 WHERE id=$1",
            &[&id],
        )
        .await?;
    } else {
        let rights = row.get::<_, Option<i64>>(6).ok_or(Error::EditionChanged)?;
        let design: Design = serde_json::from_str(row.get(3)).map_err(|_| Error::Database)?;
        current(cfg.clone(), row.get(0), row.get(1), row.get(2)).await?;
        if design.remaining(sold) == Some(0) {
            return Err(Error::Edition);
        }
        if let Change::Approve {
            commercial: true,
            proof: true,
            ..
        } = input
        {
            if available {
                return Err(Error::Edition);
            }
            tx.execute("UPDATE editions SET available=true,approved_rights=$2,approved_at=now(),version=version+1 WHERE id=$1",&[&id,&rights]).await?;
        } else {
            if row.get::<_, Option<i64>>(8) != Some(rights) {
                return Err(Error::EditionChanged);
            }
            match input {
                Change::Resume { .. } if !available => {
                    tx.execute(
                        "UPDATE editions SET available=true,version=version+1 WHERE id=$1",
                        &[&id],
                    )
                    .await?;
                }
                Change::Test { quantity, .. } if available => {
                    return design.handoff(quantity, sold, row.get(7));
                }
                Change::Record {
                    quantity,
                    confirmed: true,
                    ..
                } if available && matches!(design.terms, Terms::Print { .. }) => {
                    design.handoff(quantity, sold, row.get(7))?;
                    tx.execute(
                        "UPDATE editions SET sold=sold+$2,version=version+1 WHERE id=$1",
                        &[&id, &quantity],
                    )
                    .await?;
                }
                _ => return Err(Error::Edition),
            }
        }
    }
    Ok(json!({"saved":true}))
}

async fn change(State(app): State<App>, scope: Scope, Json(input): Json<Change>) -> Reply {
    let cfg = scope.0.ok_or(Error::Archive)?;
    let _guard = app.guard()?;
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    let out = apply(&tx, cfg, input).await?;
    tx.commit().await?;
    Ok(Json(out))
}
