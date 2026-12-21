use super::*;
use crate::archive::agent::label;
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, HashSet};

pub(super) const METRICS: &str = "views,engagedViews,estimatedMinutesWatched,averageViewDuration,averageViewPercentage,subscribersGained,subscribersLost";
#[derive(Serialize, Deserialize, JsonSchema, Clone)]
pub(crate) struct Metrics {
    views: u64,
    #[serde(rename = "engagedViews")]
    engaged_views: u64,
    #[serde(rename = "estimatedMinutesWatched")]
    minutes: f64,
    #[serde(rename = "averageViewDuration")]
    duration: f64,
    #[serde(rename = "averageViewPercentage")]
    percentage: f64,
    #[serde(rename = "subscribersGained")]
    gained: u64,
    #[serde(rename = "subscribersLost")]
    lost: u64,
}

#[derive(Deserialize)]
struct RankedVideo {
    video: String,
    #[serde(flatten)]
    metrics: Metrics,
}

#[derive(Deserialize)]
pub(super) struct Classification {
    pub video: String,
    #[serde(rename = "creatorContentType")]
    kind: Option<String>,
}

pub(super) fn format_for(rows: &[Classification], video: &str) -> Option<&'static str> {
    let mut matches = rows.iter().filter(|row| row.video == video);
    let kind = matches.next()?.kind.as_deref()?;
    if matches.next().is_some() {
        return None;
    }
    match kind.to_ascii_uppercase().as_str() {
        "SHORTS" => Some("SHORTS"),
        "VIDEOONDEMAND" | "VIDEO_ON_DEMAND" => Some("VIDEO_ON_DEMAND"),
        "LIVESTREAM" | "LIVE_STREAM" => Some("LIVE_STREAM"),
        "STORY" => Some("STORY"),
        _ => None,
    }
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
pub(crate) struct Video {
    pub video: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_ref: Option<String>,
    #[serde(default)]
    pub public: bool,
    #[serde(rename = "creatorContentType")]
    pub kind: String,
    pub untrusted_title: Option<String>,
    pub published_at: Option<String>,
    #[serde(flatten)]
    metrics: Metrics,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
pub(crate) struct Traffic {
    #[serde(rename = "insightTrafficSourceType")]
    source: String,
    views: u64,
    #[serde(rename = "estimatedMinutesWatched")]
    minutes: f64,
}
#[derive(Serialize, Deserialize, JsonSchema, Clone)]
pub(crate) struct Point {
    #[serde(rename = "elapsedVideoTimeRatio")]
    elapsed: f64,
    #[serde(rename = "audienceWatchRatio")]
    ratio: f64,
}
#[derive(Serialize, Deserialize, JsonSchema, Clone)]
pub(crate) struct Retention {
    pub video: String,
    pub points: Vec<Point>,
}
#[derive(Serialize, Deserialize, JsonSchema, Clone)]
pub(crate) struct Reports {
    pub requested: Period,
    pub channel: Option<Metrics>,
    pub videos: Vec<Video>,
    pub traffic: Vec<Traffic>,
    pub retention: Option<Retention>,
    pub missing: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct Channel {
    pub id: String,
    pub snippet: Snippet,
    #[serde(rename = "contentDetails")]
    pub details: Option<Details>,
    status: Option<Status>,
}
#[derive(Deserialize)]
pub(super) struct Details {
    #[serde(rename = "relatedPlaylists")]
    pub playlists: Playlists,
}
#[derive(Deserialize)]
pub(super) struct Playlists {
    pub uploads: String,
}
#[derive(Deserialize)]
struct Status {
    #[serde(rename = "privacyStatus")]
    privacy: String,
}
#[derive(Deserialize)]
pub(super) struct Snippet {
    pub title: String,
    #[serde(rename = "channelId")]
    channel: Option<String>,
    #[serde(rename = "publishedAt")]
    pub published: Option<chrono::DateTime<Utc>>,
}
#[derive(Deserialize)]
struct Items {
    items: Vec<Channel>,
    #[serde(rename = "nextPageToken")]
    next: Option<String>,
}
#[derive(Deserialize)]
struct Column {
    name: String,
}
#[derive(Deserialize)]
pub(super) struct Table {
    #[serde(rename = "columnHeaders")]
    columns: Vec<Column>,
    #[serde(default)]
    rows: Vec<Vec<Value>>,
}

pub(super) fn valid_id(id: &str, len: usize) -> bool {
    id.len() == len
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

impl Table {
    pub(super) fn parse<T: DeserializeOwned>(
        self,
        dimensions: &str,
        metrics: &str,
    ) -> Result<Vec<T>, Error> {
        let names: Vec<_> = self.columns.iter().map(|c| c.name.as_str()).collect();
        let fields: Vec<_> = dimensions
            .split(',')
            .filter(|s| !s.is_empty())
            .chain(metrics.split(','))
            .collect();
        if names.len() != fields.len() || !fields.iter().all(|s| names.contains(s)) {
            return Err(Error::Youtube);
        }
        self.rows
            .into_iter()
            .map(|row| {
                if row.len() != names.len() {
                    return Err(Error::Youtube);
                }
                let object = names
                    .iter()
                    .zip(row)
                    .map(|(k, v)| (k.to_string(), v))
                    .collect();
                serde_json::from_value(Value::Object(object)).map_err(|_| Error::Youtube)
            })
            .collect()
    }
}

async fn get<T: DeserializeOwned>(req: reqwest::RequestBuilder, access: &str) -> Result<T, Error> {
    req.bearer_auth(access)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| Error::Youtube)?
        .json()
        .await
        .map_err(|_| Error::Youtube)
}

impl Google {
    pub(super) async fn channel(&self, access: &str) -> Result<Channel, Error> {
        let mut data: Items = get(
            self.client.get(format!("{}/channels", self.data)).query(&[
                ("part", "snippet,contentDetails"),
                ("mine", "true"),
                ("fields", "nextPageToken,items(id,snippet(title,publishedAt),contentDetails/relatedPlaylists/uploads)"),
            ]),
            access,
        )
        .await?;
        if data.items.len() != 1 || data.next.is_some() {
            return Err(Error::Youtube);
        }
        data.items
            .pop()
            .filter(|c| valid_id(&c.id, 24) && c.id.starts_with("UC"))
            .ok_or(Error::Youtube)
    }

