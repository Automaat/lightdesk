use super::*;
use reports::{Classification, Table, format_for, valid_id};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug)]
pub(super) enum Failure {
    Transport,
    Http,
    Quota,
    InvalidPage,
    Invalid,
}
impl Failure {
    pub fn code(self) -> &'static str {
        match self {
            Self::Transport => "transport",
            Self::Http => "http",
            Self::Quota => "quota",
            Self::InvalidPage => "page",
            Self::Invalid => "invalid",
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

async fn read<T: DeserializeOwned>(req: reqwest::RequestBuilder, token: &str) -> Result<T> {
    let response = req
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| Failure::Transport)?;
    let status = response.status();
    if !status.is_success() {
        let body = response.json::<Value>().await.unwrap_or_default();
        let reason = body["error"]["errors"][0]["reason"]
            .as_str()
            .unwrap_or_default();
        return Err(match (status.as_u16(), reason) {
            (429, _)
            | (
                _,
                "quotaExceeded"
                | "dailyLimitExceeded"
                | "rateLimitExceeded"
                | "userRateLimitExceeded",
            ) => Failure::Quota,
            (_, "invalidPageToken") => Failure::InvalidPage,
            _ => Failure::Http,
        });
    }
    response.json().await.map_err(|e| {
        if e.is_timeout() || e.is_body() {
            Failure::Transport
        } else {
            Failure::Invalid
        }
    })
}

pub(super) struct Source<'a> {
    pub google: &'a Google,
    pub token: &'a str,
    pub channel: &'a str,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Page {
    pub next_page_token: Option<String>,
    pub page_info: Option<PageInfo>,
    items: Option<Vec<PlaylistItem>>,
}
#[derive(Deserialize)]
pub(super) struct PageInfo {
    #[serde(rename = "totalResults")]
    pub total: i32,
}
#[derive(Deserialize)]
struct PlaylistItem {
    #[serde(rename = "contentDetails")]
    details: VideoId,
}
#[derive(Deserialize)]
struct VideoId {
    #[serde(rename = "videoId")]
    id: String,
}
impl Page {
    pub fn videos(&self) -> Vec<&str> {
        self.items
            .iter()
            .flatten()
            .map(|x| x.details.id.as_str())
            .collect()
    }
}

