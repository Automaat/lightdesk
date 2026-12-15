use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;

const LIMIT: usize = 256 * 1024;

#[derive(Deserialize)]
struct Metrics {
    total_posts: u64,
    total_likes: u64,
    total_comments: u64,
}

#[derive(Deserialize)]
struct Idea {
    title: String,
    description: String,
    content_type: String,
}

fn text(s: &str) -> Result<&str> {
    ensure!(
        !s.trim().is_empty()
            && s.chars().count() <= 2200
            && !s.chars().any(|c| c.is_control() && c != '\n'),
        "invalid draft"
    );
    Ok(s)
}

fn preview(input: &[u8]) -> Result<Value> {
    ensure!(input.len() <= LIMIT, "file too large");
    let mut value: Value = serde_json::from_slice(input)?;
    let fields = value
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("object required"))?;
    let data = if let Some(raw) = fields.remove("metrics") {
        ensure!(
            fields.keys().all(|k| matches!(
                k.as_str(),
                "summary" | "insights" | "recommendations" | "raw_response"
            )),
            "unexpected report"
        );
        let m: Metrics = serde_json::from_value(raw)?;
        json!({"historical_totals":{"posts":m.total_posts,"likes":m.total_likes,"comments":m.total_comments}})
    } else if let Some(raw) = fields.remove("captions") {
        ensure!(
            fields
                .keys()
                .all(|k| matches!(k.as_str(), "hashtags" | "raw_response")),
            "unexpected captions"
        );
        let captions: Vec<String> = serde_json::from_value(raw)?;
        ensure!((1..=20).contains(&captions.len()), "invalid count");
        for s in &captions {
            text(s)?;
        }
        json!({"untrusted_captions":captions})
    } else if let Some(raw) = fields.remove("ideas") {
        ensure!(
            fields
                .keys()
                .all(|k| matches!(k.as_str(), "generated_at" | "context")),
            "unexpected ideas"
        );
        let ideas: Vec<Idea> = serde_json::from_value(raw)?;
        ensure!((1..=20).contains(&ideas.len()), "invalid count");
        let mut drafts = vec![];
        for idea in ideas {
            ensure!(
                matches!(idea.content_type.as_str(), "image" | "carousel" | "reel"),
                "invalid format"
            );
            drafts.push(json!({"title":text(&idea.title)?,"description":text(&idea.description)?,"format":idea.content_type}));
        }
        json!({"untrusted_ideas":drafts})
    } else {
        anyhow::bail!("unsupported export")
    };
    Ok(json!({"preview_only":true,"data":data}))
}

pub fn run() -> Result<()> {
    let mut input = Vec::new();
    std::io::stdin()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut input)?;
    let value = preview(&input).map_err(|_| {
        anyhow::anyhow!("Expected one legacy report, caption set or idea list up to 256 KiB")
    })?;
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_are_inert() {
        let report = preview(include_bytes!("../examples/legacy/report.json")).unwrap();
        assert_eq!(
            report,
            json!({"preview_only":true,"data":{"historical_totals":{"posts":4,"likes":36,"comments":5}}})
        );
        let captions = preview(include_bytes!("../examples/legacy/captions.json")).unwrap();
        assert_eq!(
            captions["data"]["untrusted_captions"][0],
            "First light at the harbour"
        );
        assert!(!captions.to_string().contains("discard"));
        let ideas = preview(include_bytes!("../examples/legacy/ideas.json")).unwrap();
        assert_eq!(ideas["data"]["untrusted_ideas"][0]["format"], "carousel");
        assert!(!ideas.to_string().contains("style_profile"));
        for bad in [
            r#"{"posts":[{"scheduled_time":"tomorrow"}]}"#,
            r#"{"captions":["x"],"send":true}"#,
            r#"{"dms":[]}"#,
            r#"{"captions":["x"],"ideas":[]}"#,
        ] {
            assert!(preview(bad.as_bytes()).is_err());
        }
        assert!(preview(&vec![b' '; LIMIT + 1]).is_err());
    }
}
