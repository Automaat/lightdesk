use crate::Error;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Post {
    pub account_id: String,
    pub media_id: String,
    pub published_at: DateTime<Utc>,
    pub observed_at: DateTime<Utc>,
    pub format: String,
    pub title: String,
    pub reach: Option<i64>,
    pub saves: Option<i64>,
    pub shares: Option<i64>,
    pub follows: Option<i64>,
    pub views: Option<i64>,
    pub likes: Option<i64>,
    pub comments: Option<i64>,
    pub avg_watch_ms: Option<i64>,
    pub skip_pct: Option<f64>,
    pub watch_ms: Option<i64>,
    pub duration_s: Option<i64>,
    pub caption_chars: Option<i64>,
    pub boosted: Option<bool>,
    pub audience: Option<String>,
    pub language: Option<String>,
    pub subject: Option<String>,
    pub hook: Option<String>,
}

pub fn parse(input: &str) -> Result<Vec<Post>, Error> {
    let s = input.trim_start_matches('\u{feff}').trim();
    let rows = if s.starts_with('[') {
        serde_json::from_str(s).map_err(|_| Error::Invalid)?
    } else {
        csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(s.as_bytes())
            .deserialize()
            .collect::<Result<Vec<Post>, _>>()
            .map_err(|_| Error::Invalid)?
    };
    validate(&rows)?;
    Ok(rows)
}

pub fn validate(rows: &[Post]) -> Result<(), Error> {
    if !(1..=2000).contains(&rows.len()) {
        return Err(Error::Invalid);
    }
    let mut keys = HashSet::new();
    let now = Utc::now() + chrono::Duration::minutes(5);
    for p in rows {
        if [&p.media_id, &p.account_id]
            .iter()
            .any(|id| id.is_empty() || id.len() > 64 || !id.bytes().all(|c| c.is_ascii_digit()))
            || p.account_id != rows[0].account_id
            || !keys.insert((&p.media_id, p.observed_at.timestamp_micros()))
            || p.observed_at > now
            || p.observed_at < p.published_at
            || p.published_at.timestamp() < 0
            || p.title.trim().is_empty()
            || p.title.chars().count() > 240
            || p.title.chars().any(char::is_control)
            || !matches!(p.format.as_str(), "image" | "reel" | "carousel" | "video")
            || p.duration_s.is_some_and(|s| !(1..=86400).contains(&s))
            || p.caption_chars.is_some_and(|n| !(0..=100_000).contains(&n))
            || [&p.language, &p.audience, &p.subject, &p.hook]
                .into_iter()
                .flatten()
                .any(|label| {
                    label.trim().is_empty()
                        || label.chars().count() > 80
                        || label.chars().any(char::is_control)
                })
            || p.skip_pct.is_some_and(|v| !(0.0..=100.0).contains(&v))
            || [
                p.reach,
                p.saves,
                p.shares,
                p.follows,
                p.watch_ms,
                p.views,
                p.likes,
                p.comments,
                p.avg_watch_ms,
            ]
            .into_iter()
            .flatten()
            .any(|v| !(0..=1_000_000_000_000).contains(&v))
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

#[derive(Serialize, schemars::JsonSchema)]
pub struct FormatStats {
    pub format: String,
    pub count: usize,
    pub measured: usize,
    pub rate: Option<f64>,
}

#[derive(Serialize)]
pub struct Report {
    pub posts: Vec<Post>,
    pub groups: Vec<FormatStats>,
    pub meta_ready: bool,
    pub sample: bool,
}

pub fn report(posts: Vec<Post>, meta_ready: bool, sample: bool) -> Report {
    let mut by_format = BTreeMap::<String, (usize, Vec<f64>)>::new();
    for p in &posts {
        let (count, values) = by_format.entry(p.format.clone()).or_default();
        *count += 1;
        if let (Some(reach), Some(saved), Some(shared)) = (p.reach, p.saves, p.shares)
            && reach > 0
        {
            values.push((saved + shared) as f64 * 1000. / reach as f64);
        }
    }
    let mut groups: Vec<_> = by_format
        .into_iter()
        .map(|(format, (count, mut values))| {
            values.sort_by(f64::total_cmp);
            let measured = values.len();
            let rate =
                (measured > 0).then(|| (values[measured / 2] + values[(measured - 1) / 2]) / 2.);
            FormatStats {
                format,
                count,
                measured,
                rate,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        b.rate
            .partial_cmp(&a.rate)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Report {
        posts,
        groups,
        meta_ready,
        sample,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_and_mixed_input() {
        let mut rows = parse(crate::EXAMPLE).unwrap();
        assert_eq!(
            parse(&serde_json::to_string(&rows).unwrap()).unwrap().len(),
            rows.len()
        );
        assert!(parse("wrong,head\n1,2").is_err());
        assert!(parse("[]").is_err());
        rows[0].shares = Some(-1);
        assert!(validate(&rows).is_err());
        rows[0].shares = None;
        rows[0].account_id = "42".into();
        assert!(validate(&rows).is_err());
        rows[0] = rows[1].clone();
        assert!(validate(&rows).is_err());
    }
    #[test]
    fn missing_metrics_are_not_zero() {
        let mut rows = parse(crate::EXAMPLE).unwrap();
        rows.truncate(4);
        for (i, r) in rows.iter_mut().enumerate() {
            r.format = "image".into();
            r.reach = Some(1000);
            r.shares = Some(i as i64 * 4);
            r.saves = Some(0);
        }
        rows[2].saves = None;
        rows[3].reach = Some(0);
        let stats = report(rows, false, false);
        assert_eq!(stats.groups[0].rate, Some(2.));
        assert_eq!(stats.groups[0].measured, 2);
    }
}