    async fn titles(
        &self,
        access: &str,
        channel: &str,
        ids: &str,
        videos: &mut [Video],
    ) -> Result<(), Error> {
        let data: Items = get(
            self.client.get(format!("{}/videos", self.data)).query(&[
                ("part", "snippet,status"),
                ("id", ids),
                (
                    "fields",
                    "items(id,snippet(title,channelId,publishedAt),status/privacyStatus)",
                ),
            ]),
            access,
        )
        .await?;
        let items: BTreeMap<_, _> = data
            .items
            .into_iter()
            .filter(|c| c.snippet.channel.as_deref() == Some(channel))
            .map(|c| {
                (
                    c.id,
                    (c.snippet, c.status.is_some_and(|s| s.privacy == "public")),
                )
            })
            .collect();
        for v in videos {
            if let Some((s, public)) = items.get(&v.video) {
                v.public = *public;
                v.untrusted_title = Some(label(&s.title));
                v.published_at = s.published.map(|d| d.to_rfc3339());
            }
        }
        Ok(())
    }

    async fn report<T: DeserializeOwned>(
        &self,
        access: &str,
        period: &Period,
        dimensions: &str,
        metrics: &str,
        extra: &[(&str, &str)],
    ) -> Result<Vec<T>, Error> {
        let mut req = self
            .client
            .get(&self.analytics)
            .query(&[
                ("ids", "channel==MINE"),
                ("metrics", metrics),
                ("startDate", &period.start),
                ("endDate", &period.end),
            ])
            .query(extra);
        if !dimensions.is_empty() {
            req = req.query(&[("dimensions", dimensions)])
        }
        let table: Table = get(req, access).await?;
        table.parse(dimensions, metrics)
    }

    async fn classify(
        &self,
        access: &str,
        period: &Period,
        ids: &str,
        videos: &mut [Video],
    ) -> Result<bool, Error> {
        let rows = self
            .report::<Classification>(
                access,
                period,
                "video,creatorContentType",
                "views",
                &[("filters", &format!("video=={ids}"))],
            )
            .await?;
        // Only a unique, recognized type confirms a video's format.
        for video in videos.iter_mut() {
            if let Some(kind) = format_for(&rows, &video.video) {
                video.kind = kind.into();
            }
        }
        Ok(videos.iter().all(|v| v.kind != "UNSPECIFIED"))
    }

