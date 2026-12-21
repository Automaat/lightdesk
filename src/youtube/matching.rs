use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::digest::{SHA256, digest};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Serialize)]
struct Publication {
    #[serde(skip)]
    id: String,
    reference: String,
    untrusted_title: Option<String>,
    published_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    reel: bool,
}

#[derive(Serialize)]
struct Pair {
    video_ref: String,
    post_ref: String,
    source: &'static str,
    reasons: Vec<&'static str>,
}

#[derive(Default, Serialize)]
pub(super) struct Board {
    pub revision: String,
    shorts: Vec<Publication>,
    posts: Vec<Publication>,
    confirmed: Vec<Pair>,
    suggested: Vec<Pair>,
}

fn fingerprint(value: impl Serialize) -> Result<String, Error> {
    let bytes = serde_json::to_vec(&value).map_err(|_| Error::Storage)?;
    Ok(URL_SAFE_NO_PAD.encode(digest(&SHA256, &bytes)))
}

fn normalized(p: &Publication) -> Vec<String> {
    p.untrusted_title
        .as_deref()
        .unwrap_or_default()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !matches!(*s, "" | "short" | "shorts" | "reel" | "reels"))
        .map(String::from)
        .collect()
}

fn words(p: &Publication) -> Vec<String> {
    normalized(p)
        .into_iter()
        .filter(|s| {
            s.chars().count() >= 3
                && s.chars().any(char::is_alphabetic)
                && !matches!(
                    s.as_str(),
                    "instagram" | "viral" | "fyp" | "the" | "and" | "for"
                )
        })
        .collect()
}

struct Candidate<'a> {
    short: &'a Publication,
    post: usize,
    exact: bool,
    close: bool,
    distinctive: bool,
}

impl Board {
    pub fn allows_link(&self, video: &str, post: &str) -> bool {
        let Some(short) = self.shorts.iter().find(|s| s.id == video) else {
            return false;
        };
        let Some(target) = self.posts.iter().find(|p| p.id == post) else {
            return false;
        };
        !self.confirmed.iter().any(|pair| {
            pair.post_ref == target.reference && pair.video_ref != short.reference
                || pair.source == "automatic"
                    && pair.video_ref == short.reference
                    && pair.post_ref != target.reference
        })
    }

