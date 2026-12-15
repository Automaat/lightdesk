use super::{Change, Error, Transaction, Value, json};
use chrono::{DateTime, Utc};
use tokio_postgres::Row;

const DISCLOSURE: &str = "Reklama · link afiliacyjny. Mogę otrzymać prowizję od zakupu.";

pub(super) fn describe(row: &Row, url: &str) -> (Value, String) {
    let disclosure = row.get::<_, bool>("affiliate").then_some(DISCLOSURE);
    let share = match disclosure {
        Some(text) => format!("{text} {url}"),
        None => url.to_owned(),
    };
    let Some(kind) = row.get::<_, Option<&str>>("kind") else {
        return (Value::Null, share);
    };
    (
        json!({
            "kind":kind,"target":row.get::<_,i32>("target"),
            "fulfilment_minutes":row.get::<_,i32>("fulfilment_minutes"),
            "validated_at":row.get::<_,Option<DateTime<Utc>>>("validated_at"),
            "disclosure":disclosure
        }),
        share,
    )
}

pub(super) async fn edit(tx: &Transaction<'_>, change: Change) -> Result<u64, Error> {
    let (tag, version) = match &change {
        Change::Interest { tag, version, .. }
        | Change::Validate { tag, version, .. }
        | Change::Detach { tag, version } => (tag, version),
        _ => return Err(Error::Portfolio),
    };
    // Share the campaign version with effort edits and retirement.
    if tx
        .execute(
            "UPDATE portfolio_campaigns SET version=version+1 WHERE tag=$1 AND version::text=$2",
            &[tag, version],
        )
        .await?
        != 1
    {
        return Err(Error::PortfolioConflict);
    }
    let count = match &change {
        Change::Interest {
            kind,
            target,
            fulfilment_minutes,
            disclosed,
            ..
        } => {
            if !matches!(
                kind.as_str(),
                "workshop" | "sailing" | "commission" | "presets" | "book" | "affiliate"
            ) || !(1..=100_000).contains(target)
                || !(1..=1_000_000).contains(fulfilment_minutes)
                || *disclosed != (kind == "affiliate")
            {
                return Err(Error::Interest);
            }
            // Keep the disclosure on previously distributed links even after detaching a list.
            let sql = "UPDATE portfolio_campaigns SET affiliate=$2
                       WHERE tag=$1 AND (NOT affiliate OR $2)";
            if tx.execute(sql, &[tag, disclosed]).await? != 1 {
                return Err(Error::Interest);
            }
            let sql = "INSERT INTO interest_offers(tag,kind,target,fulfilment_minutes)
                       SELECT $1,$2,$3,$4 WHERE NOT EXISTS(SELECT 1 FROM interest_offers)
                          OR EXISTS(SELECT 1 FROM interest_offers WHERE validated_at IS NOT NULL)
                       ON CONFLICT DO NOTHING";
            tx.execute(sql, &[tag, kind, target, fulfilment_minutes])
                .await?
        }
        Change::Validate {
            qualified,
            confirmed: true,
            ..
        } => {
            let sql = "UPDATE interest_offers SET validated_at=now()
                       WHERE tag=$1 AND validated_at IS NULL AND target <= $2::bigint
                         AND $2=(SELECT count(*) FROM portfolio_events
                                 WHERE tag=$1 AND kind='enquiry' AND qualified)";
            tx.execute(sql, &[tag, qualified]).await?
        }
        Change::Detach { .. } => {
            tx.execute("DELETE FROM interest_offers WHERE tag=$1", &[tag])
                .await?
        }
        _ => return Err(Error::Interest),
    };
    if count == 0 {
        return Err(Error::Interest);
    }
    Ok(count)
}

pub(super) async fn recheck(tx: &Transaction<'_>, tag: &str) -> Result<(), Error> {
    tx.execute(
        "WITH revoked AS (
            UPDATE interest_offers SET validated_at=NULL WHERE tag=$1 AND validated_at IS NOT NULL
              AND target > (SELECT count(*) FROM portfolio_events WHERE tag=$1 AND qualified)
            RETURNING tag
        )
        UPDATE portfolio_campaigns SET version=version+1 WHERE tag IN (SELECT tag FROM revoked)",
        &[&tag],
    )
    .await?;
    Ok(())
}
