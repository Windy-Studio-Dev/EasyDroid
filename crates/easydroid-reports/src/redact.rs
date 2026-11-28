// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Best-effort redaction of personal and device-identifying values.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::model::{RedactionKind, RedactionKind::*};

static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"\b[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+@[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)+\b"#,
    )
    .expect("email regex")
});
static WINDOWS_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b([A-Za-z]:[\\/]+Users[\\/]+)([^\\/\s"'<>]+)"#).expect("windows path regex")
});
static HOME_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(^|[\s(\[:])(/(?:home|Users)/)([^/\s"'<>]+)"#).expect("home path regex")
});
static SERIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(\b(?:ro\.serialno|serial(?:\s*(?:no|number))?)\b\s*[:=]\s*["']?)([A-Z0-9]{10,20})\b"#)
        .expect("serial regex")
});
static IPV4: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").expect("ipv4 regex"));
static JWT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\b")
        .expect("jwt regex")
});
static PHONE_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(phone|telephone|tel|mobile|msisdn)\b\s*[:=]\s*(\+?[0-9][0-9()\s.\-]{6,24}[0-9])",
    )
    .expect("phone label regex")
});
static PHONE_INTL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\+\d{1,3}(?:[\s.-]*\(\d{1,4}\))?(?:[\s.-]*\d{2,4}){2,4}")
        .expect("international phone regex")
});
static PHONE_NATIONAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\(\d{3}\)\s*\d{3}[-. ]\d{4}|\d{3}[-. ]\d{3}[-. ]\d{4})")
        .expect("national phone regex")
});

fn sub(
    text: &str,
    regex: &Regex,
    replacement: impl Fn(&regex::Captures<'_>) -> String,
    kind: RedactionKind,
    counts: &mut BTreeMap<RedactionKind, usize>,
) -> String {
    let mut replaced = 0usize;
    let result = regex.replace_all(text, |caps: &regex::Captures<'_>| {
        replaced += 1;
        replacement(caps)
    });
    if replaced > 0 {
        *counts.entry(kind).or_insert(0) += replaced;
    }
    result.into_owned()
}

fn valid_ipv4(value: &str) -> bool {
    value
        .split('.')
        .all(|part| part.parse::<u16>().is_ok_and(|number| number <= 255))
}

fn valid_phone(value: &str) -> bool {
    let digits = value.chars().filter(char::is_ascii_digit).count();
    (7..=15).contains(&digits)
}

fn sub_ipv4(text: &str, counts: &mut BTreeMap<RedactionKind, usize>) -> String {
    let mut replaced = 0usize;
    let result = IPV4.replace_all(text, |caps: &regex::Captures<'_>| {
        let matched = caps[0].to_string();
        if valid_ipv4(&matched) {
            replaced += 1;
            "[redacted-ip]".to_string()
        } else {
            matched
        }
    });
    if replaced > 0 {
        *counts.entry(Ipv4).or_insert(0) += replaced;
    }
    result.into_owned()
}

pub(crate) fn redact_text(text: &str, counts: &mut BTreeMap<RedactionKind, usize>) -> String {
    let mut value = sub(
        text,
        &EMAIL,
        |_| "[redacted-email]".to_string(),
        Email,
        counts,
    );
    value = sub(
        &value,
        &WINDOWS_PATH,
        |caps| format!("{}<redacted-user>", &caps[1]),
        WindowsPath,
        counts,
    );
    value = sub(
        &value,
        &HOME_PATH,
        |caps| format!("{}{}<redacted-user>", &caps[1], &caps[2]),
        HomePath,
        counts,
    );
    value = sub(
        &value,
        &SERIAL,
        |caps| format!("{}[redacted-serial]", &caps[1]),
        AndroidSerial,
        counts,
    );
    value = sub_ipv4(&value, counts);
    value = sub(&value, &JWT, |_| "[redacted-jwt]".to_string(), Jwt, counts);
    value = sub(
        &value,
        &PHONE_LABEL,
        |caps| format!("{}: [redacted-phone]", &caps[1]),
        Phone,
        counts,
    );
    for regex in [&PHONE_INTL, &PHONE_NATIONAL] {
        value = sub(
            &value,
            regex,
            |caps| {
                let matched = caps[0].to_string();
                if valid_phone(&matched) {
                    "[redacted-phone]".to_string()
                } else {
                    matched
                }
            },
            Phone,
            counts,
        );
    }
    value
}

