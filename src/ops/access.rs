use crate::{App, oauth, sync};
use anyhow::{Result, ensure};
use axum::{
    Router,
    extract::{Request, State},
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tailnet {
    host: String,
    login: String,
}

impl Tailnet {
    fn load() -> Result<Option<Self>> {
        let Some(dir) = crate::config_dir() else {
            return Ok(None);
        };
        let path = dir.join("tailnet.json");
        if !path.try_exists()? {
            return Ok(None);
        }
        let cfg: Self = serde_json::from_str(&oauth::private_file(&path)?)
            .map_err(|_| anyhow::anyhow!("invalid tailnet configuration"))?;
        let url = reqwest::Url::parse(&format!("https://{}", cfg.host)).ok();
        ensure!(
            url.is_some_and(|u| u.domain().is_some_and(|d| d.ends_with(".ts.net"))
                && u.origin().ascii_serialization() == format!("https://{}", cfg.host))
                && !cfg.login.is_empty()
                && cfg.login.bytes().all(|c| c.is_ascii_graphic() && c != b','),
            "invalid tailnet origin or login"
        );
        Ok(Some(cfg))
    }

    fn accepts(&self, req: &Request) -> bool {
        let exact = |name: &str, value: &str| {
            let mut values = req.headers().get_all(name).iter();
            values.next().is_some_and(|v| v == value) && values.next().is_none()
        };
        // Serve overwrites the identity and forwarding headers on its own loopback port.
        exact("tailscale-user-login", &self.login)
            && exact("x-forwarded-host", &self.host)
            && exact("x-forwarded-proto", "https")
            && (!req.headers().contains_key("sec-fetch-site")
                || exact("sec-fetch-site", "same-origin")
                || exact("sec-fetch-site", "none"))
            && (matches!(*req.method(), Method::GET | Method::HEAD)
                || (req.method() == Method::POST
                    && exact("origin", &format!("https://{}", self.host))
                    && exact("x-lightdesk", "1")))
    }
}

async fn check(State(cfg): State<Arc<Tailnet>>, req: Request, next: Next) -> Response {
    if !cfg.accepts(&req) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

async fn listen(port: u16, router: Router) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tokio::spawn(async move {
        if axum::serve(listener, router).await.is_err() {
            eprintln!("Lightdesk auxiliary listener stopped");
        }
    });
    Ok(())
}

pub(crate) async fn start(app: &App, routes: Router) -> Result<()> {
    if app.oauth.is_some() {
        let callbacks = sync::callbacks()
            .with_state(app.clone())
            .layer(middleware::from_fn(crate::private_headers));
        listen(8793, callbacks).await?;
    }
    if let Some(cfg) = Tailnet::load()? {
        listen(
            8792,
            routes.layer(middleware::from_fn_with_state(Arc::new(cfg), check)),
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    #[tokio::test]
    async fn private_proxy_gates_static_files_and_api() {
        let cfg = Arc::new(Tailnet {
            host: "desk.example.ts.net".into(),
            login: "test@example.invalid".into(),
        });
        let router = Router::new()
            .route("/api/report", axum::routing::get(|| async { "private" }))
            .fallback(|| async { "page" })
            .layer(middleware::from_fn_with_state(cfg.clone(), check));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for path in ["/", "/api/report"] {
            let get = || {
                client
                    .get(format!("http://{addr}{path}"))
                    .header("x-forwarded-host", &cfg.host)
                    .header("x-forwarded-proto", "https")
            };
            assert_eq!(get().send().await.unwrap().status(), 403);
            assert_eq!(
                get()
                    .header("tailscale-user-login", &cfg.login)
                    .send()
                    .await
                    .unwrap()
                    .status(),
                200
            );
        }
        task.abort();
    }

    #[test]
    fn serve_requires_identity_and_same_origin() {
        let cfg = Tailnet {
            host: "desk.example.ts.net:8443".into(),
            login: "test@example.invalid".into(),
        };
        let mut req = Request::builder()
            .uri("/api/report")
            .header("x-forwarded-host", &cfg.host)
            .header("x-forwarded-proto", "https")
            .body(Body::empty())
            .unwrap();
        assert!(!cfg.accepts(&req));
        req.headers_mut()
            .insert("tailscale-user-login", "other".parse().unwrap());
        assert!(!cfg.accepts(&req));
        req.headers_mut()
            .insert("tailscale-user-login", cfg.login.parse().unwrap());
        assert!(cfg.accepts(&req));
        *req.method_mut() = Method::POST;
        assert!(!cfg.accepts(&req));
        req.headers_mut()
            .insert("x-lightdesk", "1".parse().unwrap());
        req.headers_mut()
            .insert("origin", "https://wrong.example".parse().unwrap());
        assert!(!cfg.accepts(&req));
        req.headers_mut()
            .insert("origin", format!("https://{}", cfg.host).parse().unwrap());
        assert!(cfg.accepts(&req));
        for (k, v) in [
            ("tailscale-user-login", "other"),
            ("origin", "null"),
            ("x-forwarded-proto", "http"),
            ("x-forwarded-host", "elsewhere"),
            ("sec-fetch-site", "cross-site"),
        ] {
            let mut other = Request::new(Body::empty());
            *other.method_mut() = req.method().clone();
            *other.headers_mut() = req.headers().clone();
            other.headers_mut().append(k, v.parse().unwrap());
            assert!(!cfg.accepts(&other));
        }
    }
}
