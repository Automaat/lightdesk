use crate::{
    Error, config_dir,
    meta::{self, Meta, response},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, Utc};
use reqwest::{Client, Url};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs,
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    time::Instant,
};
use tokio::sync::Mutex;

const SCOPES: &str = "instagram_business_basic,instagram_business_manage_insights";
pub const CALLBACK: &str = "/api/instagram/callback";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(default)]
    allow_publish: bool,
    inbox: Option<crate::inbox::Settings>,
    client_id: String,
    client_secret: String,
    redirect_uri: String,
}

pub struct OAuth {
    settings: Settings,
    client: Client,
    graph: String,
    login: String,
    key: LessSafeKey,
    pending: Mutex<Option<(String, Instant)>>,
}

pub struct Grant {
    pub source: Meta,
    pub expires: DateTime<Utc>,
}

pub fn private_file(path: &Path) -> Result<String> {
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_file() && info.permissions().mode() & 0o077 == 0,
        "use a private file with mode 600"
    );
    Ok(fs::read_to_string(path)?)
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0u8; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::Storage)?;
    Ok(bytes)
}

impl OAuth {
    pub fn load() -> Result<Option<Self>> {
        let Some(dir) = config_dir() else {
            return Ok(None);
        };
        let path = dir.join("instagram-app.json");
        if !path.try_exists()? {
            return Ok(None);
        }
        ensure!(
            dir.symlink_metadata()?.is_dir() && dir.metadata()?.permissions().mode() & 0o077 == 0,
            "use mode 700 for the Lightdesk configuration directory"
        );
        let settings: Settings = serde_json::from_str(&private_file(&path)?)
            .map_err(|_| anyhow::anyhow!("invalid Instagram app configuration"))?;
        let url = Url::parse(&settings.redirect_uri).context("invalid redirect URI")?;
        ensure!(
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && url.path() == CALLBACK
                && meta::id(&settings.client_id)
                && !settings.client_secret.trim().is_empty(),
            "check app settings and HTTPS callback path"
        );
        let file = dir.join("instagram.key");
        if !file.try_exists()? {
            let bytes = random::<32>().map_err(|_| anyhow::anyhow!("random generator failed"))?;
            let mut out = fs::OpenOptions::new()
                .mode(0o600)
                .write(true)
                .create_new(true)
                .open(&file)?;
            out.write_all(&bytes)?;
            out.sync_all()?;
        }
        let info = file.symlink_metadata()?;
        ensure!(
            info.is_file() && info.permissions().mode() & 0o077 == 0,
            "use mode 600 for instagram.key"
        );
        Ok(Some(Self::new(settings, &fs::read(file)?)?))
    }

    fn new(settings: Settings, key: &[u8]) -> Result<Self> {
        if let Some(inbox) = &settings.inbox {
            inbox.validate()?;
        }
        Ok(Self {
            settings,
            client: meta::client()?,
            graph: "https://graph.instagram.com".into(),
            login: "https://api.instagram.com/oauth/access_token".into(),
            key: LessSafeKey::new(
                UnboundKey::new(&AES_256_GCM, key)
                    .map_err(|_| anyhow::anyhow!("invalid local key"))?,
            ),
            pending: Mutex::default(),
        })
    }

    pub fn inbox(&self) -> Option<&crate::inbox::Settings> {
        self.settings.inbox.as_ref()
    }

    pub fn inbox_binding(&self) -> Option<String> {
        self.inbox().map(|cfg| {
            format!(
                "{}:{}:{}",
                self.settings.client_id, cfg.comments, cfg.messages
            )
        })
    }

    fn scopes(&self) -> String {
        let mut scopes = vec![SCOPES];
        if self.settings.allow_publish {
            scopes.push("instagram_business_content_publish");
        }
        if let Some(cfg) = self.inbox() {
            if cfg.comments {
                scopes.push("instagram_business_manage_comments");
            }
            if cfg.messages {
                scopes.push("instagram_business_manage_messages");
            }
        }
        scopes.join(",")
    }

    fn granted(&self, permissions: &Value) -> bool {
        self.scopes().split(',').all(|scope| match permissions {
            Value::String(s) => s.split(',').any(|p| p.trim() == scope),
            Value::Array(a) => a.iter().any(|p| p == scope),
            Value::Null => self.inbox().is_none(),
            _ => false,
        })
    }

    pub async fn start(&self) -> Result<String, Error> {
        let state = random::<32>()?
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let url = Url::parse_with_params(
            "https://www.instagram.com/oauth/authorize",
            &[
                ("client_id", &*self.settings.client_id),
                ("response_type", "code"),
                ("scope", self.scopes().as_str()),
                ("redirect_uri", &self.settings.redirect_uri),
                ("state", &state),
            ],
        )
        .map_err(|_| Error::Meta)?;
        *self.pending.lock().await = Some((state, Instant::now()));
        Ok(url.into())
    }

    pub async fn cancel(&self) {
        self.pending.lock().await.take();
    }

    async fn consume(&self, state: &str) -> Result<(), Error> {
        let mut pending = self.pending.lock().await;
        if pending
            .as_ref()
            .is_some_and(|(key, time)| key == state && time.elapsed().as_secs() < 600)
        {
            pending.take();
            Ok(())
        } else {
            Err(Error::Access)
        }
    }