    pub fn rows(&self, section: &str, start: usize) -> impl Iterator<Item = Value> + '_ {
        let pairs = if section == "confirmed" {
            &self.confirmed
        } else {
            &self.suggested
        };
        pairs.iter().skip(start).map(|p|json!({
            "video_ref":p.video_ref, "post_ref":p.post_ref, "source":p.source, "reasons":p.reasons,
            "youtube":self.shorts.iter().find(|s|s.reference==p.video_ref),
            "instagram":self.posts.iter().find(|s|s.reference==p.post_ref)
        }))
    }

    fn match_posts(
        &mut self,
        manual: &BTreeMap<String, String>,
        rejected: &HashSet<(String, String)>,
        complete: bool,
    ) {
        let titles: Vec<_> = self.posts.iter().map(words).collect();
        let mut index: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, title) in titles.iter().enumerate() {
            if self.posts[i].reel {
                for word in title.iter().collect::<HashSet<_>>() {
                    index.entry(word).or_default().push(i);
                }
            }
        }
        let taken: HashSet<_> = manual.values().collect();
        let mut candidates = Vec::new();
        let mut counts = vec![0; self.posts.len()];
        let mut per_short = HashMap::new();
        for short in &self.shorts {
            if let Some(id) = manual.get(&short.id)
                && let Some(post) = self.posts.iter().find(|p| p.id == *id)
            {
                self.confirmed.push(Pair {
                    video_ref: short.reference.clone(),
                    post_ref: post.reference.clone(),
                    source: "manual",
                    reasons: vec!["operator"],
                });
            }
            let title = words(short);
            let mut hits = BTreeMap::new();
            for word in title.iter().collect::<HashSet<_>>() {
                for &i in index.get(word.as_str()).into_iter().flatten() {
                    *hits.entry(i).or_insert(0usize) += 1;
                }
            }
            let original = normalized(short);
            for (i, shared) in hits {
                let exact = original == normalized(&self.posts[i]);
                let post = &self.posts[i];
                let close = short
                    .published_at
                    .zip(post.published_at)
                    .is_some_and(|(a, b)| (a - b).abs() <= chrono::Duration::hours(24));
                if !exact && (shared < 2 || !close || shared * 2 < title.len().max(titles[i].len()))
                {
                    continue;
                }
                counts[i] += 1;
                *per_short.entry(&short.id).or_insert(0usize) += 1;
                candidates.push(Candidate {
                    short,
                    post: i,
                    exact,
                    close,
                    distinctive: shared >= 2
                        && title.iter().map(|s| s.chars().count()).sum::<usize>() >= 12
                        && [short, post].iter().all(|p| {
                            p.untrusted_title
                                .as_ref()
                                .is_some_and(|s| s.chars().count() < 36)
                        }),
                });
            }
        }
        // Rejections must not promote another duplicate to a confirmed match.
        for Candidate {
            short,
            post: i,
            exact,
            close,
            distinctive,
        } in candidates
        {
            let post = &self.posts[i];
            if manual.contains_key(&short.id)
                || taken.contains(&post.id)
                || rejected.contains(&(short.id.clone(), post.id.clone()))
            {
                continue;
            }
            let mut reasons = vec![if exact { "same_title" } else { "shared_words" }];
            if close {
                reasons.push("within_24h");
            }
            if !distinctive {
                reasons.push("weak_title");
            }
            let ambiguous = per_short[&short.id] > 1 || counts[i] > 1;
            if ambiguous {
                reasons.push("alternatives");
            }
            if !complete {
                reasons.push("partial_history");
            }
            let automatic = exact && close && distinctive && !ambiguous && complete;
            let pair = Pair {
                video_ref: short.reference.clone(),
                post_ref: post.reference.clone(),
                source: if automatic { "automatic" } else { "suggested" },
                reasons,
            };
            if automatic {
                self.confirmed.push(pair);
            } else {
                self.suggested.push(pair);
            }
        }
    }
}

