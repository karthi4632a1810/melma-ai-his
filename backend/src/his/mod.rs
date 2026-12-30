pub mod client;
pub mod guard;
pub mod hrms;
pub mod models;
pub mod pharmacy_billing;
pub mod service;
pub mod store_inventory;

use chrono::{Datelike, Duration, NaiveDate, Utc};
use chrono_tz::Asia::Kolkata;
use once_cell::sync::Lazy;
use regex::Regex;

static TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]*>").unwrap());
static PATID_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)patid=(\d+)").unwrap());
static ORDERID_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)Orderid=(\d+)").unwrap());
static RANGE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"([0-9]+(?:\.[0-9]+)?)\s*[-–]\s*([0-9]+(?:\.[0-9]+)?)").unwrap());
static GT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r">\s*=?\s*([0-9]+(?:\.[0-9]+)?)").unwrap());
static LT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:<\s*=?\s*|up\s*to\s*)([0-9]+(?:\.[0-9]+)?)").unwrap());
static NUM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"([<>]?=?\s*-?[0-9]+(?:\.[0-9]+)?)").unwrap());
static WHITESPACE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());

pub fn ist_today() -> NaiveDate {
    Utc::now().with_timezone(&Kolkata).date_naive()
}

pub fn ist_now_string() -> String {
    Utc::now()
        .with_timezone(&Kolkata)
        .format("%Y-%m-%d %H:%M:%S IST")
        .to_string()
}

/// Converts YYYY-MM-DD to MM/DD/YYYY for BB15SE stored procedures.
pub fn iso_to_his_mdy(iso: &str) -> Result<String, String> {
    let d = guard::parse_iso_date(iso)?;
    Ok(d.format("%m/%d/%Y").to_string())
}

/// Converts YYYY-MM-DD to DD-MM-YYYY for user-facing hospital display.
pub fn iso_to_display_dmy(iso: &str) -> String {
    NaiveDate::parse_from_str(iso, "%Y-%m-%d")
        .map(|d| d.format("%d-%m-%Y").to_string())
        .unwrap_or_else(|_| iso.to_string())
}

/// Converts YYYY-MM-DD HH:mm:ss (or ISO) to DD-MM-YYYY HH:mm.
pub fn his_dt_to_display(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 10 {
        let date_part = &s[..10];
        if NaiveDate::parse_from_str(date_part, "%Y-%m-%d").is_ok() {
            let dmy = iso_to_display_dmy(date_part);
            if s.len() >= 16 {
                return format!("{dmy} {}", &s[11..16]);
            }
            return dmy;
        }
    }
    s.to_string()
}

/// Resolves natural-language date expressions in IST.
#[allow(dead_code)]
pub fn resolve_natural_date_range(expr: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let low = expr.trim().to_ascii_lowercase();
    match low.as_str() {
        "today" => Some((today, today)),
        "yesterday" => {
            let y = today - Duration::days(1);
            Some((y, y))
        }
        "last 7 days" | "past 7 days" => Some((today - Duration::days(6), today)),
        "last 30 days" | "past 30 days" => Some((today - Duration::days(29), today)),
        "this month" => {
            let start = NaiveDate::from_ymd_opt(today.year(), today.month(), 1)?;
            Some((start, today))
        }
        "last month" | "previous month" => {
            let first_this = NaiveDate::from_ymd_opt(today.year(), today.month(), 1)?;
            let last_prev = first_this - Duration::days(1);
            let first_prev = NaiveDate::from_ymd_opt(last_prev.year(), last_prev.month(), 1)?;
            Some((first_prev, last_prev))
        }
        _ => None,
    }
}

pub fn strip_html(raw: &str) -> String {
    let stripped = TAG_RE.replace_all(raw, " ");
    let decoded = stripped
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    WHITESPACE_RE.replace_all(decoded.trim(), " ").to_string()
}

pub fn sanitize_discharge_html(raw: &str) -> String {
    ammonia::Builder::default()
        .rm_tags(&["script", "style", "iframe", "object", "embed", "form", "input"])
        .clean(raw)
        .to_string()
}

