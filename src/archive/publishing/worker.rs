use super::{App, Arc, Config, DateTime, Delivery, Error, NaiveDate, Utc, approved, artifacts};
use crate::meta::{Meta, publish::Status};
use tokio_postgres::Client;

pub(crate) async fn worker(app: App, cfg: Arc<Config>) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        if let Err(e) = tick(&app, cfg.clone(), Utc::now()).await
            && !matches!(e, Error::Busy)
        {
            eprintln!("Publication worker could not advance the queue");
        }
    }
}

struct Job {
    id: i64,
    week: NaiveDate,
    day: i16,
    token: String,
    phase: String,
    live: bool,
    due: DateTime<Utc>,
    container: Option<String>,
    attempts: i32,
}

pub(super) async fn tick(app: &App, cfg: Arc<Config>, now: DateTime<Utc>) -> Result<(), Error> {
    let db = app.connect().await?;
    let sql =
        "SELECT id,monday,day,approval,phase,live,due,container,attempts FROM publication_jobs
        WHERE library=$1 AND trips <@ $3 AND phase IN ('queued','processing','sending') AND next_run<=$2
        AND NOT (SELECT publishing_paused FROM instagram) ORDER BY next_run,id LIMIT 1";
    let allowed: Vec<_> = cfg.trips.iter().copied().collect();
    let Some(row) = db.query_opt(sql, &[&cfg.library, &now, &allowed]).await? else {
        return Ok(());
    };
    let _guard = app.guard()?;
    let job = Job {
        id: row.get(0),
        week: row.get(1),
        day: row.get(2),
        token: row.get(3),
        phase: row.get(4),
        live: row.get(5),
        due: row.get(6),
        container: row.get(7),
        attempts: row.get(8),
    };
    if !job.active(&db).await? {
        return Ok(());
    }
    if let Err(e) = job.advance(app, cfg, &db, now).await {
        let reason = match e {
            Error::Access | Error::Account | Error::NotConnected => "access",
            Error::Quota(_) => "quota",
            Error::Publication | Error::Render => "format",
            Error::PlanChanged | Error::Archive => "changed",
            Error::Storage => "storage",
            _ => "network",
        };
        if job.phase == "sending"
            || matches!(
                e,
                Error::Temporary | Error::Offline | Error::Database | Error::Quota(_)
            )
        {
            let delay = match e {
                Error::Quota(seconds) => seconds,
                _ => 60,
            };
            job.retry(&db, reason, delay).await?;
        } else {
            job.finish(&db, "blocked", Some(reason), None).await?;
        }
    }
    Ok(())
}

impl Job {
    async fn active(&self, db: &Client) -> Result<bool, Error> {
        Ok(db
            .query_opt(
                "SELECT 1 FROM publication_jobs WHERE id=$1 AND phase=$2
            AND NOT (SELECT publishing_paused FROM instagram)",
                &[&self.id, &self.phase],
            )
            .await?
            .is_some())
    }

    async fn finish(
        &self,
        db: &Client,
        phase: &str,
        reason: Option<&str>,
        media: Option<&str>,
    ) -> Result<(), Error> {
        db.execute(
            "UPDATE publication_jobs SET phase=$3,problem=$4,media=$5 WHERE id=$1 AND phase=$2",
            &[&self.id, &self.phase, &phase, &reason, &media],
        )
        .await?;
        Ok(())
    }

    async fn retry(&self, db: &Client, reason: &str, delay: i64) -> Result<(), Error> {
        if self.attempts >= 4 || delay > 900 {
            let end = if self.phase == "sending" {
                "uncertain"
            } else {
                "blocked"
            };
            return self.finish(db, end, Some(reason), None).await;
        }
        let next = Utc::now() + chrono::Duration::seconds(delay);
        db.execute("UPDATE publication_jobs SET next_run=$3,attempts=attempts+1,problem=$4 WHERE id=$1 AND phase=$2",
            &[&self.id,&self.phase,&next,&reason]).await?;
        Ok(())
    }

