use crate::{Error, data::Post};
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use std::{env, fs, time::Duration};

pub struct Meta {
    host: String,
    account: String,
    token: String,
    client: Client,
}

fn id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_digit())
}

impl Meta {
    pub fn from_env() -> Result<Option<Self>> {
        let account = env::var("LIGHTDESK_IG_ID").ok();
        let file = env::var_os("LIGHTDESK_IG_TOKEN_FILE");
        let (account, path) = match (account, file) {
            (None, None) => {
                let Some(dir) = crate::config_dir() else {
                    return Ok(None);
                };
                let path = dir.join("instagram.token");
                if !path.try_exists()? {
                    return Ok(None);
                }
                let account = fs::read_to_string(dir.join("instagram.id"))?;
                (account.trim().to_owned(), path.into_os_string())
            }
            (Some(account), Some(path)) => (account, path),
            _ => anyhow::bail!("set both LIGHTDESK_IG_ID and LIGHTDESK_IG_TOKEN_FILE"),
        };
        let token = fs::read_to_string(path)?.trim().to_owned();
        ensure!(
            id(&account) && !token.is_empty() && !token.contains(char::is_whitespace),
            "invalid Meta configuration"
        );
        Ok(Some(Self {
            account,
            token,
            host: "https://graph.instagram.com/v27.0".into(),
            client: Client::builder()
                .redirect(Policy::none())
                .timeout(Duration::from_secs(12))
                .build()?,
        }))
    }

    async fn get(&self, object: &str, edge: &str, params: &[(&str, &str)]) -> Result<Value, Error> {
        if !id(object) {
            return Err(Error::Meta);
        }
        let response = self
            .client
            .get(format!("{}/{object}/{edge}", self.host))
            .query(params)
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|_| Error::Meta)?;
        if !response.status().is_success() {
            return Err(Error::Meta);
        }
        let value: Value = response.json().await.map_err(|_| Error::Meta)?;
        if !value["data"].is_array() || !value["error"].is_null() {
            return Err(Error::Meta);
        }
        Ok(value)
    }

    pub async fn fetch(&self) -> Result<Vec<Post>, Error> {
        let mut rows = Vec::new();
        let mut cursor = None;
        let observed_at = Utc::now();
        for _ in 0..3 {
            let mut query = vec![
                (
                    "fields",
                    "id,caption,media_type,media_product_type,timestamp",
                ),
                ("limit", "10"),
            ];
            if let Some(after) = cursor.as_deref() {
                query.push(("after", after))
            }
            let page = self.get(&self.account, "media", &query).await?;
            for item in page["data"].as_array().ok_or(Error::Meta)? {
                if rows.len() == 30 {
                    return Ok(rows);
                }
                let media_id = item["id"].as_str().ok_or(Error::Meta)?;
                let format = match (
                    item["media_type"].as_str(),
                    item["media_product_type"].as_str(),
                ) {
                    (_, Some("STORY" | "AD")) => continue,
                    (Some("CAROUSEL_ALBUM"), _) => "carousel",
                    (Some("VIDEO"), Some("REELS")) => "reel",
                    (Some("VIDEO"), _) => "video",
                    (Some("IMAGE"), _) => "image",
                    _ => continue,
                };
                let time = item["timestamp"].as_str().ok_or(Error::Meta)?;
                let published_at = DateTime::parse_from_rfc3339(time)
                    .or_else(|_| DateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S%z"))
                    .map_err(|_| Error::Meta)?
                    .with_timezone(&Utc);
                let caption = item["caption"]
                    .as_str()
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let title = if caption.is_empty() {
                    format!("Instagram · {media_id}")
                } else {
                    caption.chars().take(120).collect()
                };
                let stats = self
                    .get(media_id, "insights", &[("metric", "reach,saved,shares")])
                    .await?;
                let data = stats["data"].as_array().ok_or(Error::Meta)?;
                let metric = |key: &str| {
                    data.iter()
                        .find(|m| m["name"] == key)
                        .and_then(|m| m["values"][0]["value"].as_i64())
                };
                rows.push(Post {
                    account_id: self.account.clone(),
                    media_id: media_id.into(),
                    format: format.into(),
                    title,
                    published_at,
                    observed_at,
                    reach: metric("reach"),
                    saves: metric("saved"),
                    shares: metric("shares"),
                });
            }
            // Never follow a server-supplied URL with the access token.
            if page["paging"]["next"].as_str().is_none() {
                break;
            }
            cursor = Some(
                page["paging"]["cursors"]["after"]
                    .as_str()
                    .ok_or(Error::Meta)?
                    .to_owned(),
            );
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Query, http::HeaderMap, routing::get};
    use serde_json::json;
    use std::collections::HashMap;

    #[tokio::test]
    async fn reads_two_pages_and_preserves_absent_metrics() {
        let routes=Router::new().route("/42/media",get(|h:HeaderMap,Query(q):Query<HashMap<String,String>>|async move{
            assert_eq!(h["authorization"],"Bearer example");
            assert!(!q.contains_key("access_token"));
            if q.get("after").map(String::as_str)==Some("tail"){
                Json(json!({"data":[{"id":"12","media_type":"CAROUSEL_ALBUM","timestamp":"2025-01-03T11:00:00Z"}]}))
            }else{
                Json(json!({"data":[{"id":"11","media_type":"VIDEO","media_product_type":"REELS","timestamp":"2025-01-02T11:00:00+0000","caption":"Sea\nBirds"}],
                    "paging":{"next":"https://example.invalid","cursors":{"after":"tail"}}}))
            }
        })).route("/{id}/insights",get(||async{Json(json!({"data":[{"name":"reach","values":[{"value":100}]},{"name":"saved","values":[{"value":0}]}]}))}));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let m = Meta {
            client: Client::new(),
            host,
            account: "42".into(),
            token: "example".into(),
        };
        let rows = m.fetch().await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].format, "reel");
        assert_eq!(rows[0].title, "Sea Birds");
        assert_eq!(rows[1].format, "carousel");
        assert_eq!(rows[1].shares, None);
        assert_eq!(rows[0].saves, Some(0));
        assert!(m.get("../", "insights", &[]).await.is_err());
        task.abort()
    }
}