fn walk(value: &mut Value, counts: &mut BTreeMap<RedactionKind, usize>) {
    match value {
        Value::String(text) => {
            if !text.is_empty() {
                *text = redact_text(text, counts);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, counts);
            }
        }
        Value::Object(object) => {
            for item in object.values_mut() {
                walk(item, counts);
            }
        }
        _ => {}
    }
}

/// Redact every string in a JSON-like document and return the total number of
/// replacements plus the kinds that were actually found, in stable order.
pub(crate) fn redact_json(value: &mut Value) -> (usize, Vec<RedactionKind>) {
    let mut counts: BTreeMap<RedactionKind, usize> = BTreeMap::new();
    walk(value, &mut counts);
    let total = counts.values().sum();
    let kinds = RedactionKind::ORDER
        .iter()
        .copied()
        .filter(|kind| counts.get(kind).copied().unwrap_or(0) > 0)
        .collect();
    (total, kinds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redact(input: &str) -> (String, BTreeMap<RedactionKind, usize>) {
        let mut counts = BTreeMap::new();
        let output = redact_text(input, &mut counts);
        (output, counts)
    }

    #[test]
    fn redacts_email() {
        let (text, counts) = redact("contact demo@example.com now");
        assert_eq!(text, "contact [redacted-email] now");
        assert_eq!(counts[&Email], 1);
    }

    #[test]
    fn redacts_windows_and_home_paths() {
        let (text, counts) = redact(r"Workspace: C:\Users\demo\Desktop\app.log");
        assert!(text.contains(r"C:\Users\<redacted-user>\Desktop"));
        assert_eq!(counts[&WindowsPath], 1);

        let (text, counts) = redact("at /home/demo/app");
        assert!(text.contains("/home/<redacted-user>/app"));
        assert_eq!(counts[&HomePath], 1);
    }

    #[test]
    fn redacts_serial_and_ipv4_with_trailing_period() {
        let (text, counts) = redact("ro.serialno=R58M12345ABC on 192.0.2.10.");
        assert!(text.contains("[redacted-serial]"));
        assert!(text.contains("[redacted-ip]."));
        assert_eq!(counts[&AndroidSerial], 1);
        assert_eq!(counts[&Ipv4], 1);
    }

    #[test]
    fn leaves_invalid_ipv4_alone() {
        let (text, counts) = redact("version 999.999.999.999");
        assert_eq!(text, "version 999.999.999.999");
        assert!(!counts.contains_key(&Ipv4));
    }

    #[test]
    fn redacts_jwt_and_phone() {
        let token =
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJkZW1vIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        let (text, _) = redact(token);
        assert_eq!(text, "[redacted-jwt]");

        let (text, _) = redact("phone: +1 (555) 123-4567");
        assert!(text.contains("[redacted-phone]"));
        assert!(!text.contains("555"));
    }

    #[test]
    fn redacts_nested_json_values_only() {
        let mut value = serde_json::json!({
            "email": "demo@example.com",
            "nested": ["C:\\Users\\demo\\app", "plain"],
            "count": 3
        });
        let (total, kinds) = redact_json(&mut value);
        assert_eq!(value["email"], "[redacted-email]");
        assert_eq!(value["nested"][1], "plain");
        assert!(value["nested"][0]
            .as_str()
            .unwrap()
            .contains("<redacted-user>"));
        assert_eq!(value["count"], 3);
        assert_eq!(total, 2);
        assert_eq!(kinds, vec![Email, WindowsPath]);
    }
}
