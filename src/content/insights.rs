use crate::{Post, audit::median};
use chrono::Datelike;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn rate(p: &Post) -> Option<f64> {
    Some((p.saves? + p.shares?) as f64 * 1000. / p.reach.filter(|v| *v > 0)? as f64)
}

fn stats(posts: &[&Post]) -> Value {
    let reach: Vec<_> = posts
        .iter()
        .filter_map(|p| p.reach.map(|n| n as f64))
        .collect();
    let rates: Vec<_> = posts.iter().filter_map(|p| rate(p)).collect();
    let skips: Vec<_> = posts.iter().filter_map(|p| p.skip_pct).collect();
    let best = posts
        .iter()
        .filter(|p| p.reach.is_some())
        .max_by_key(|p| p.reach)
        .map(|p| &p.media_id);
    json!({"count":posts.len(),"reach_n":reach.len(),"reach":median(reach),
        "rate_n":rates.len(),"rate":median(rates),"skip_n":skips.len(),"skip":median(skips),"example":best})
}

pub(super) fn analyze(posts: &[Post], topics: &BTreeMap<String, String>) -> Value {
    let year = posts.iter().map(|p| p.published_at.year()).max();
    let mut groups = BTreeMap::<(&str, &str, &str), Vec<&Post>>::new();
    let mut unknown = 0;
    let mut excluded = 0;
    for p in posts.iter().filter(|p| Some(p.published_at.year()) == year) {
        if p.boosted == Some(true) {
            excluded += 1;
            continue;
        }
        unknown += usize::from(p.boosted.is_none());
        let kind = p.format.as_str();
        groups.entry(("format", kind, kind)).or_default().push(p);
        if let Some(topic) = topics.get(&p.media_id).or(p.subject.as_ref()) {
            groups.entry(("topic", kind, topic)).or_default().push(p);
        }
        if let Some(hook) = p.hook.as_deref() {
            groups.entry(("hook", kind, hook)).or_default().push(p);
        }
        if kind == "reel"
            && let Some(skip) = p.skip_pct
        {
            let band = if skip < 50. { "< 50%" } else { "≥ 50%" };
            groups.entry(("skip", kind, band)).or_default().push(p);
        }
    }
    let rows:Vec<_>=groups.into_iter().map(|((dimension,kind,label),posts)|{
        json!({"dimension":dimension,"kind":kind,"label":label,"stats":stats(&posts)})
    }).collect();
    json!({"year":year,"unknown":unknown,"excluded":excluded,"groups":rows})
}
