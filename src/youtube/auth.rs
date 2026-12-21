use super::*;
use crate::oauth;
use axum::{extract::RawQuery, http::HeaderMap, middleware};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Url};
use ring::{
    aead::{AES_256_GCM, LessSafeKey, UnboundKey},
    digest::{SHA256, digest},
};
use std::{
    fs,
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
};
use tokio::{net::TcpListener, sync::oneshot};

pub(super) const SCOPES: &str = "https://www.googleapis.com/auth/youtube.readonly https://www.googleapis.com/auth/yt-analytics.readonly";

#[derive(Deserialize)]
struct File {
    installed: Desktop,
}
#[derive(Deserialize)]
struct Desktop {
    client_id: String,
    client_secret: String,
}

pub(super) struct Google {
    desktop: Desktop,
    key: LessSafeKey,
    pub client: Client,
    pub data: String,
    pub analytics: String,
    pub oauth: String,
}

pub(super) struct Grant {
    pub access: String,
    pub refresh: Option<String>,
}

impl Google {
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let private = |p: &Path, mode| -> anyhow::Result<()> {
            let info = p.symlink_metadata()?;
            anyhow::ensure!(
                info.permissions().mode() & 0o7777 == mode
                    && if mode == 0o700 {
                        info.is_dir()
                    } else {
                        info.is_file()
                    },
                "private file required"
            );
            Ok(())
        };
        private(dir, 0o700)?;
        let file = dir.join("youtube-client.json");
        private(&file, 0o600)?;
        let File { installed: desktop } = serde_json::from_str(&oauth::private_file(&file)?)
            .map_err(|_| anyhow::anyhow!("invalid desktop client"))?;
        anyhow::ensure!(
            desktop.client_id.ends_with(".apps.googleusercontent.com")
                && desktop
                    .client_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-.".contains(&c))
                && !desktop.client_secret.trim().is_empty(),
            "invalid desktop client"
        );
        let path = dir.join("youtube.key");
        if !path.try_exists()? {
            let bytes =
                oauth::random::<32>().map_err(|_| anyhow::anyhow!("random generator failed"))?;
            let mut f = fs::OpenOptions::new()
                .mode(0o600)
                .write(true)
                .create_new(true)
                .open(&path)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
        }
        private(&path, 0o600)?;
        let key = LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &fs::read(path)?)
                .map_err(|_| anyhow::anyhow!("invalid key"))?,
        );
        Ok(Self {
            desktop,
            key,
            client: crate::meta::client()?,
            data: "https://www.googleapis.com/youtube/v3".into(),
            analytics: "https://youtubeanalytics.googleapis.com/v2/reports".into(),
            oauth: "https://oauth2.googleapis.com".into(),
        })
    }

    pub fn seal(&self, channel: &str, token: &str) -> Result<Vec<u8>, Error> {
        oauth::seal(
            &self.key,
            &format!("{}:{channel}", self.desktop.client_id),
            token,
        )
    }
    pub fn open(&self, row: &tokio_postgres::Row) -> Result<String, Error> {
        let channel: &str = row.get("channel");
        oauth::open(
            &self.key,
            &format!("{}:{channel}", self.desktop.client_id),
            row.get("credential"),
        )
    }
    pub async fn revoke(&self, token: &str) -> bool {
        self.client
            .post(format!("{}/revoke", self.oauth))
            .form(&[("token", token)])
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }
    pub async fn token(&self, params: &[(&str, &str)]) -> Result<Grant, Error> {
        let mut fields = vec![
            ("client_id", self.desktop.client_id.as_str()),
            ("client_secret", self.desktop.client_secret.as_str()),
        ];
        fields.extend_from_slice(params);
        let response = self
            .client
            .post(format!("{}/token", self.oauth))
            .form(&fields)
            .send()
            .await
            .map_err(|_| Error::Youtube)?;
        let status = response.status();
        let body = response.json::<Value>().await.map_err(|_| Error::Youtube)?;
        if !status.is_success() {
            return Err(if body["error"] == "invalid_grant" {
                Error::Revoked
            } else {
                Error::Youtube
            });
        }
        let access = body["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(Error::Youtube)?
            .to_owned();
        let refresh = body["refresh_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from);
        let scopes = body["scope"]
            .as_str()
            .unwrap_or_default()
            .split_ascii_whitespace()
            .collect::<Vec<_>>();
        if (!scopes.is_empty() || params.contains(&("grant_type", "authorization_code")))
            && !(scopes.len() == 2 && SCOPES.split_ascii_whitespace().all(|s| scopes.contains(&s)))
        {
            self.revoke(refresh.as_deref().unwrap_or(&access)).await;
            return Err(Error::Revoked);
        }
        Ok(Grant { access, refresh })
    }
}

struct Login {
    app: App,
    google: Arc<Google>,
    redirect: String,
    state: String,
    verifier: String,
    done: tokio::sync::Mutex<Option<oneshot::Sender<()>>>,
}

#[derive(Deserialize)]
pub(super) struct Consent {
    accept: bool,
    agents: bool,
}

pub(super) async fn start(
    State(app): State<App>,
    Extension(service): Extension<Service>,
    headers: HeaderMap,
    Json(consent): Json<Consent>,
) -> Result<Json<String>, Error> {
    if !consent.accept
        || !matches!(
            headers.get("host").and_then(|h| h.to_str().ok()),
            Some("127.0.0.1:8790" | "localhost:8790")
        )
        || headers.contains_key("x-forwarded-host")
    {
        return Err(Error::Confirm);
    }
    let google = service.0.ok_or(Error::Storage)?;
    let socket = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| Error::Storage)?;
    let redirect = format!(
        "http://{}/",
        socket.local_addr().map_err(|_| Error::Storage)?
    );
    let state = URL_SAFE_NO_PAD.encode(oauth::random::<32>()?);
    let verifier = URL_SAFE_NO_PAD.encode(oauth::random::<32>()?);
    let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
    let mut url =
        Url::parse("https://accounts.google.com/o/oauth2/v2/auth").map_err(|_| Error::Storage)?;
    url.query_pairs_mut().extend_pairs([
        ("client_id", &*google.desktop.client_id),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ]);
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    lock(&tx).await?;
    let inserted=tx.execute("INSERT INTO youtube(pending,agents) VALUES($1,$2)
        ON CONFLICT(owner) DO UPDATE SET pending=$1,agents=$2,verified=now(),problem=NULL
        WHERE youtube.channel IS NULL AND (youtube.pending IS NULL OR youtube.verified < now()-interval '5 minutes')",
        &[&state,&consent.agents]).await?;
    if inserted == 0 {
        return Err(Error::Busy);
    }
    tx.commit().await?;
    let (done, wait) = oneshot::channel();
    let login = Arc::new(Login {
        app,
        google,
        redirect,
        state: state.clone(),
        verifier,
        done: tokio::sync::Mutex::new(Some(done)),
    });
    let router = Router::new()
        .route("/", get(callback))
        .layer(middleware::from_fn(crate::private_headers))
        .with_state(login);
    tokio::spawn(async move {
        let shutdown = async move {
            let _ = tokio::time::timeout(Duration::from_secs(300), wait).await;
        };
        let _ = axum::serve(socket, router)
            .with_graceful_shutdown(shutdown)
            .await;
        let _ = db
            .execute(
                "UPDATE youtube SET pending=NULL,problem='login' WHERE pending=$1",
                &[&state],
            )
            .await;
    });
    Ok(Json(url.into()))
}

