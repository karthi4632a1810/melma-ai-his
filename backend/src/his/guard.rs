use chrono::NaiveDate;
use once_cell::sync::Lazy;
use regex::Regex;

use crate::error::{AppError, AppResult};

static DATE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap());
static INT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{1,12}$").unwrap());
#[allow(dead_code)]
static TIME_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{2}:\d{2}$").unwrap());
static IP_NO_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?i)(IP)?\d{3,15}$").unwrap());
static CSV_INT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{1,4}(,\d{1,4})*$").unwrap());

static FORBIDDEN_SQL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)\b(INSERT|UPDATE|DELETE|DROP|ALTER|TRUNCATE|CREATE|MERGE|GRANT|REVOKE|DENY|BACKUP|RESTORE|SHUTDOWN|DBCC|OPENROWSET|OPENDATASOURCE|BULK|XP_CMDSHELL|SP_OACREATE|SP_CONFIGURE|WAITFOR)\b",
    )
    .unwrap()
});

static FORBIDDEN_ENDPOINT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(fnsave|fnUpdate|fnDelete|wsLabServices\.asmx/(insert|Uploadfile|Attachfile)|fnDel|fnDeletePressore|Delete_LogUser)")
        .unwrap()
});

static LEADING_USE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)^\s*USE\s+(kmch_frontoffice|kmch_lab|kmch_pharmacy|kmch_billing|kmch_radiology|kmch_hr)\s*;?\s+").unwrap()
});

/// Strictly validates that any outgoing QueryBuilder SQL is a single read-only statement.
pub fn assert_readonly_sql(sql: &str) -> AppResult<()> {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Empty query rejected.".into()));
    }
    if trimmed.contains("--") || trimmed.contains("/*") || trimmed.contains("*/") || trimmed.contains('\0') {
        return Err(AppError::Forbidden("SQL comments and null bytes are not permitted.".into()));
    }
    if FORBIDDEN_SQL_RE.is_match(trimmed) {
        return Err(AppError::Forbidden(
            "Write or administrative SQL keywords are strictly blocked.".into(),
        ));
    }

    // Strip at most ONE leading allowlisted `USE <db>[;]` prefix.
    let body = if let Some(m) = LEADING_USE_RE.find(trimmed) {
        trimmed[m.end()..].trim()
    } else if trimmed.len() >= 4 && trimmed[..4].eq_ignore_ascii_case("USE ") {
        return Err(AppError::Forbidden("Database is not on the read-only allowlist.".into()));
    } else {
        trimmed
    };

    // Reject any remaining semicolon to block stacked multi-statement injection.
    if body.contains(';') {
        return Err(AppError::Forbidden("Stacked multi-statement SQL is strictly blocked.".into()));
    }

    let upper = body.to_ascii_uppercase();
    let allowed_exec = [
        "EXEC FO_RPT_OPPATDETAILSPRINT_QB",
        "EXEC FO_RPT_IPPATDETAILSPRINT_QB",
        "EXEC CENSUSRPT_KMCTC_NEW",
        "EXEC LABTESTRESULTHISTORYQB",
        "EXEC WARD_GETSUMMARYINFO",
        "EXEC ASTIL_REVENUEREPORT_QB_NEW",
    ];
    if upper.starts_with("EXEC ") || upper.starts_with("EXECUTE ") {
        let normalized = upper.replacen("EXECUTE ", "EXEC ", 1);
        let ok = allowed_exec.iter().any(|p| normalized.starts_with(p));
        if !ok {
            return Err(AppError::Forbidden(
                "Only allowlisted read-only HIS stored procedures may be executed.".into(),
            ));
        }
    } else if upper.contains(" EXEC ") || upper.contains(" EXECUTE ") {
        return Err(AppError::Forbidden("Inline stored procedure execution is blocked.".into()));
    } else if !(upper.starts_with("SELECT ") || upper.starts_with("WITH ")) {
        return Err(AppError::Forbidden(
            "Only SELECT/WITH queries or allowlisted read-only stored procedures are permitted.".into(),
        ));
    }
    Ok(())
}

pub fn assert_readonly_endpoint(url: &str) -> AppResult<()> {
    if FORBIDDEN_ENDPOINT_RE.is_match(url) {
        return Err(AppError::Forbidden("Blocked write HIS endpoint.".into()));
    }
    Ok(())
}

pub fn parse_iso_date(raw: &str) -> Result<NaiveDate, String> {
    let s = raw.trim();
    if !DATE_RE.is_match(s) {
        return Err("Date must be in YYYY-MM-DD format.".into());
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|_| "Invalid calendar date.".into())
}

pub fn assert_iso_date(raw: &str) -> AppResult<NaiveDate> {
    parse_iso_date(raw).map_err(AppError::Validation)
}

#[allow(dead_code)]
pub fn assert_time_hm(raw: &str) -> AppResult<String> {
    let s = raw.trim();
    if !TIME_RE.is_match(s) {
        return Err(AppError::Validation("Time must be HH:mm.".into()));
    }
    Ok(s.to_string())
}

pub fn assert_int_str(raw: &str, field: &str) -> AppResult<String> {
    let s = raw.trim();
    if !INT_RE.is_match(s) {
        return Err(AppError::Validation(format!("Invalid numeric identifier for {field}.")));
    }
    Ok(s.to_string())
}

pub fn assert_csv_ints(raw: &str, field: &str) -> AppResult<String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    if !CSV_INT_RE.is_match(s) {
        return Err(AppError::Validation(format!("Invalid ID list for {field}.")));
    }
    Ok(s.to_string())
}

pub fn sanitize_sql_text(raw: &str, max_len: usize) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '\'' | '"' | ';' | '\0' | '\r' | '\n' | '\\' | '%'))
        .take(max_len)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn sanitize_ip_no(raw: &str) -> AppResult<String> {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase();
    if !IP_NO_RE.is_match(&clean) {
        return Err(AppError::Validation("Invalid IP number format.".into()));
    }
    Ok(clean)
}

pub fn looks_like_ip_no(raw: &str) -> bool {
    let clean: String = raw.trim().replace(' ', "").to_ascii_uppercase();
    clean.starts_with("IP") && clean.len() >= 5 && clean[2..].chars().all(|c| c.is_ascii_digit())
}

pub fn looks_like_digits(raw: &str) -> bool {
    let clean = raw.trim();
    clean.len() >= 4 && clean.len() <= 14 && clean.chars().all(|c| c.is_ascii_digit())
}

pub fn clamp_date_range(from: NaiveDate, to: NaiveDate, max_days: i64) -> AppResult<(NaiveDate, NaiveDate)> {
    if to < from {
        return Err(AppError::Validation("End date must be on or after start date.".into()));
    }
    let span = (to - from).num_days();
    if span > max_days {
        return Err(AppError::Validation(format!(
            "Date range cannot exceed {max_days} days to protect hospital HIS performance."
        )));
    }
    Ok((from, to))
}