fn count(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

pub(in crate::youtube) fn safe_label(s: &str, ids: &[&str]) -> Option<String> {
    let clean = label(s);
    let lower = clean.to_ascii_lowercase();
    if ["http", "youtu", "www.", "://", "watch?", "v="]
        .iter()
        .any(|part| lower.contains(part))
        || clean
            .split_whitespace()
            .any(|word| word.contains('@') && word != "@")
        || ids.iter().any(|id| clean.contains(id))
        || clean
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .any(|token| {
                (token.len() == 11
                    && (!token.as_bytes()[0].is_ascii_alphabetic()
                        || !token.bytes().skip(1).all(|c| c.is_ascii_lowercase())))
                    || token.len() >= 20
                    || (token.len() >= 8 && token.bytes().all(|b| b.is_ascii_digit()))
            })
    {
        return None;
    }
    Some(clean)
}

fn metadata(v: &Value, ids: &[&str]) -> Value {
    let snippet = &v["snippet"];
    let stats = &v["statistics"];
    let tags: Vec<_> = snippet["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| safe_label(s.as_str()?, ids))
        .take(20)
        .collect();
    let visibility = v["status"]["privacyStatus"]
        .as_str()
        .filter(|s| matches!(*s, "private" | "public" | "unlisted"));
    let published = snippet["publishedAt"]
        .as_str()
        .and_then(|d| d.parse::<DateTime<Utc>>().ok());
    let duration = v["contentDetails"]["duration"].as_str().filter(|s| {
        s.starts_with('P')
            && s.len() <= 32
            && s.bytes()
                .all(|c| c.is_ascii_digit() || b"PDTHMS.".contains(&c))
    });
    json!({"untrusted_title":snippet["title"].as_str().and_then(|s|safe_label(s,ids)),
        "untrusted_tags":tags,"visibility":visibility,"published_at":published,"duration":duration,
        "viewCount":count(&stats["viewCount"]),"likeCount":count(&stats["likeCount"]),
        "commentCount":count(&stats["commentCount"]),"dislikeCount":count(&stats["dislikeCount"])})
}

#[derive(Default)]
pub(super) struct Data {
    pub items: Vec<String>,
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
    pub first: Option<String>,
    pub last: Option<String>,
    pub gaps: i32,
}

impl Source<'_> {
    fn api(&self, name: &str) -> reqwest::RequestBuilder {
        self.google
            .client
            .get(format!("{}/{name}", self.google.data))
    }

    pub async fn page(&self, playlist: &str, cursor: Option<&str>) -> Result<Page> {
        let mut req = self.api("playlistItems").query(&[
            ("part", "contentDetails"),
            (
                "fields",
                "nextPageToken,pageInfo/totalResults,items/contentDetails/videoId",
            ),
            ("playlistId", playlist),
            ("maxResults", "50"),
        ]);
        if let Some(token) = cursor {
            req = req.query(&[("pageToken", token)])
        }
        let page: Page = read(req, self.token).await?;
        if (page.items.is_none()
            && !page
                .page_info
                .as_ref()
                .is_some_and(|p| p.total == 0 && page.next_page_token.is_none()))
            || page.videos().len() > 50
            || page.videos().iter().any(|id| !valid_id(id, 11))
        {
            return Err(Failure::Invalid);
        }
        if page
            .next_page_token
            .as_deref()
            .is_some_and(|next| next.is_empty() || Some(next) == cursor)
        {
            return Err(Failure::InvalidPage);
        }
        Ok(page)
    }

    async fn catalog(&self, ids: &[&str]) -> Result<Vec<Data>> {
        let req=self.api("videos").query(&[
            ("id",ids.join(",").as_str()),("part","snippet,status,contentDetails,statistics"),
            ("fields","items(id,snippet(channelId,title,publishedAt,tags),contentDetails/duration,status/privacyStatus,statistics(viewCount,likeCount,commentCount,dislikeCount))")]);
        let body: Value = read(req, self.token).await?;
        let mut items = BTreeMap::new();
        for v in body["items"].as_array().ok_or(Failure::Invalid)? {
            if v["snippet"]["channelId"] == self.channel {
                let id = v["id"].as_str().ok_or(Failure::Invalid)?;
                if !ids.contains(&id) || items.insert(id, metadata(v, ids).to_string()).is_some() {
                    return Err(Failure::Invalid);
                }
            }
        }
        Ok(ids
            .iter()
            .map(|id| Data {
                items: items.remove(id).into_iter().collect(),
                ..Default::default()
            })
            .collect())
    }

    pub async fn report(
        &self,
        section: &str,
        ids: &[&str],
        year: Option<i32>,
    ) -> Result<Vec<Data>> {
        if section == "catalog" {
            return self.catalog(ids).await;
        }
        let full = format!(
            "{},likes,comments,shares,dislikes,videosAddedToPlaylists,videosRemovedFromPlaylists",
            reports::METRICS
        );
        let short = "views,estimatedMinutesWatched";
        let (dimension, metrics) = match section {
            "days" => ("day", full.as_str()),
            "months" => ("month", full.as_str()),
            "channel" => ("", full.as_str()),
            "videos" => ("video", full.as_str()),
            "classification" => ("video,creatorContentType", "views"),
            "traffic" => ("insightTrafficSourceType", short),
            "devices" => ("deviceType", short),
            "countries" => ("country", full.as_str()),
            "operating_systems" => ("operatingSystem", short),
            "subscribed_status" => ("subscribedStatus", short),
            "retention" => ("elapsedVideoTimeRatio", "audienceWatchRatio"),
            _ => return Err(Failure::Invalid),
        };
        let (mut start, mut end) = (self.start, self.end);
        if let Some(y) = year {
            start = start.max(NaiveDate::from_ymd_opt(y, 1, 1).ok_or(Failure::Invalid)?);
            end = end.min(NaiveDate::from_ymd_opt(y, 12, 31).ok_or(Failure::Invalid)?);
        }
        if section == "months" {
            start = start.with_day(1).unwrap();
            end = end.with_day(1).unwrap();
        }
        if section == "classification" {
            start = start.max(NaiveDate::from_ymd_opt(2019, 1, 1).unwrap());
        }
        let mut req = self
            .google
            .client
            .get(&self.google.analytics)
            .timeout(Duration::from_secs(60))
            .query(&[
                ("ids", "channel==MINE"),
                ("metrics", metrics),
                ("startDate", &start.to_string()),
                ("endDate", &end.to_string()),
            ]);
        if !dimension.is_empty() {
            req = req.query(&[("dimensions", dimension)])
        }
        if !ids.is_empty() {
            req = req.query(&[("filters", format!("video=={}", ids.join(",")))])
        }
        let table: Table = read(req, self.token).await?;
        let data = |items: Vec<String>| Data {
            items,
            start: Some(start),
            end: Some(end),
            ..Default::default()
        };
        if section == "classification" {
            let rows: Vec<Classification> = table
                .parse(dimension, metrics)
                .map_err(|_| Failure::Invalid)?;
            return Ok(ids
                .iter()
                .map(|id| {
                    data(
                        format_for(&rows, id)
                            .map(String::from)
                            .into_iter()
                            .collect(),
                    )
                })
                .collect());
        }
        let mut rows: Vec<Value> = table
            .parse(dimension, metrics)
            .map_err(|_| Failure::Invalid)?;
        let mut keys = HashSet::new();
        for row in &rows {
            if metrics
                .split(',')
                .any(|key| !row[key].is_null() && !row[key].is_number())
                || !keys.insert(row[dimension].to_string())
            {
                return Err(Failure::Invalid);
            }
            match dimension {
                "day" | "month" => {
                    let value = row[dimension].as_str().ok_or(Failure::Invalid)?;
                    let date = if dimension == "month" {
                        format!("{value}-01")
                    } else {
                        value.to_string()
                    };
                    let day = date.parse::<NaiveDate>().map_err(|_| Failure::Invalid)?;
                    if day < start || day > end || day.to_string() != date {
                        return Err(Failure::Invalid);
                    }
                }
                "elapsedVideoTimeRatio"
                    if row[dimension]
                        .as_f64()
                        .is_some_and(|v| (0.0..=1.0).contains(&v)) => {}
                "video" if row["video"].as_str().is_some_and(|id| ids.contains(&id)) => (),
                "" => (),
                "country"
                | "deviceType"
                | "operatingSystem"
                | "subscribedStatus"
                | "insightTrafficSourceType"
                    if row[dimension].as_str().is_some_and(|s| {
                        !s.is_empty()
                            && s.len() <= 48
                            && s.bytes()
                                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    }) => {}
                _ => return Err(Failure::Invalid),
            }
        }
        if dimension == "video" {
            return Ok(ids
                .iter()
                .map(|id| {
                    data(
                        rows.iter_mut()
                            .find(|r| r["video"] == *id)
                            .map(|row| {
                                row.as_object_mut().unwrap().remove("video");
                                row.to_string()
                            })
                            .into_iter()
                            .collect(),
                    )
                })
                .collect());
        }
        if dimension == "elapsedVideoTimeRatio" {
            rows.sort_by(|a, b| {
                a[dimension]
                    .as_f64()
                    .partial_cmp(&b[dimension].as_f64())
                    .unwrap()
            });
        } else {
            rows.sort_by_key(|r| r[dimension].to_string())
        }
        let mut output = data(rows.iter().map(Value::to_string).collect());
        if year.is_some() {
            output.first = rows
                .first()
                .and_then(|r| r[dimension].as_str().map(String::from));
            output.last = rows
                .last()
                .and_then(|r| r[dimension].as_str().map(String::from));
            let expected = if dimension == "month" {
                i64::from(end.month() - start.month() + 1)
            } else {
                (end - start).num_days() + 1
            };
            output.gaps = expected as i32 - rows.len() as i32;
        }
        Ok(vec![output])
    }
}
