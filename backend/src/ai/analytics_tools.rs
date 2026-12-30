use serde_json::{json, Value};

use crate::{his::ist_now_string, AppState};

/// Computes real descriptive statistics over a numeric JSON array.
pub fn compute_data_statistics(values: &[f64]) -> Value {
    if values.is_empty() {
        return json!({ "count": 0, "note": "No numeric values provided." });
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len() as f64;
    let sum: f64 = sorted.iter().sum();
    let mean = sum / n;
    let variance = sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    let std_dev = variance.sqrt();
    let median = if sorted.len() % 2 == 0 {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0
    } else {
        sorted[sorted.len() / 2]
    };
    json!({
        "count": sorted.len(),
        "sum": (sum * 1000.0).round() / 1000.0,
        "mean": (mean * 1000.0).round() / 1000.0,
        "median": (median * 1000.0).round() / 1000.0,
        "min": sorted[0],
        "max": sorted[sorted.len() - 1],
        "std_dev": (std_dev * 1000.0).round() / 1000.0
    })
}

pub fn compute_correlation(x: &[f64], y: &[f64]) -> Value {
    let n = x.len().min(y.len());
    if n < 2 {
        return json!({ "error": "At least 2 paired numeric points are required." });
    }
    let mx = x[..n].iter().sum::<f64>() / n as f64;
    let my = y[..n].iter().sum::<f64>() / n as f64;
    let num: f64 = (0..n).map(|i| (x[i] - mx) * (y[i] - my)).sum();
    let den_x: f64 = (0..n).map(|i| (x[i] - mx).powi(2)).sum::<f64>().sqrt();
    let den_y: f64 = (0..n).map(|i| (y[i] - my).powi(2)).sum::<f64>().sqrt();
    let r = if den_x == 0.0 || den_y == 0.0 { 0.0 } else { num / (den_x * den_y) };
    json!({ "pairs": n, "pearson_r": (r * 10000.0).round() / 10000.0 })
}

pub fn compute_linear_forecast(values: &[f64], periods: usize) -> Value {
    if values.len() < 2 {
        return json!({ "error": "At least 2 sequential values are required." });
    }
    let n = values.len() as f64;
    let mx = (n - 1.0) / 2.0;
    let my = values.iter().sum::<f64>() / n;
    let num: f64 = values.iter().enumerate().map(|(i, y)| (i as f64 - mx) * (y - my)).sum();
    let den: f64 = (0..values.len()).map(|i| (i as f64 - mx).powi(2)).sum();
    let slope = if den == 0.0 { 0.0 } else { num / den };
    let intercept = my - slope * mx;
    let p = periods.clamp(1, 24);
    let forecast: Vec<f64> = (0..p)
        .map(|k| ((intercept + slope * (values.len() + k) as f64) * 100.0).round() / 100.0)
        .collect();
    json!({
        "slope": (slope * 1000.0).round() / 1000.0,
        "intercept": (intercept * 1000.0).round() / 1000.0,
        "forecast": forecast
    })
}

pub fn detect_anomalies(values: &[f64], z_threshold: f64) -> Value {
    if values.len() < 3 {
        return json!({ "anomalies": [], "note": "Need at least 3 numeric values." });
    }
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let std_dev = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
    let thresh = if z_threshold.is_finite() && z_threshold > 0.0 { z_threshold } else { 2.0 };
    let anomalies: Vec<Value> = values
        .iter()
        .enumerate()
        .filter_map(|(idx, &v)| {
            if std_dev == 0.0 { return None; }
            let z = (v - mean) / std_dev;
            if z.abs() >= thresh {
                Some(json!({ "index": idx, "value": v, "z_score": (z * 100.0).round() / 100.0 }))
            } else {
                None
            }
        })
        .collect();
    json!({ "mean": (mean * 100.0).round() / 100.0, "std_dev": (std_dev * 100.0).round() / 100.0, "threshold": thresh, "anomalies": anomalies })
}

pub fn csv_from_rows(rows: &[Value]) -> String {
    let Some(first_obj) = rows.first().and_then(|v| v.as_object()) else {
        return String::new();
    };
    let headers: Vec<String> = first_obj.keys().cloned().collect();
    let esc = |s: &str| {
        if s.contains(',') || s.contains('"') || s.contains('\n') {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut out = vec![headers.iter().map(|h| esc(h)).collect::<Vec<_>>().join(",")];
    for r in rows {
        let vals = headers
            .iter()
            .map(|h| match r.get(h) {
                Some(Value::String(s)) => esc(s),
                Some(Value::Null) | None => String::new(),
                Some(other) => esc(&other.to_string()),
            })
            .collect::<Vec<_>>()
            .join(",");
        out.push(vals);
    }
    out.join("\n")
}

pub async fn get_infra_status(state: &AppState) -> Value {
    let db_ok = sqlx::query("SELECT 1").execute(&state.db).await.is_ok();
    let redis_ok = state.realtime.ping_redis().await;
    let (his_ok, his_ms, _) = state.his.client.health_check().await;

    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mut mem_total_kb = 0u64;
    let mut mem_avail_kb = 0u64;
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            mem_total_kb = rest.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            mem_avail_kb = rest.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0);
        }
    }
    let loadavg = std::fs::read_to_string("/proc/loadavg")
        .unwrap_or_default()
        .trim()
        .to_string();

    json!({
        "timestamp_ist": ist_now_string(),
        "services": {
            "postgres": if db_ok { "healthy" } else { "down" },
            "redis": if redis_ok { "healthy" } else { "degraded" },
            "his_bb15se": if his_ok { format!("healthy ({his_ms} ms)") } else { "unreachable".into() },
            "llm_providers_configured": state.llm.providers.len(),
            "local_only_mode": state.config.ai_local_only_mode
        },
        "memory_mb": {
            "total": mem_total_kb / 1024,
            "available": mem_avail_kb / 1024,
            "used": mem_total_kb.saturating_sub(mem_avail_kb) / 1024
        },
        "cpu_loadavg": loadavg,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH
    })
}

pub async fn get_db_tables_metadata(state: &AppState, db_target: &str) -> Value {
    let low = db_target.trim().to_ascii_lowercase();
    if low == "postgres" || low == "chat" || low.is_empty() {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT table_name, table_type FROM information_schema.tables WHERE table_schema = 'public' ORDER BY table_name",
        )
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
        return json!({
            "database": "aph_his_chat (PostgreSQL)",
            "tables": rows.into_iter().map(|(n, t)| json!({ "name": n, "type": t })).collect::<Vec<_>>()
        });
    }
    let allowed_his_db = match low.as_str() {
        "kmch_frontoffice" | "frontoffice" => Some("kmch_frontoffice"),
        "kmch_lab" | "lab" => Some("KMCH_Lab"),
        "kmch_pharmacy" | "pharmacy" => Some("KMCH_Pharmacy"),
        "kmch_billing" | "billing" => Some("KMCH_Billing"),
        "kmch_radiology" | "radiology" => Some("KMCH_Radiology"),
        _ => None,
    };
    let Some(his_db) = allowed_his_db else {
        return json!({ "error": "Allowlisted databases: postgres, kmch_frontoffice, KMCH_Lab, KMCH_Pharmacy, KMCH_Billing, KMCH_Radiology" });
    };
    let sql = format!(
        "Use {his_db}; SELECT TOP 60 TABLE_NAME, TABLE_TYPE FROM INFORMATION_SCHEMA.TABLES ORDER BY TABLE_NAME"
    );
    let rows = state.his.client.run_query(&sql).await.unwrap_or_default();
    json!({ "database": his_db, "read_only": true, "tables": rows })
}
