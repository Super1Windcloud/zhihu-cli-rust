use std::io::{self, Write as _};
use std::sync::LazyLock;

use anyhow::{Result, ensure};
use comfy_table::{ContentArrangement, Table, presets::UTF8_FULL_CONDENSED};
use regex::Regex;
use serde_json::Value;

pub(crate) fn error(message: &str) {
    println!("  ✗ {message}");
}

pub(crate) fn info(message: &str) {
    println!("  › {message}");
}

pub(crate) fn warning(message: &str) {
    println!("  ! {message}");
}

pub(crate) fn success(message: &str) {
    println!("  ✓ {message}");
}

pub(crate) fn hint(message: &str) {
    println!("  hint: {message}");
}

pub(crate) fn json(value: &Value) -> Result<()> {
    let mut output = io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, value)?;
    writeln!(output)?;
    Ok(())
}

pub(crate) fn table(title: &str, headers: &[&str], rows: &[Vec<String>]) {
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL_CONDENSED)
        .set_content_arrangement(ContentArrangement::Dynamic);
    if !headers.is_empty() {
        table.set_header(headers.iter().copied());
    }
    for row in rows {
        table.add_row(row.iter().map(String::as_str));
    }
    println!("\n{title}\n{table}\n");
}

pub(crate) fn strip_html(value: &str) -> String {
    static TAGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<[^>]+>").expect("hard-coded HTML tag pattern is valid"));
    let clean = TAGS.replace_all(value, "");
    html_escape::decode_html_entities(&clean).trim().to_owned()
}

pub(crate) fn format_count(value: &Value) -> String {
    let number = match value {
        Value::Number(number) => number.as_i128(),
        Value::String(string) => string.trim().parse::<i128>().ok(),
        Value::Null => return "0".to_owned(),
        _ => None,
    };
    match number {
        Some(count) if count >= 100_000_000 => format!("{:.1}亿", count as f64 / 100_000_000.0),
        Some(count) if count >= 10_000 => format!("{:.1}万", count as f64 / 10_000.0),
        Some(count) => count.to_string(),
        None => scalar(value),
    }
}

pub(crate) fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn object(value: Value) -> Result<Value> {
    require_object(&value)?;
    Ok(value)
}

pub(crate) fn require_object(value: &Value) -> Result<()> {
    ensure!(
        value.is_object(),
        "'{}' object has no attribute 'get'",
        type_name(value)
    );
    Ok(())
}

pub(crate) fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_none_or(|number| number != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

pub(crate) fn python_text(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        other => scalar(other),
    }
}

pub(crate) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub(crate) fn scalar(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub(crate) fn stats(pairs: &[(&str, &Value)]) -> String {
    pairs
        .iter()
        .map(|(label, value)| format!("▸ {} {label}", format_count(value)))
        .collect::<Vec<_>>()
        .join("  ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{format_count, strip_html};

    #[test]
    fn formats_counts_at_original_thresholds() {
        assert_eq!(format_count(&json!(9999)), "9999");
        assert_eq!(format_count(&json!("12345")), "1.2万");
        assert_eq!(format_count(&json!(100_000_000)), "1.0亿");
        assert_eq!(format_count(&json!("未知")), "未知");
    }

    #[test]
    fn strips_tags_and_decodes_entities() {
        assert_eq!(strip_html(" <p>知道 &amp; &#x1F600;</p> "), "知道 & 😀");
    }
}