pub fn extract_pat_id(raw_html: &str) -> Option<String> {
    PATID_RE
        .captures(raw_html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

#[derive(Debug, Clone)]
pub struct OrderLinkInfo {
    pub order_id: Option<String>,
    pub is_culture: bool,
    pub report_url: Option<String>,
}

pub fn extract_order_link(base_url: &str, raw_html: &str) -> OrderLinkInfo {
    let Some(order_id) = ORDERID_RE
        .captures(raw_html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
    else {
        return OrderLinkInfo {
            order_id: None,
            is_culture: false,
            report_url: None,
        };
    };
    let is_culture = raw_html.to_ascii_lowercase().contains("labcultureresulthis");
    let page = if is_culture {
        "LabCultureResultHis.aspx"
    } else {
        "LabResultHis.aspx"
    };
    let clean_base = base_url.trim_end_matches('/');
    OrderLinkInfo {
        report_url: Some(format!("{clean_base}/Lab/{page}?action=Search&Orderid={order_id}")),
        order_id: Some(order_id),
        is_culture,
    }
}

pub fn parse_numeric_value(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() || s == "—" || s == "--" {
        return None;
    }
    let m = NUM_RE.find(s)?;
    let cleaned = m
        .as_str()
        .replace(['<', '>', '=', ' '], "");
    cleaned.parse::<f64>().ok()
}

/// Evaluates L/H/normal status strictly using the biological reference range string.
pub fn evaluate_lab_flag(value_str: &str, range_str: &str) -> Option<&'static str> {
    let num = parse_numeric_value(value_str)?;
    let r = range_str.trim();
    if r.is_empty() {
        return None;
    }
    if let Some(cap) = RANGE_RE.captures(r) {
        let min = cap.get(1)?.as_str().parse::<f64>().ok()?;
        let max = cap.get(2)?.as_str().parse::<f64>().ok()?;
        if num < min {
            return Some("low");
        }
        if num > max {
            return Some("high");
        }
        return Some("normal");
    }
    if let Some(cap) = GT_RE.captures(r) {
        let limit = cap.get(1)?.as_str().parse::<f64>().ok()?;
        return Some(if num <= limit { "low" } else { "normal" });
    }
    if let Some(cap) = LT_RE.captures(r) {
        let limit = cap.get(1)?.as_str().parse::<f64>().ok()?;
        return Some(if num > limit { "high" } else { "normal" });
    }
    None
}

pub fn extract_unit_from_range(range_str: &str) -> Option<String> {
    let s = strip_html(range_str);
    let cleaned = RANGE_RE.replace_all(&s, "");
    let cleaned = GT_RE.replace_all(&cleaned, "");
    let cleaned = LT_RE.replace_all(&cleaned, "");
    let u = cleaned.trim().trim_matches(|c| matches!(c, '(' | ')' | '-' | ':' | ',')).trim();
    if u.is_empty() || u.len() > 24 {
        None
    } else {
        Some(u.to_string())
    }
}

pub fn mask_sensitive_value(val: &str, allowed: bool) -> String {
    let clean = val.trim();
    if clean.is_empty() {
        return String::new();
    }
    if allowed {
        clean.to_string()
    } else {
        "Restricted".to_string()
    }
}

pub fn json_str(row: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(v) = row.get(*k) {
            if v.is_null() {
                continue;
            }
            if let Some(s) = v.as_str() {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            } else if let Some(n) = v.as_i64() {
                return n.to_string();
            } else if let Some(n) = v.as_f64() {
                return n.to_string();
            } else if let Some(b) = v.as_bool() {
                return b.to_string();
            }
        }
    }
    String::new()
}

pub fn json_i64(row: &serde_json::Value, keys: &[&str]) -> i64 {
    for k in keys {
        if let Some(v) = row.get(*k) {
            if let Some(n) = v.as_i64() {
                return n;
            }
            if let Some(f) = v.as_f64() {
                return f.round() as i64;
            }
            if let Some(s) = v.as_str() {
                if let Ok(n) = s.trim().parse::<i64>() {
                    return n;
                }
                if let Ok(f) = s.trim().parse::<f64>() {
                    return f.round() as i64;
                }
            }
        }
    }
    0
}

pub fn classify_lab_scope(ip_op_ot: &str) -> (&'static str, Option<String>) {
    let s = ip_op_ot.trim();
    let upper = s.to_ascii_uppercase();
    if upper == "OP" {
        ("OP", None)
    } else if upper.starts_with("IP") {
        let rest = s[2..].trim().to_string();
        let ip_no = if rest.is_empty() { None } else { Some(rest) };
        ("IP", ip_no)
    } else if upper.starts_with("OT") {
        ("OT", None)
    } else {
        ("UNKNOWN", None)
    }
}

pub fn is_zpatient_label(label: &str) -> bool {
    label.trim().eq_ignore_ascii_case("ZPATIENT")
}
