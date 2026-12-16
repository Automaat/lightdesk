use super::{Error, Meta, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Breakdown {
    /// Sum over all reported locations, not the full follower count.
    pub reported: i64,
    pub top: Vec<Location>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Location {
    pub untrusted_location: String,
    pub followers: i64,
}

fn parse(data: &Value, dimension: &str) -> Option<Breakdown> {
    let metric = data["data"]
        .as_array()?
        .iter()
        .find(|row| row["name"] == "follower_demographics")?;
    let group = metric["total_value"]["breakdowns"]
        .as_array()?
        .iter()
        .find(|g| g["dimension_keys"] == serde_json::json!([dimension]))?;
    let mut top = Vec::new();
    let mut reported = 0_i64;
    for row in group["results"].as_array()? {
        let name = row["dimension_values"][0].as_str()?.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return None;
        }
        let followers = row["value"].as_i64().filter(|n| *n >= 0)?;
        reported = reported.checked_add(followers)?;
        top.push(Location {
            untrusted_location: name.chars().take(100).collect(),
            followers,
        });
    }
    top.sort_by_key(|r| std::cmp::Reverse(r.followers));
    top.truncate(5);
    (!top.is_empty()).then_some(Breakdown { reported, top })
}

impl Meta {
    pub async fn demographic(&self, dimension: &str) -> Result<Option<String>, Error> {
        let result = self
            .get(
                &self.account,
                "insights",
                &[
                    ("metric", "follower_demographics"),
                    ("period", "lifetime"),
                    ("timeframe", "this_month"),
                    ("metric_type", "total_value"),
                    ("breakdown", dimension),
                ],
            )
            .await;
        match result {
            Ok(data) => Ok(parse(&data, dimension).and_then(|v| serde_json::to_string(&v).ok())),
            Err(Error::Meta) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn totals_include_locations_beyond_the_top_five() {
        let rows: Vec<_> = (1..=6)
            .map(|i| json!({"dimension_values":[format!("Place {i}")],"value":i}))
            .collect();
        let data = json!({"data":[{"name":"follower_demographics","total_value":{"breakdowns":[{"dimension_keys":["city"],"results":rows}]}}]});
        let cities = parse(&data, "city").unwrap();
        assert_eq!(cities.reported, 21);
        assert_eq!(cities.top.len(), 5);
        assert_eq!(cities.top[0].followers, 6);
        assert!(parse(&data, "country").is_none());
        assert!(parse(&json!({"data":[]}), "city").is_none());
    }
}
