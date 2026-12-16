//! Instagram Login publishing. Only the durable worker may call publish().
use super::{Error, Login, Meta, id, response};
use serde_json::{Value, json};

#[derive(PartialEq, Debug)]
pub(crate) enum Status {
    Processing,
    Ready,
    Published,
    Failed,
}

fn object_id(json: &Value) -> Result<String, Error> {
    json["id"]
        .as_str()
        .filter(|s| id(s))
        .map(str::to_owned)
        .ok_or(Error::Meta)
}

impl Meta {
    pub(crate) async fn preflight(&self, account: &str, story: bool) -> Result<(), Error> {
        if self.login == Login::Unified {
            return Err(Error::Access);
        }
        if self.account != account || !id(account) {
            return Err(Error::Account);
        }
        let me = response(
            self.client
                .get(format!("{}/me", self.host))
                .query(&[("fields", "user_id,account_type")])
                .bearer_auth(&self.token),
        )
        .await?;
        let key = me["user_id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| me["user_id"].as_u64().map(|n| n.to_string()));
        if key.as_deref() != Some(account) {
            return Err(Error::Account);
        }
        match me["account_type"].as_str() {
            Some("BUSINESS") => {}
            Some("CREATOR" | "MEDIA_CREATOR") if !story => {}
            _ => return Err(Error::Access),
        }
        // This read requires the publish permission. Fail closed on an unknown quota.
        let limit = self
            .get(
                account,
                "content_publishing_limit",
                &[("fields", "quota_usage,config")],
            )
            .await?;
        let q = &limit["data"][0];
        let used = q["quota_usage"].as_u64().ok_or(Error::Meta)?;
        let total = q["config"]["quota_total"].as_u64().ok_or(Error::Meta)?;
        if used >= total {
            return Err(Error::Quota(3600));
        }
        Ok(())
    }

    async fn create(&self, edge: &str, body: Value) -> Result<String, Error> {
        if self.login == Login::Unified {
            return Err(Error::Access);
        }
        if !id(&self.account) {
            return Err(Error::Account);
        }
        let v = response(
            self.client
                .post(format!("{}/{}/{edge}", self.host, self.account))
                .bearer_auth(&self.token)
                .json(&body),
        )
        .await?;
        object_id(&v)
    }

    pub(crate) async fn container(
        &self,
        channel: &str,
        urls: &[String],
        caption: &str,
        alt: &[String],
    ) -> Result<String, Error> {
        let input = match channel {
            "feed" if urls.len() == 1 && alt.len() == 1 => {
                json!({"image_url":urls[0],"caption":caption,"alt_text":alt[0]})
            }
            "feed" if (2..=10).contains(&urls.len()) && urls.len() == alt.len() => {
                let mut ids = Vec::new();
                for (url, description) in urls.iter().zip(alt) {
                    ids.push(
                        self.create(
                            "media",
                            json!({"image_url":url,"is_carousel_item":true,"alt_text":description}),
                        )
                        .await?,
                    );
                }
                json!({"media_type":"CAROUSEL","children":ids.join(","),"caption":caption})
            }
            "reels" if urls.len() == 2 => {
                json!({"media_type":"REELS","video_url":urls[0],"cover_url":urls[1],"caption":caption,"share_to_feed":false})
            }
            "stories" if urls.len() == 1 => json!({"media_type":"STORIES","video_url":urls[0]}),
            _ => return Err(Error::PlanChanged),
        };
        self.create("media", input).await
    }

    pub(crate) async fn status(&self, container: &str) -> Result<Status, Error> {
        if !id(container) {
            return Err(Error::Meta);
        }
        let v = response(
            self.client
                .get(format!("{}/{container}", self.host))
                .bearer_auth(&self.token)
                .query(&[("fields", "status_code")]),
        )
        .await?;
        if object_id(&v)? != container {
            return Err(Error::Meta);
        }
        match v["status_code"].as_str() {
            Some("FINISHED") => Ok(Status::Ready),
            Some("PUBLISHED") => Ok(Status::Published),
            Some("IN_PROGRESS") => Ok(Status::Processing),
            Some("ERROR" | "EXPIRED") => Ok(Status::Failed),
            _ => Err(Error::Meta),
        }
    }

    pub(crate) async fn publish(&self, container: &str) -> Result<String, Error> {
        if !id(container) {
            return Err(Error::Meta);
        }
        self.create("media_publish", json!({"creation_id":container}))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        routing::{get, post},
    };
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn preflight_and_native_payloads() {
        let records = Arc::new(Mutex::new(Vec::new()));
        let requests = records.clone();
        let routes = Router::new()
            .route(
                "/v27.0/me",
                get(|| async { Json(json!({"user_id":"42","account_type":"MEDIA_CREATOR"})) }),
            )
            .route(
                "/v27.0/42/content_publishing_limit",
                get(|| async {
                    Json(json!({"data":[{"quota_usage":1,"config":{"quota_total":50}}]}))
                }),
            )
            .route(
                "/v27.0/42/media",
                post(move |Json(v): Json<Value>| {
                    let requests = requests.clone();
                    async move {
                        let mut writes = requests.lock().unwrap();
                        writes.push(v);
                        Json(json!({"id":writes.len().to_string()}))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let meta = Meta::new(
            "42".into(),
            "synthetic".into(),
            &format!("http://{}", listener.local_addr().unwrap()),
            crate::meta::client().unwrap(),
        );
        let stub = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        assert!(matches!(
            meta.preflight("41", false).await,
            Err(Error::Account)
        ));
        assert!(matches!(
            meta.preflight("42", true).await,
            Err(Error::Access)
        ));
        meta.preflight("42", false).await.unwrap();
        let urls = [
            "https://example.invalid/a".into(),
            "https://example.invalid/b".into(),
        ];
        let alt = ["A".into(), "B".into()];
        meta.container("feed", &urls, "carousel", &alt)
            .await
            .unwrap();
        meta.container("feed", &urls[..1], "photo", &alt[..1])
            .await
            .unwrap();
        meta.container("reels", &urls, "video", &alt).await.unwrap();
        meta.container("stories", &urls[..1], "private", &alt)
            .await
            .unwrap();
        let writes = records.lock().unwrap();
        assert_eq!(writes[0]["alt_text"], "A");
        assert_eq!(writes[1]["alt_text"], "B");
        assert!(writes[1]["caption"].is_null());
        assert_eq!(writes[2]["children"], "1,2");
        assert_eq!(writes[3]["caption"], "photo");
        assert_eq!(writes[4]["cover_url"], urls[1]);
        assert!(writes[4]["alt_text"].is_null());
        assert_eq!(
            writes[5],
            json!({"media_type":"STORIES","video_url":urls[0]})
        );
        stub.abort();
    }
}
