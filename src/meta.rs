pub(crate) mod delivery;
pub(crate) mod demographics;
pub(crate) mod publish;
use crate::{Error, data::Post};
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use std::{env, fs, path::Path, time::Duration};

#[derive(Clone, Copy, PartialEq)]
enum Login {
    Instagram,
    Unified,
}

#[derive(Clone)]
pub struct Meta {
    login: Login,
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
    graph_response(req, Endpoint::Standard).await
}

enum Endpoint {
    Standard,
    MediaInsights,
    Demographics,
}

async fn graph_response(req: reqwest::RequestBuilder, endpoint: Endpoint) -> Result<Value, Error> {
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
    // A missing breakdown grant must not revoke an otherwise working login.
    if matches!(endpoint, Endpoint::Demographics) && matches!(code, Some(10 | 200)) && status != 401
    {
        return Err(Error::Meta);
    }
    if status == 401 || status == 403 || matches!(code, Some(10 | 190 | 200)) {
        return Err(Error::Access);
    }
    if status.is_server_error() || v["error"]["is_transient"] == true {
        return Err(Error::Temporary);
    }
    // Meta cannot measure posts published before professional account conversion.
    if matches!(endpoint, Endpoint::MediaInsights)
        && status == 400
        && code == Some(100)
        && v["error"]["error_subcode"].as_i64() == Some(2108006)
    {
        return Ok(serde_json::json!({"data": []}));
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
        match (account, file) {
            (None, None) => {
                let Some(dir) = crate::config_dir() else {
                    return Ok(None);
                };
                Self::from_dir(&dir)
            }
            (Some(account), Some(path)) => {
                Self::manual(account, Path::new(&path), Login::Instagram).map(Some)
            }
            _ => anyhow::bail!("set both LIGHTDESK_IG_ID and LIGHTDESK_IG_TOKEN_FILE"),
        }
    }

    fn from_dir(dir: &Path) -> Result<Option<Self>> {
        let legacy = dir.join("instagram.token");
        let unified = dir.join("instagram-unified.token");
        let (path, login) = match (legacy.try_exists()?, unified.try_exists()?) {
            (false, false) => return Ok(None),
            (true, false) => (legacy, Login::Instagram),
            (false, true) => (unified, Login::Unified),
            (true, true) => anyhow::bail!("configure only one manual Instagram token"),
        };
        let account = fs::read_to_string(dir.join("instagram.id"))?;
        Self::manual(account.trim().to_owned(), &path, login).map(Some)
    }

    fn manual(account: String, path: &Path, login: Login) -> Result<Self> {
        let token = crate::oauth::private_file(path)?.trim().to_owned();
        ensure!(
            id(&account) && !token.is_empty() && !token.contains(char::is_whitespace),
            "invalid Meta configuration"
        );
        let graph = match login {
            Login::Instagram => "https://graph.instagram.com",
            Login::Unified => "https://graph.facebook.com",
        };
        Ok(Self {
            login,
            ..Self::new(account, token, graph, client()?)
        })
    }

    pub fn new(account: String, token: String, graph: &str, client: Client) -> Self {
        Self {
            login: Login::Instagram,
            account,
            token,
            host: format!("{graph}/v27.0"),
            client,
        }
    }

    pub async fn identity(&mut self) -> Result<Option<i64>, Error> {
        let (object, key_field, fields) = match self.login {
            Login::Instagram => ("me", "user_id", "user_id,followers_count"),
            Login::Unified if id(&self.account) => {
                (self.account.as_str(), "id", "id,followers_count")
            }
            Login::Unified => return Err(Error::Account),
        };
        let v = response(
            self.client
                .get(format!("{}/{object}", self.host))
                .query(&[("fields", fields)])
                .bearer_auth(&self.token),
        )
        .await?;
        let key = v[key_field]
            .as_str()
            .map(str::to_owned)
            .or_else(|| v[key_field].as_u64().map(|id| id.to_string()))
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
        let value = graph_response(
            self.client
                .get(format!("{}/{object}/{edge}", self.host))
                .query(params)
                .bearer_auth(&self.token),
            if edge == "insights" && object != self.account {
                Endpoint::MediaInsights
            } else if params.contains(&("metric", "follower_demographics")) {
                Endpoint::Demographics
            } else {
                Endpoint::Standard
            },
        )
        .await?;
        if !value["data"].is_array() || !value["error"].is_null() {
            return Err(Error::Meta);
        }
        Ok(value)
    }

    pub(crate) async fn recent_covers(&self) -> Result<Value, Error> {
        self.get(
            &self.account,
            "media",
            &[
                ("fields", "id,media_type,media_url,thumbnail_url"),
                ("limit", "18"),
            ],
        )
        .await
    }

    async fn post_metrics(&self, media_id: &str, product: Option<&str>) -> Result<Value, Error> {
        let options: &[&str] = match product {
            Some("REELS") => &[
                "reach,saved,shares,views,ig_reels_video_view_total_time,ig_reels_avg_watch_time,reels_skip_rate",
                "reach,saved,shares,views,ig_reels_video_view_total_time,ig_reels_avg_watch_time",
                "reach,saved,shares,ig_reels_video_view_total_time",
            ],
            Some("FEED") => &[
                "reach,saved,shares,views,follows",
                "reach,saved,shares,follows",
                "reach,saved,shares,views",
            ],
            _ => &["reach,saved,shares,views"],
        };
        for metrics in options {
            match self.get(media_id, "insights", &[("metric", metrics)]).await {
                Err(Error::Meta) => continue,
                result => return result,
            }
        }
        self.get(media_id, "insights", &[("metric", "reach,saved,shares")])
            .await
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
                    "id,caption,media_type,media_product_type,timestamp,like_count,comments_count",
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
                let stats = self
                    .post_metrics(media_id, item["media_product_type"].as_str())
                    .await?;
                let data = stats["data"].as_array().ok_or(Error::Meta)?;
                let value = |key: &str| {
                    data.iter()
                        .find(|m| m["name"] == key)
                        .map(|m| &m["values"][0]["value"])
                };
                let metric = |key: &str| value(key).and_then(Value::as_i64);
                let optional =
                    |v: &Value| v.as_i64().filter(|n| (0..=1_000_000_000_000).contains(n));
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
                    views: value("views").and_then(optional),
                    likes: optional(&item["like_count"]),
                    comments: optional(&item["comments_count"]),
                    avg_watch_ms: value("ig_reels_avg_watch_time").and_then(optional),
                    skip_pct: value("reels_skip_rate")
                        .and_then(Value::as_f64)
                        .filter(|n| (0.0..=100.0).contains(n)),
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
    async fn preconversion_posts_keep_metadata_and_do_not_block_the_page() {
        use axum::http::StatusCode;

        let unavailable = || async {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":{"code":100,"error_subcode":2108006}})),
            )
        };
        let media = |Query(q): Query<HashMap<String, String>>| async move {
            if let Some(after) = q.get("after") {
                assert_eq!(after, "next");
                return Json(json!({"data":[]}));
            }
            Json(json!({
                "data": [
                    {"id":"11","caption":"Archive","media_type":"IMAGE",
                     "media_product_type":"FEED","timestamp":"2017-01-02T11:00:00Z"},
                    {"id":"12","media_type":"IMAGE","media_product_type":"FEED",
                     "timestamp":"2017-01-03T11:00:00Z"}
                ],
                "paging":{"next":"ignored","cursors":{"after":"next"}}
            }))
        };
        let measured =
            || async { Json(json!({"data":[{"name":"reach","values":[{"value":12}]}]})) };
        let routes = Router::new()
            .route("/42/media", get(media))
            .route("/11/insights", get(unavailable))
            .route("/12/insights", get(measured))
            .route("/42/insights", get(unavailable))
            .route(
                "/13/insights",
                get(|| async {
                    (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error":{"code":100,"error_subcode":2108007}})),
                    )
                }),
            )
            .route(
                "/14/insights",
                get(|| async {
                    (
                        StatusCode::FORBIDDEN,
                        Json(json!({"error":{"code":100,"error_subcode":2108006}})),
                    )
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let m = Meta {
            login: Login::Unified,
            client: client().unwrap(),
            host,
            account: "42".into(),
            token: "example".into(),
        };
        let (rows, cursor) = m.fetch(None).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert!(cursor.is_none());
        assert_eq!(rows[0].title, "Archive");
        let p = &rows[0];
        assert_eq!(
            [p.reach, p.saves, p.shares, p.follows, p.watch_ms],
            [None; 5]
        );
        assert_eq!(rows[1].reach, Some(12));
        crate::data::validate(&rows).unwrap();
        assert!(matches!(m.daily(2).await, Err(Error::Meta)));
        assert!(matches!(
            m.get("13", "insights", &[]).await,
            Err(Error::Meta)
        ));
        assert!(matches!(
            m.get("14", "insights", &[]).await,
            Err(Error::Access)
        ));
        task.abort();
    }

    #[tokio::test]
    async fn unified_login_reads_only_the_configured_instagram_account() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("instagram-unified.token");
        assert!(Meta::from_dir(root).unwrap().is_none());
        fs::write(&file, "example\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(root.join("instagram.id"), "42\n").unwrap();
        assert!(Meta::from_dir(root).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(root.join("instagram.id"), "../me").unwrap();
        assert!(Meta::from_dir(root).is_err());
        fs::write(root.join("instagram.id"), "42\n").unwrap();
        let mut m = Meta::from_dir(root).unwrap().unwrap();
        assert_eq!(m.host, "https://graph.facebook.com/v27.0");
        let legacy = root.join("instagram.token");
        fs::hard_link(&file, &legacy).unwrap();
        assert!(Meta::from_dir(root).is_err());
        fs::remove_file(file).unwrap();
        let mut old = Meta::from_dir(root).unwrap().unwrap();
        assert_eq!(old.host, "https://graph.instagram.com/v27.0");

        let routes = Router::new()
            .route(
                "/42",
                get(
                    |h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                        assert_eq!(h["authorization"], "Bearer example");
                        assert_eq!(q.len(), 1);
                        assert_eq!(q["fields"], "id,followers_count");
                        Json(json!({"id":"42","followers_count":17}))
                    },
                ),
            )
            .route(
                "/43",
                get(|| async { Json(json!({"id":"42","user_id":"43"})) }),
            )
            .route(
                "/me",
                get(|| async { Json(json!({"user_id":42,"id":"99"})) }),
            )
            .route("/42/insights", get(|| async { Json(json!({"data":[]})) }))
            .route("/42/media", get(|| async { Json(json!({"data":[]})) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        m.host = format!("http://{}", listener.local_addr().unwrap());
        old.host.clone_from(&m.host);
        let task = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        assert_eq!(old.identity().await.unwrap(), None);
        assert_eq!(m.identity().await.unwrap(), Some(17));
        m.check_access().await.unwrap();
        assert!(matches!(m.preflight("42", false).await, Err(Error::Access)));
        assert!(matches!(m.publish("17").await, Err(Error::Access)));
        m.account = "43".into();
        assert!(matches!(m.identity().await, Err(Error::Account)));
        task.abort();
    }

    #[tokio::test]
    async fn reads_two_pages_and_preserves_absent_metrics() {
        let routes=Router::new().route("/42/media",get(|h:HeaderMap,Query(q):Query<HashMap<String,String>>|async move{
            assert_eq!(h["authorization"],"Bearer example");
            assert!(!q.contains_key("access_token"));
            if q.get("after").map(String::as_str)==Some("tail"){
                Json(json!({"data":[{"id":"12","media_type":"CAROUSEL_ALBUM","media_product_type":"FEED","timestamp":"2025-01-03T11:00:00Z"}]}))
            }else{
                Json(json!({"data":[{"id":"11","media_type":"VIDEO","media_product_type":"REELS","timestamp":"2025-01-02T11:00:00+0000","caption":"Sea\nBirds","like_count":0,"comments_count":7}],
                    "paging":{"next":"https://example.invalid","cursors":{"after":"tail"}}}))
            }
        })).route("/{id}/insights",get(|Query(q):Query<HashMap<String,String>>|async move{
            let metric=&q["metric"];
            if metric.contains("follows"){
                return Json(json!({"error":{"code":100}}))
            }
            let mut rows=vec![json!({"name":"reach","values":[{"value":100}]}),json!({"name":"saved","values":[{"value":0}]})];
            if metric.contains("reels_skip_rate"){
                rows.push(json!({"name":"reels_skip_rate","values":[{"value":43.25}]}));
                rows.push(json!({"name":"ig_reels_avg_watch_time","values":[{"value":8250}]}));
                rows.push(json!({"name":"views","values":[{"value":410}]}));
            }
            if metric.contains("ig_reels_video_view_total_time"){
                rows.push(json!({"name":"ig_reels_video_view_total_time","values":[{"value":92000}]}));
            }
            Json(json!({"data":rows}))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let m = Meta {
            login: Login::Instagram,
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
        assert_eq!(rows[0].skip_pct, Some(43.25));
        assert_eq!(rows[0].views, Some(410));
        assert_eq!(rows[0].avg_watch_ms, Some(8250));
        assert_eq!(rows[0].likes, Some(0));
        assert_eq!(rows[0].comments, Some(7));
        assert_eq!(rows[0].caption_chars, Some(9));
        assert_eq!(rows[0].saves, Some(0));
        assert!(m.get("../", "insights", &[]).await.is_err());
        task.abort()
    }
}