async fn callback(
    State(login): State<Arc<Login>>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<&'static str, Error> {
    let host = headers
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    let pairs: Vec<_> = reqwest::Url::parse(&login.redirect)
        .map_err(|_| Error::Youtube)?
        .join(&format!("?{}", query.unwrap_or_default()))
        .map_err(|_| Error::Youtube)?
        .query_pairs()
        .into_owned()
        .collect();
    let field = |name: &str| {
        let mut values = pairs.iter().filter(|(k, _)| k == name);
        let v = values.next()?;
        values.next().is_none().then_some(v.1.as_str())
    };
    if format!("http://{host}/") != login.redirect || field("state") != Some(&login.state) {
        return Err(Error::Youtube);
    }
    let done = login.done.lock().await.take().ok_or(Error::Youtube)?;
    let mut db = login.app.connect().await?;
    let tx = db.transaction().await?;
    if tx.query_opt("SELECT owner FROM youtube WHERE pending=$1 AND verified>now()-interval '5 minutes' FOR UPDATE",&[&login.state]).await?.is_none(){
        return Err(Error::Youtube)
    }
    let code = field("code")
        .filter(|c| !c.is_empty() && field("error").is_none())
        .ok_or(Error::Youtube)?;
    let g = &login.google;
    let grant = g
        .token(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &login.redirect),
            ("code_verifier", &login.verifier),
        ])
        .await?;
    let saved = async {
        let refresh = grant.refresh.as_deref().ok_or(Error::Youtube)?;
        let channel = g.channel(&grant.access).await?;
        let encrypted = g.seal(&channel.id, refresh)?;
        let sql = "UPDATE youtube SET pending=NULL,channel=$1,credential=$2,next_run=now(),
                 verified=now(),title=$3,connected_at=now()";
        tx.execute(
            sql,
            &[&channel.id, &encrypted, &label(&channel.snippet.title)],
        )
        .await?;
        tx.commit().await?;
        Ok::<_, Error>(())
    }
    .await;
    if saved.is_err() {
        g.revoke(grant.refresh.as_deref().unwrap_or(&grant.access))
            .await;
    }
    saved?;
    let _ = done.send(());
    Ok("Połączono YouTube. Zamknij tę kartę i wróć do Lightdesk.")
}
