pub(crate) mod delivery;
pub(crate) mod publish;
use crate::{Error, data::Post};
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use std::{env, fs, time::Duration};

#[derive(Clone)]
pub struct Meta {
    host: String,
    pub account: String,
    pub token: String,
    client: Client,
}

pub fn id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(12))
        .build()?)
}

fn parse_time(time: &str) -> Result<DateTime<Utc>, Error> {
    DateTime::parse_from_rfc3339(time)
        .or_else(|_| DateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S%z"))
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| Error::Meta)
}

pub async fn response(req: reqwest::RequestBuilder) -> Result<Value, Error> {
    let res = req.send().await.map_err(|_| Error::Temporary)?;
    let status = res.status();
    let wait = res
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());
    let v = res.json::<Value>().await.unwrap_or(Value::Null);
    let code = v["error"]["code"].as_i64();
    if status == 429 || matches!(code, Some(4 | 17 | 32 | 613 | 80001 | 80002 | 80006)) {
        return Err(Error::Quota(wait.unwrap_or(3600).clamp(60, 604800)));
    }
    if status == 401 || status == 403 || matches!(code, Some(10 | 190 | 200)) {
        return Err(Error::Access);
    }
    if status.is_server_error() || v["error"]["is_transient"] == true {
        return Err(Error::Temporary);
    }
    if !status.is_success() || !v.is_object() || !v["error"].is_null() {
        return Err(Error::Meta);
    }
    Ok(v)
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
        let token = crate::oauth::private_file(std::path::Path::new(&path))?
            .trim()
            .to_owned();
        ensure!(
            id(&account) && !token.is_empty() && !token.contains(char::is_whitespace),
            "invalid Meta configuration"
        );
        Ok(Some(Self::new(
            account,
            token,
            "https://graph.instagram.com",
            client()?,
        )))
    }

    pub fn new(account: String, token: String, graph: &str, client: Client) -> Self {
        Self {
            account,
            token,
            host: format!("{graph}/v27.0"),
            client,
        }
    }

    pub async fn identity(&mut self) -> Result<Option<i64>, Error> {
        let v = response(
            self.client
                .get(format!("{}/me", self.host))
                .query(&[("fields", "user_id,followers_count")])
                .bearer_auth(&self.token),
        )
        .await?;
        let key = v["user_id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| v["user_id"].as_u64().map(|id| id.to_string()))
            .filter(|s| id(s))
            .ok_or(Error::Meta)?;
        if !self.account.is_empty() && key != self.account {
            return Err(Error::Account);
        }
        self.account = key;
        if v["followers_count"].is_null() {
            return Ok(None);
        }
        Ok(Some(
            v["followers_count"]
                .as_i64()
                .filter(|v| *v >= 0)
                .ok_or(Error::Meta)?,
        ))
    }

    pub async fn daily(&self, days: i64) -> Result<Vec<(DateTime<Utc>, i64)>, Error> {
        let now = Utc::now();
        let since = (now - chrono::Duration::days(days)).timestamp().to_string();
        let until = now.timestamp().to_string();
        let v = self
            .get(
                &self.account,
                "insights",
                &[
                    ("metric", "reach"),
                    ("period", "day"),
                    ("metric_type", "time_series"),
                    ("since", &since),
                    ("until", &until),
                ],
            )
            .await?;
        let mut result = Vec::new();
        for entry in v["data"].as_array().ok_or(Error::Meta)? {
            if entry["name"] != "reach" {
                continue;
            }
            for day in entry["values"].as_array().ok_or(Error::Meta)? {
                let end = parse_time(day["end_time"].as_str().ok_or(Error::Meta)?)?;
                let count = day["value"]
                    .as_i64()
                    .filter(|v| *v >= 0)
                    .ok_or(Error::Meta)?;
                result.push((end, count));
            }
        }
        Ok(result)
    }

    pub async fn check_access(&self) -> Result<(), Error> {
        self.daily(2).await?;
        self.get(&self.account, "media", &[("limit", "1"), ("fields", "id")])
            .await?;
        Ok(())
    }

    async fn get(&self, object: &str, edge: &str, params: &[(&str, &str)]) -> Result<Value, Error> {
        if !id(object) {
            return Err(Error::Meta);
        }
        let value = response(
            self.client
                .get(format!("{}/{object}/{edge}", self.host))
                .query(params)
                .bearer_auth(&self.token),
        )
        .await?;
        if !value["data"].is_array() || !value["error"].is_null() {
            return Err(Error::Meta);
        }
        Ok(value)
    }

    pub async fn fetch(
        &self,
        mut cursor: Option<String>,
    ) -> Result<(Vec<Post>, Option<String>), Error> {
        let mut rows = Vec::new();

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
                    return Err(Error::Meta);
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
                let published_at = parse_time(time)?;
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
                let base = "reach,saved,shares";
                let metrics = match item["media_product_type"].as_str() {
                    Some("REELS") => "reach,saved,shares,ig_reels_video_view_total_time",
                    Some("FEED") => "reach,saved,shares,follows",
                    _ => base,
                };
                let stats = match self.get(media_id, "insights", &[("metric", metrics)]).await {
                    Err(Error::Meta) if metrics != base => {
                        self.get(media_id, "insights", &[("metric", base)]).await?
                    }
                    response => response?,
                };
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
                    follows: metric("follows"),
                    watch_ms: metric("ig_reels_video_view_total_time"),
                    caption_chars: item["caption"].as_str().map(|s| s.chars().count() as i64),
                    duration_s: None,
                    boosted: None,
                    audience: None,
                    language: None,
                    subject: None,
                    hook: None,
                });
            }
            // Never follow a server-supplied URL with the access token.
            if page["paging"]["next"].as_str().is_none() {
                cursor = None;
                break;
            }
            let previous = cursor.take();
            cursor = Some(
                page["paging"]["cursors"]["after"]
                    .as_str()
                    .ok_or(Error::Meta)?
                    .to_owned(),
            );
            if cursor == previous
                || cursor
                    .as_ref()
                    .is_none_or(|v| v.is_empty() || v.len() > 4096)
            {
                return Err(Error::Meta);
            }
        }
        Ok((rows, cursor))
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
                Json(json!({"data":[{"id":"12","media_type":"CAROUSEL_ALBUM","media_product_type":"FEED","timestamp":"2025-01-03T11:00:00Z"}]}))
            }else{
                Json(json!({"data":[{"id":"11","media_type":"VIDEO","media_product_type":"REELS","timestamp":"2025-01-02T11:00:00+0000","caption":"Sea\nBirds"}],
                    "paging":{"next":"https://example.invalid","cursors":{"after":"tail"}}}))
            }
        })).route("/{id}/insights",get(|Query(q):Query<HashMap<String,String>>|async move{
            let metric=&q["metric"];
            if metric.contains("follows"){
                return Json(json!({"error":{"code":100}}))
            }
            let mut rows=vec![json!({"name":"reach","values":[{"value":100}]}),json!({"name":"saved","values":[{"value":0}]})];
            if metric.contains("ig_reels_video_view_total_time"){
                rows.push(json!({"name":"ig_reels_video_view_total_time","values":[{"value":92000}]}));
            }
            Json(json!({"data":rows}))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let m = Meta {
            client: Client::new(),
            host,
            account: "42".into(),
            token: "example".into(),
        };
        let (rows, cursor) = m.fetch(None).await.unwrap();
        assert!(cursor.is_none());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].format, "reel");
        assert_eq!(rows[0].title, "Sea Birds");
        assert_eq!(rows[1].format, "carousel");
        assert_eq!(rows[1].shares, None);
        assert_eq!(rows[1].follows, None);
        assert_eq!(rows[1].reach, Some(100));
        assert_eq!(rows[0].watch_ms, Some(92000));
        assert_eq!(rows[0].caption_chars, Some(9));
        assert_eq!(rows[0].saves, Some(0));
        assert!(m.get("../", "insights", &[]).await.is_err());
        task.abort()
    }
}