pub(super) async fn board(tx: &Transaction<'_>) -> Result<Option<Board>, Error> {
    let Some(settings)=tx.query_opt("SELECT match_epoch,match_version,account_id,channel,
        coalesce(scanned_at>now()-interval '28 days' AND gaps=0 AND page_failures=0 AND page_token IS NULL,false)
        AND NOT EXISTS(SELECT FROM youtube_history_jobs WHERE section IN ('catalog','classification')
          AND (fetched IS NULL OR fetched<=now()-interval '28 days' OR problem IS NOT NULL)),
        CASE WHEN fetched>now()-interval '28 days' THEN report END
        FROM youtube LEFT JOIN youtube_history USING(channel) CROSS JOIN profile
        WHERE channel IS NOT NULL AND verified>now()-interval '28 days'", &[]).await? else {return Ok(None)};
    let epoch: &str = settings.get(0);
    let account: &str = settings.get(2);
    let channel: &str = settings.get(3);
    let mut result = Board::default();
    let mut ids = vec![channel, account];
    let videos = tx
        .query(
            "SELECT u.video,u.ref,c.items[1]::jsonb->>'untrusted_title',
        (c.items[1]::jsonb->>'published_at')::timestamptz
        FROM youtube_uploads u
        JOIN youtube_history_jobs c USING(channel,video)
        JOIN youtube_history_jobs k USING(channel,video)
        WHERE u.channel=$1 AND c.section='catalog' AND k.section='classification'
        AND u.seen>now()-interval '28 days' AND c.fetched>now()-interval '28 days'
        AND k.fetched>now()-interval '28 days' AND k.items[1]='SHORTS' AND c.items[1] IS NOT NULL
        ORDER BY 4 DESC NULLS LAST,u.ref",
            &[&channel],
        )
        .await?;
    let complete: bool = settings.get(4);
    for r in &videos {
        result.shorts.push(Publication {
            id: r.get(0),
            reference: r.get(1),
            untrusted_title: r.get(2),
            published_at: r.get(3),
            reel: true,
        });
    }
    // Keep the existing manual picker usable while the uploads scan catches up.
    let recent: Option<Reports> = settings
        .get::<_, Option<&str>>(5)
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| Error::Storage)?;
    let recent = recent.map(|r| r.videos).unwrap_or_default();
    let recent_ids: Vec<_> = recent.iter().map(|v| v.video.as_str()).collect();
    if !recent.is_empty() {
        let refs:HashMap<String,String>=tx.query(
            "SELECT v,coalesce(u.ref,encode(sha256(convert_to(match_epoch||':'||v,'UTF8')),'hex'))
            FROM youtube y CROSS JOIN unnest($1::text[]) v
            LEFT JOIN youtube_uploads u ON u.channel=y.channel AND u.video=v
            WHERE NOT EXISTS(SELECT FROM youtube_history_jobs j WHERE j.video=u.video
                AND j.fetched IS NOT NULL AND (
                    j.section='classification' AND j.items[1] IS DISTINCT FROM 'SHORTS'
                    OR j.section='catalog' AND j.items[1] IS NULL))", &[&recent_ids]).await?
            .iter().map(|r|(r.get(0),r.get(1))).collect();
        for v in &recent {
            if v.kind == "SHORTS"
                && v.untrusted_title.is_some()
                && let Some(reference) = refs.get(&v.video)
                && !result.shorts.iter().any(|s| s.id == v.video)
            {
                result.shorts.push(Publication {
                    reference: reference.clone(),
                    id: v.video.clone(),
                    untrusted_title: v.untrusted_title.clone(),
                    published_at: v.published_at.as_ref().and_then(|s| s.parse().ok()),
                    reel: true,
                });
            }
        }
    }
    let posts = tx
        .query(
            "SELECT * FROM (SELECT DISTINCT ON(media_id) media_id,title,published_at,format
        FROM snapshots ORDER BY media_id,observed_at DESC) p ORDER BY published_at DESC,media_id",
            &[],
        )
        .await?;
    for r in &posts {
        let id: &str = r.get(0);
        result.posts.push(Publication {
            id: id.into(),
            reference: fingerprint((epoch, account, id))?,
            untrusted_title: r.get(1),
            published_at: r.get(2),
            reel: r.get::<_, &str>(3) == "reel",
        });
    }
    let media_ids: HashSet<&str> = posts.iter().map(|r| r.get(0)).collect();
    let known = history::protected_ids(
        tx,
        result
            .shorts
            .iter()
            .chain(&result.posts)
            .filter_map(|p| p.untrusted_title.as_deref()),
    )
    .await?;
    ids.extend(known.iter().map(String::as_str));
    ids.extend(recent_ids);
    for p in result.shorts.iter_mut().chain(&mut result.posts) {
        p.untrusted_title = p
            .untrusted_title
            .as_deref()
            .filter(|s| {
                !s.split(|c: char| !c.is_ascii_digit())
                    .any(|n| media_ids.contains(n))
            })
            .filter(|s| !s.contains('/') && !s.contains('\\'))
            .and_then(|s| history::safe_label(s, &ids));
    }
    let rejected=tx.query("SELECT video,media_id FROM youtube_rejections WHERE channel=$1 AND verified>now()-interval '28 days'", &[&channel]).await?
        .iter().map(|r|(r.get(0),r.get(1))).collect();
    result.match_posts(&links(tx).await?, &rejected, complete);
    result.revision = fingerprint((epoch, settings.get::<_, i64>(1), &result))?;
    Ok(Some(result))
}