    async fn advance(
        &self,
        app: &App,
        cfg: Arc<Config>,
        db: &Client,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        // After the send barrier, only reconcile. Never reissue media_publish,
        // even after a crash between committing the barrier and sending.
        if self.phase == "sending" {
            let meta = app.publisher().await?;
            return self.reconcile(db, &meta).await;
        }
        if now > self.due + chrono::Duration::minutes(15) {
            return self.finish(db, "blocked", Some("late"), None).await;
        }
        let (account, item) = approved(app, cfg.clone(), self.week, &self.token).await?;
        if item.day != self.day || item.instant()? != self.due || self.due > now {
            return Err(Error::PlanChanged);
        }
        if !self.live {
            artifacts::collect(db, &item).await?;
            return self.finish(db, "simulated", None, None).await;
        }
        let delivery = Delivery::load().ok_or(Error::Storage)?;
        let meta = app.publisher().await?;
        meta.preflight(&account, item.channel == "stories").await?;
        if let Some(container) = &self.container {
            match meta.status(container).await? {
                Status::Processing => self.retry(db, "processing", 60).await,
                Status::Failed => self.finish(db, "blocked", Some("container"), None).await,
                Status::Published => self.finish(db, "published", None, None).await,
                Status::Ready => {
                    // Recheck local evidence after the remote checks.
                    approved(app, cfg, self.week, &self.token).await?;
                    self.send(db, &meta, container).await
                }
            }
        } else {
            let files = artifacts::collect(db, &item).await?;
            let mut urls = Vec::new();
            for (name, data) in files {
                if !self.active(db).await? {
                    return Ok(());
                }
                let key = format!(
                    "lightdesk/{}/{name}",
                    crate::archive::renders::hash(self.token.as_bytes())
                );
                urls.push(delivery.upload(&key, data).await?);
            }
            if !self.active(db).await? {
                return Ok(());
            }
            let container = meta
                .container(&item.channel, &urls, &item.caption(), &item.text.alt)
                .await?;
            db.execute(
                "UPDATE publication_jobs SET phase='processing',container=$2,attempts=0,
                next_run=now(),problem=NULL WHERE id=$1 AND phase='queued'",
                &[&self.id, &container],
            )
            .await?;
            Ok(())
        }
    }

    async fn send(&self, db: &Client, meta: &Meta, container: &str) -> Result<(), Error> {
        let sql="UPDATE publication_jobs SET phase='sending',attempts=0,problem=NULL,next_run=now()+interval '60 seconds'
            WHERE id=$1 AND phase='processing' AND container=$2 AND live AND due<=now() AND due>=now()-interval '15 minutes'
            AND NOT (SELECT publishing_paused OR disabled FROM instagram FOR UPDATE)";
        if db.execute(sql, &[&self.id, &container]).await? == 1 {
            // The marker is durable before the only non-idempotent request.
            if let Ok(media) = meta.publish(container).await {
                db.execute("UPDATE publication_jobs SET phase='published',media=$2 WHERE id=$1 AND phase='sending'",
                    &[&self.id,&media]).await?;
            }
        }
        Ok(())
    }

    async fn reconcile(&self, db: &Client, meta: &Meta) -> Result<(), Error> {
        let container = self.container.as_deref().ok_or(Error::Meta)?;
        match meta.status(container).await? {
            Status::Published => self.finish(db, "published", None, None).await,
            Status::Failed => self.finish(db, "uncertain", Some("check"), None).await,
            _ => self.retry(db, "check", 60).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        routing::{get, post},
    };
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn database_snapshots_lost_publish_response() {
        if std::env::var_os("LIGHTDESK_DB_TEST").is_none() {
            return;
        }
        let (app, db, schema) = crate::archive::tests::db_fixture().await;
        let calls = Arc::new(AtomicUsize::new(0));
        let sends = calls.clone();
        let routes = Router::new()
            .route(
                "/v27.0/42/media_publish",
                post(move |Json(v): Json<Value>| async move {
                    assert_eq!(v["creation_id"], "123");
                    sends.fetch_add(1, Ordering::SeqCst);
                    // No usable ID, as if the response were lost after acceptance.
                    axum::http::StatusCode::BAD_GATEWAY
                }),
            )
            .route(
                "/v27.0/123",
                get(|| async { Json(json!({"id":"123","status_code":"PUBLISHED"})) }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let meta = Meta::new(
            "42".into(),
            "synthetic".into(),
            &format!("http://{}", listener.local_addr().unwrap()),
            crate::meta::client().unwrap(),
        );
        let stub = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        db.batch_execute("INSERT INTO weekly_plans(library,monday,trips,draft) VALUES('a','2027-01-04','{1}','{}');
            INSERT INTO publication_jobs(library,monday,day,trips,approval,live,local_time,due,next_run,phase,container)
            VALUES('a','2027-01-04',0,'{1}','sample',true,'test',now()-interval '1 minute',now(),'processing','123');
            UPDATE instagram SET publishing_paused=true").await.unwrap();
        let mut job = Job {
            id: 1,
            week: "2027-01-04".parse().unwrap(),
            day: 0,
            token: "sample".into(),
            phase: "processing".into(),
            live: true,
            due: Utc::now(),
            container: Some("123".into()),
            attempts: 0,
        };
        job.send(&db, &meta, "123").await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        db.execute("UPDATE instagram SET publishing_paused=false", &[])
            .await
            .unwrap();
        job.send(&db, &meta, "123").await.unwrap();
        job.send(&db, &meta, "123").await.unwrap();
        let phase = || async {
            db.query_one("SELECT phase FROM publication_jobs", &[])
                .await
                .unwrap()
                .get::<_, String>(0)
        };
        assert_eq!(phase().await, "sending");
        let fresh = app.connect().await.unwrap();
        job.phase = "sending".into();
        job.reconcile(&fresh, &meta).await.unwrap();
        assert_eq!(phase().await, "published");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        stub.abort();
        db.batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
            .await
            .unwrap();
    }
}