    pub async fn exchange(&self, state: &str, code: Option<&str>) -> Result<Grant, Error> {
        self.consume(state).await?;
        let code = code.filter(|c| !c.is_empty()).ok_or(Error::Access)?;
        let cfg = &self.settings;
        let v = response(self.client.post(&self.login).form(&[
            ("client_id", &*cfg.client_id),
            ("client_secret", &cfg.client_secret),
            ("redirect_uri", &cfg.redirect_uri),
            ("grant_type", "authorization_code"),
            ("code", code),
        ]))
        .await?;
        let short = v.pointer("/data/0").unwrap_or(&v);
        if !self.granted(&short["permissions"]) {
            return Err(Error::Access);
        }
        let token = short["access_token"].as_str().ok_or(Error::Access)?;
        let long = response(
            self.client
                .get(format!("{}/access_token", self.graph))
                .query(&[
                    ("grant_type", "ig_exchange_token"),
                    ("client_secret", &cfg.client_secret),
                    ("access_token", token),
                ]),
        )
        .await?;
        let mut grant = self.grant(String::new(), long)?;
        grant.source.identity().await?;
        grant.source.check_access().await?;
        Ok(grant)
    }

    fn grant(&self, account: String, v: Value) -> Result<Grant, Error> {
        let expires = v["expires_in"]
            .as_i64()
            .filter(|n| (1..=86400 * 90).contains(n))
            .ok_or(Error::Access)?;
        let token = v["access_token"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
            .ok_or(Error::Access)?;
        Ok(Grant {
            source: Meta::new(account, token.into(), &self.graph, self.client.clone()),
            expires: Utc::now() + Duration::seconds(expires),
        })
    }

    pub async fn refresh(&self, source: Meta) -> Result<Grant, Error> {
        let v = response(
            self.client
                .get(format!("{}/refresh_access_token", self.graph))
                .query(&[
                    ("grant_type", "ig_refresh_token"),
                    ("access_token", &*source.token),
                ]),
        )
        .await?;
        self.grant(source.account, v)
    }

    pub fn seal(&self, source: &Meta) -> Result<Vec<u8>, Error> {
        seal(&self.key, &source.account, &source.token)
    }

    pub fn open(&self, account: String, blob: Vec<u8>) -> Result<Meta, Error> {
        let token = open(&self.key, &account, blob)?;
        Ok(Meta::new(account, token, &self.graph, self.client.clone()))
    }
}

pub(crate) fn seal(key: &LessSafeKey, account: &str, token: &str) -> Result<Vec<u8>, Error> {
    let nonce = random::<12>()?;
    let mut data = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(account.as_bytes()),
        &mut data,
    )
    .map_err(|_| Error::Storage)?;
    Ok([nonce.as_slice(), &data].concat())
}

pub(crate) fn open(key: &LessSafeKey, account: &str, mut blob: Vec<u8>) -> Result<String, Error> {
    let (nonce, data) = blob.split_at_mut_checked(12).ok_or(Error::Storage)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| Error::Storage)?;
    let token = key
        .open_in_place(nonce, Aad::from(account.as_bytes()), data)
        .map_err(|_| Error::Storage)?;
    String::from_utf8(token.to_vec()).map_err(|_| Error::Storage)
}

#[cfg(test)]
impl OAuth {
    pub fn with_inbox(mut self, inbox: crate::inbox::Settings) -> Self {
        self.settings.inbox = Some(inbox);
        self
    }

    pub fn stub(host: &str) -> Self {
        let mut auth = Self::new(
            Settings {
                allow_publish: false,
                inbox: None,
                client_id: "4242".into(),
                client_secret: "synthetic-secret".into(),
                redirect_uri: format!("https://example.invalid{CALLBACK}"),
            },
            &[1; 32],
        )
        .unwrap();
        auth.graph = host.into();
        auth.login = format!("{host}/login");
        auth
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inbox_channels_require_explicit_grants() {
        let mut cfg = crate::inbox::fixture();
        cfg.messages = false;
        let auth = OAuth::stub("https://example.invalid").with_inbox(cfg);
        assert!(auth.scopes().contains("instagram_business_manage_comments"));
        assert!(!auth.scopes().contains("instagram_business_manage_messages"));
        assert!(!auth.granted(&Value::Null));
        assert!(!auth.granted(&Value::String(SCOPES.into())));
        assert!(auth.granted(&serde_json::json!(
            auth.scopes().split(',').collect::<Vec<_>>()
        )));
    }

    #[tokio::test]
    async fn only_one_pending_login() {
        let auth = OAuth::stub("https://example.invalid");
        let url = auth.start().await.unwrap();
        assert!(!url.contains("synthetic-secret"));
        let state = Url::parse(&url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == "state")
            .unwrap()
            .1
            .into_owned();
        assert!(auth.consume("bad").await.is_err());
        assert!(auth.exchange(&state, None).await.is_err());
        assert!(auth.consume(&state).await.is_err());
        *auth.pending.lock().await = Some((
            "old".into(),
            Instant::now() - std::time::Duration::from_secs(601),
        ));
        assert!(auth.consume("old").await.is_err());
    }

    #[test]
    fn encrypted_credentials_bind_to_profile() {
        let auth = OAuth::stub("https://example.invalid");
        let source = Meta::new(
            "42".into(),
            "test-secret".into(),
            &auth.graph,
            auth.client.clone(),
        );
        let sealed = auth.seal(&source).unwrap();
        assert_ne!(auth.seal(&source).unwrap(), sealed);
        assert!(auth.open("43".into(), sealed.clone()).is_err());
        assert_eq!(auth.open("42".into(), sealed).unwrap().token, "test-secret");
    }
}
