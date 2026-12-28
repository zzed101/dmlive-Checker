//! Format the shared event name, never a particular source or ZIP.
use crate::links;

pub const DEFAULT: &str = "%date% %show%";
pub const EXAMPLES: [&str; 3] = [
    "1988-06-18 Rose Bowl, Pasadena, CA, USA",
    "2024-04-08 Lanxess-Arena, Cologne, Germany",
    "1980-10-30 Bridge House, London, England, UK",
];

pub fn render(pattern: &str, event: &str) -> Result<String, &'static str> {
    if pattern.is_empty() || pattern == DEFAULT { return Ok(event.to_owned()); }
    let date = &event[..10];
    let show = &event[11..];
    // Parse from the right so venue names may contain commas.
    let mut parts: Vec<_> = show.split(", ").collect();
    let country = if parts.len() >= 2 { parts.pop().unwrap() } else { "" };
    let region = parts.last().copied().unwrap_or("");
    let state = if parts.len() >= 3 && (matches!(country, "USA" | "Canada" | "Australia" | "UK")
        || matches!(region, "England" | "Scotland" | "Wales" | "Northern Ireland"))
        && (region.len() <= 3 || country == "UK") {
        parts.pop().unwrap()
    } else { "" };
    let city = if parts.len() >= 2 { parts.pop().unwrap() } else { "" };
    let venue = parts.join(", ");
    let mut out = String::new();
    let mut opt = None;
    let mut missing = false;
    let mut has_date = false;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' if opt.is_none() => { opt = Some(out.len()); missing = false; }
            '}' if opt.is_some() => {
                let start = opt.take().unwrap();
                if missing { out.truncate(start); }
            }
            '{' | '}' => return Err("Use matching braces around each optional part."),
            '%' => {
                let Some(end) = chars.as_str().find('%') else { return Err("Close each field with %."); };
                let key = &chars.as_str()[..end];
                chars = chars.as_str()[end+1..].chars();
                let value = match key.to_ascii_lowercase().as_str() {
                    "date" => { has_date |= opt.is_none(); date }
                    "show" => show,
                    "venue" => &venue,
                    "city" => city,
                    "state" => state,
                    "country" => country,
                    _ => return Err("Unknown field. Use the buttons to insert a field."),
                };
                if value.is_empty() { missing = true; }
                if key == key.to_ascii_uppercase() { out.push_str(&value.to_uppercase()); }
                else { out.push_str(value); }
            }
            _ => out.push(c),
        }
    }
    if opt.is_some() { return Err("Close the optional part with }."); }
    if !has_date { return Err("Include %date% outside braces to keep shows separate."); }
    if !links::file_name_ok(&out) || out.starts_with(".dmlive-") {
        return Err("Use a valid Windows folder name of at most 255 characters.");
    }
    Ok(out)
}

#[test]
fn naming_patterns() {
    let pattern = "[%date%] %CITY%{, %state%} - %venue%";
    assert_eq!(render(pattern, EXAMPLES[0]).unwrap(), "[1988-06-18] PASADENA, CA - Rose Bowl");
    assert_eq!(render(pattern, EXAMPLES[1]).unwrap(), "[2024-04-08] COLOGNE - Lanxess-Arena");
    assert_eq!(render("%CITY% [%date%]", EXAMPLES[2]).unwrap(), "LONDON [1980-10-30]");
    for bad in ["%date%/foo", "%date% %bad%", "%city%", "%date%{", "%date% %city"] {
        assert!(render(bad, EXAMPLES[0]).is_err());
    }
}
