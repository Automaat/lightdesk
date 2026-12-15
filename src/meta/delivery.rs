use super::Error;
use reqwest::{Client, redirect::Policy};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    enabled: bool,
    account_id: String,
    bucket: String,
    key_id: String,
    secret: String,
}

pub(crate) struct Delivery {
    bucket: Bucket,
    credentials: Credentials,
    client: Client,
}

impl Delivery {
    pub(crate) fn load() -> Option<Self> {
        let file = crate::config_dir()?.join("publishing.json");
        Self::from_settings(serde_json::from_str(&crate::oauth::private_file(&file).ok()?).ok()?)
    }

    fn from_settings(cfg: Settings) -> Option<Self> {
        if !cfg.enabled
            || cfg.account_id.len() != 32
            || !cfg.account_id.bytes().all(|b| b.is_ascii_hexdigit())
            || !(3..=63).contains(&cfg.bucket.len())
            || cfg.bucket.starts_with('-')
            || cfg.bucket.ends_with('-')
            || !cfg
                .bucket
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || cfg.key_id.trim().is_empty()
            || cfg.secret.trim().is_empty()
        {
            return None;
        }
        let endpoint = format!("https://{}.r2.cloudflarestorage.com", cfg.account_id)
            .parse()
            .ok()?;
        Some(Self {
            bucket: Bucket::new(endpoint, UrlStyle::Path, cfg.bucket, "auto").ok()?,
            credentials: Credentials::new(cfg.key_id, cfg.secret),
            client: Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .https_only(true)
                .timeout(Duration::from_secs(90))
                .build()
                .ok()?,
        })
    }

    pub(crate) async fn upload(&self, key: &str, data: Vec<u8>) -> Result<String, Error> {
        let mime = if key.ends_with(".mp4") {
            "video/mp4"
        } else {
            "image/jpeg"
        };
        let mut put = self.bucket.put_object(Some(&self.credentials), key);
        put.headers_mut().insert("content-type", mime);
        let url = put.sign(Duration::from_secs(180));
        let res = self
            .client
            .put(url)
            .header("content-type", mime)
            .body(data)
            .send()
            .await
            .map_err(|_| Error::Temporary)?;
        if res.status().is_server_error() || res.status() == 429 {
            return Err(Error::Temporary);
        }
        if !res.status().is_success() {
            return Err(Error::Storage);
        }
        Ok(self
            .bucket
            .get_object(Some(&self.credentials), key)
            .sign(Duration::from_secs(900))
            .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn puts_only_the_signed_artifact_and_returns_a_separate_read_url() {
        use axum::{
            Router,
            http::{HeaderMap, Uri},
            routing::put,
        };
        let routes = Router::new().route(
            "/test/lightdesk/sample.jpg",
            put(|uri: Uri, headers: HeaderMap, body: String| async move {
                assert!(uri.query().unwrap().contains("X-Amz-Expires=180"));
                assert_eq!(headers["content-type"], "image/jpeg");
                assert_eq!(body, "synthetic");
                "ok"
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let stub = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let d = Delivery {
            bucket: Bucket::new(host.parse().unwrap(), UrlStyle::Path, "test", "auto").unwrap(),
            credentials: Credentials::new("key", "synthetic-secret"),
            client: Client::builder().no_proxy().build().unwrap(),
        };
        let link = d
            .upload("lightdesk/sample.jpg", b"synthetic".to_vec())
            .await
            .unwrap();
        assert!(link.starts_with(&format!("{host}/test/lightdesk/sample.jpg?")));
        assert!(link.contains("X-Amz-Expires=900"));
        assert!(!link.contains("synthetic-secret"));
        stub.abort();
    }

    #[test]
    fn restrict_storage_to_private_configured_origin() {
        let settings = || Settings {
            enabled: true,
            account_id: "a".repeat(32),
            bucket: "synthetic".into(),
            key_id: "key".into(),
            secret: "sample-secret".into(),
        };
        let mut cfg = settings();
        cfg.enabled = false;
        assert!(Delivery::from_settings(cfg).is_none());
        for bucket in ["../other", "127.0.0.1", "other?redirect", "a/b", "abc@evil"] {
            let mut cfg = settings();
            cfg.bucket = bucket.into();
            assert!(Delivery::from_settings(cfg).is_none());
        }
        let d = Delivery::from_settings(settings()).unwrap();
        let url = d
            .bucket
            .get_object(Some(&d.credentials), "temporary/item.jpg")
            .sign(Duration::from_secs(900));
        assert_eq!(url.path(), "/synthetic/temporary/item.jpg");
        assert!(url.as_str().contains("X-Amz-Expires=900"));
        assert!(!url.as_str().contains("sample-secret"));
    }
}
