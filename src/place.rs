use std::process::{Command, Stdio};

/// A real place for this computer, or "unknown".
/// The username, home path, and hostname are not a place.
pub fn computer_place() -> String {
    static PLACE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PLACE
        .get_or_init(|| lookup().unwrap_or_else(|| "unknown".into()))
        .clone()
}

fn lookup() -> Option<String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "8", "https://ipinfo.io/json"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_place(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_place(raw: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(raw).ok()?;
    let city = parsed["city"].as_str().unwrap_or("").trim();
    if city.is_empty() {
        return None;
    }
    let region = parsed["region"].as_str().unwrap_or("").trim();
    let country = parsed["country"].as_str().unwrap_or("").trim();
    let mut place = city.to_string();
    if !region.is_empty() && region != city {
        place.push_str(", ");
        place.push_str(region);
    }
    if !country.is_empty() {
        place.push_str(", ");
        place.push_str(country);
    }
    Some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_comes_from_the_lookup_city() {
        let place = parse_place(
            r#"{"city":"Leipzig","region":"Saxony","country":"DE","ip":"0.0.0.0"}"#,
        )
        .expect("city");
        assert_eq!(place, "Leipzig, Saxony, DE");
        assert!(parse_place(r#"{"city":""}"#).is_none());
        assert!(parse_place("not json").is_none());
    }
}
