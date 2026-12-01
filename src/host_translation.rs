// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::Value;

pub fn read_patch(path: &Path) -> Result<HashMap<String, String>, Box<dyn Error>> {
    let content = fs::read_to_string(path).map_err(|error| {
        format!(
            "could not read translation patch {}: {error}",
            path.display()
        )
    })?;
    let content = content.strip_prefix('\u{feff}').unwrap_or(&content);
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    parse_patch(content, extension)
        .map_err(|error| format!("invalid translation patch {}: {error}", path.display()).into())
}

fn parse_patch(content: &str, extension: &str) -> Result<HashMap<String, String>, String> {
    if extension.eq_ignore_ascii_case("tsv") {
        return Ok(content
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .filter_map(|line| {
                let (source, target) = line.split_once('\t')?;
                (!source.is_empty()).then(|| (source.to_owned(), target.to_owned()))
            })
            .collect());
    }
    if extension.eq_ignore_ascii_case("jsonl") {
        let mut patch = HashMap::new();
        for (index, line) in content.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(line)
                .map_err(|error| format!("line {}: {error}", index + 1))?;
            if let Some((source, target)) = parse_entry(&value) {
                patch.insert(source, target);
            }
        }
        return Ok(patch);
    }
    match serde_json::from_str::<Value>(content).map_err(|error| error.to_string())? {
        Value::Object(entries) => Ok(entries
            .into_iter()
            .filter_map(|(source, target)| Some((source, target.as_str()?.to_owned())))
            .collect()),
        Value::Array(entries) => Ok(entries.iter().filter_map(parse_entry).collect()),
        _ => Err("expected a JSON object or array".into()),
    }
}

fn parse_entry(value: &Value) -> Option<(String, String)> {
    let source = value.get("source")?.as_str()?;
    let target = value
        .get("translation")
        .and_then(Value::as_str)
        .or_else(|| value.get("target").and_then(Value::as_str))?;
    Some((source.to_owned(), target.to_owned()))
}