    pub(super) async fn reports(
        &self,
        access: &str,
        period: Period,
        channel: &str,
    ) -> Result<Reports, Error> {
        let (totals, top, sources) = tokio::join!(
            self.report::<Metrics>(access, &period, "", METRICS, &[]),
            self.report::<RankedVideo>(
                access,
                &period,
                "video",
                METRICS,
                &[("sort", "-views"), ("maxResults", "20")]
            ),
            self.report::<Traffic>(
                access,
                &period,
                "insightTrafficSourceType",
                "views,estimatedMinutesWatched",
                &[]
            )
        );
        let mut missing = Vec::new();
        let mut failed = Vec::new();
        let mut note = |name: &str, result: Result<bool, Error>| match result {
            Err(_) => failed.push(name.to_string()),
            Ok(false) => missing.push(name.to_string()),
            _ => (),
        };
        let totals = totals.and_then(|v| {
            if v.len() <= 1 {
                Ok(v)
            } else {
                Err(Error::Youtube)
            }
        });
        let top = top.and_then(|vs| {
            let mut ids = HashSet::new();
            if vs.len() > 20
                || vs
                    .iter()
                    .any(|v| !valid_id(&v.video, 11) || !ids.insert(&v.video))
            {
                return Err(Error::Youtube);
            }
            Ok(vs)
        });
        let sources = sources.and_then(|rows| {
            if rows.iter().all(|r| {
                !r.source.is_empty()
                    && r.source.len() <= 36
                    && r.source
                        .bytes()
                        .all(|c| c.is_ascii_uppercase() || c == b'_' || c.is_ascii_digit())
            }) {
                Ok(rows)
            } else {
                Err(Error::Youtube)
            }
        });
        note(
            "channel",
            totals
                .as_ref()
                .map(|v| !v.is_empty())
                .map_err(|_| Error::Youtube),
        );
        note(
            "videos",
            top.as_ref()
                .map(|v| !v.is_empty())
                .map_err(|_| Error::Youtube),
        );
        note(
            "traffic",
            sources
                .as_ref()
                .map(|v| !v.is_empty())
                .map_err(|_| Error::Youtube),
        );
        let mut videos: Vec<_> = top
            .unwrap_or_default()
            .into_iter()
            .map(|rank| Video {
                video: rank.video,
                video_ref: None,
                public: false,
                metrics: rank.metrics,
                kind: "UNSPECIFIED".into(),
                untrusted_title: None,
                published_at: None,
            })
            .collect();
        let mut retention = None;
        if !videos.is_empty() {
            let ids = videos
                .iter()
                .map(|v| v.video.as_str())
                .collect::<Vec<_>>()
                .join(",");
            note(
                "classification",
                self.classify(access, &period, &ids, &mut videos).await,
            );
            let titles = self.titles(access, channel, &ids, &mut videos).await;
            note(
                "metadata",
                titles.map(|_| videos.iter().all(|v| v.untrusted_title.is_some())),
            );
            let first = videos
                .iter()
                .find(|v| v.kind == "SHORTS")
                .unwrap_or(&videos[0]);
            let points = self
                .report::<Point>(
                    access,
                    &period,
                    "elapsedVideoTimeRatio",
                    "audienceWatchRatio",
                    &[("filters", &format!("video=={}", first.video))],
                )
                .await;
            note(
                "retention",
                points
                    .as_ref()
                    .map(|v| !v.is_empty())
                    .map_err(|_| Error::Youtube),
            );
            if let Ok(points) = points
                && !points.is_empty()
            {
                retention = Some(Retention {
                    video: first.video.clone(),
                    points,
                })
            }
        }
        if failed.len() == 3 && videos.is_empty() {
            return Err(Error::Youtube);
        }
        Ok(Reports {
            requested: period,
            channel: totals.unwrap_or_default().pop(),
            videos,
            traffic: sources.unwrap_or_default(),
            retention,
            missing,
            failed,
        })
    }
}