pub(crate) async fn confirmed_videos(
    tx: &Transaction<'_>,
    agent: bool,
) -> Result<HashMap<String, String>, Error> {
    if agent && tx.query_opt("SELECT FROM youtube WHERE agents AND channel IS NOT NULL AND verified>now()-interval '28 days'", &[]).await?.is_none() {
        return Ok(HashMap::new());
    }
    let Some(board) = board(tx).await? else {
        return Ok(HashMap::new());
    };
    let mut videos: HashMap<_, _> = board
        .confirmed
        .into_iter()
        .map(|p| (p.post_ref, p.video_ref))
        .collect();
    Ok(board
        .posts
        .into_iter()
        .filter_map(|post| Some((post.id, videos.remove(&post.reference)?)))
        .collect())
}

pub(super) async fn renew(tx: &Transaction<'_>, videos: &[&str]) -> Result<(), Error> {
    for table in ["youtube_links", "youtube_rejections"] {
        tx.execute(&format!("UPDATE {table} SET verified=now() WHERE video=ANY($1) AND verified>now()-interval '28 days'"), &[&videos]).await?;
    }
    Ok(())
}

pub(super) async fn save(
    tx: &Transaction<'_>,
    video: &str,
    old: Option<&str>,
    new: Option<&str>,
) -> Result<(), Error> {
    tx.batch_execute(
        "DELETE FROM youtube_links WHERE verified<=now()-interval '28 days';
        UPDATE youtube SET match_version=match_version+1",
    )
    .await?;
    if let Some(post) = old {
        tx.execute(
            "DELETE FROM youtube_links WHERE video=$1 AND media_id=$2",
            &[&video, &post],
        )
        .await?;
        tx.execute("INSERT INTO youtube_rejections(channel,video,media_id) SELECT channel,$1,$2 FROM youtube
            ON CONFLICT(video,media_id) DO UPDATE SET verified=now()", &[&video,&post]).await?;
    }
    if let Some(post) = new {
        tx.execute(
            "DELETE FROM youtube_rejections WHERE video=$1 AND media_id=$2",
            &[&video, &post],
        )
        .await?;
        if tx.execute("INSERT INTO youtube_links(channel,video,media_id)
            SELECT channel,$1,$2 FROM youtube WHERE EXISTS(SELECT FROM snapshots WHERE media_id=$2) ON CONFLICT DO NOTHING", &[&video,&post]).await? != 1 {
            return Err(Error::YoutubeLink);
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    revision: String,
    video_ref: String,
    post_ref: String,
    reject: bool,
}

pub(super) async fn decide(
    State(app): State<App>,
    Json(p): Json<Decision>,
) -> Result<Json<bool>, Error> {
    let mut db = app.connect().await?;
    let tx = db.transaction().await?;
    lock(&tx).await?;
    tx.batch_execute("SELECT FROM profile FOR UPDATE; SELECT FROM youtube FOR UPDATE; SELECT FROM youtube_history FOR UPDATE").await?;
    let b = board(&tx)
        .await?
        .filter(|b| b.revision == p.revision)
        .ok_or(Error::YoutubeLink)?;
    let video = &b
        .shorts
        .iter()
        .find(|s| s.reference == p.video_ref)
        .ok_or(Error::YoutubeLink)?
        .id;
    let post = &b
        .posts
        .iter()
        .find(|s| s.reference == p.post_ref)
        .ok_or(Error::YoutubeLink)?
        .id;
    let current = b
        .confirmed
        .iter()
        .find(|pair| pair.video_ref == p.video_ref);
    if p.reject {
        if !b
            .suggested
            .iter()
            .chain(&b.confirmed)
            .any(|pair| pair.video_ref == p.video_ref && pair.post_ref == p.post_ref)
        {
            return Err(Error::YoutubeLink);
        }
        save(&tx, video, Some(post), None).await?;
    } else {
        if b.confirmed
            .iter()
            .any(|pair| pair.post_ref == p.post_ref && pair.video_ref != p.video_ref)
        {
            return Err(Error::YoutubeLink);
        }
        let old = current
            .and_then(|pair| b.posts.iter().find(|s| s.reference == pair.post_ref))
            .map(|s| s.id.as_str());
        save(&tx, video, old, Some(post)).await?;
    }
    tx.commit().await?;
    Ok(Json(true))
}
