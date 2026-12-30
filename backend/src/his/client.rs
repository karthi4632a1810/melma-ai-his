use std::sync::Arc;

use reqwest::{cookie::Jar, Client};
use scraper::{Html, Selector};
use serde_json::{json, Value};
use tokio::sync::RwLock;

use crate::{
    config::AppConfig,
    error::{AppError, AppResult},
    his::{
        evaluate_lab_flag, extract_unit_from_range,
        guard::{assert_int_str, assert_readonly_endpoint, assert_readonly_sql},
        models::{DetailedLabReport, LabAnalyteValue},
        parse_numeric_value, strip_html,
    },
};

#[derive(Clone)]
pub struct HisClient {
    http: Client,
    auth_client: Client,
    base_url: String,
    lan_base_url: String,
    username: String,
    password: String,
    log_opt: String,
    logged_in: Arc<RwLock<bool>>,
}

impl HisClient {
    pub fn new(config: &AppConfig) -> Self {
        let timeout = std::time::Duration::from_secs(config.his_timeout_secs.max(10));
        let jar = Arc::new(Jar::default());

        let http = Client::builder()
            .timeout(timeout)
            .user_agent("APH-HIS-AI/1.0")
            .build()
            .unwrap_or_default();

        let auth_client = Client::builder()
            .timeout(timeout)
            .cookie_provider(jar)
            .user_agent("APH-HIS-AI/1.0")
            .build()
            .unwrap_or_default();

        Self {
            http,
            auth_client,
            base_url: config.emr_base_url.clone(),
            lan_base_url: config.emr_lan_base_url.clone(),
            username: config.emr_username.clone(),
            password: config.emr_password.clone(),
            log_opt: config.emr_log_opt.clone(),
            logged_in: Arc::new(RwLock::new(false)),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn has_his_credentials(&self) -> bool {
        !self.username.is_empty() && !self.password.is_empty()
    }

    /// Parses ASP.NET ASMX double-encoded JSON envelope `{ "d": "[{...}]" }`.
    fn parse_d_array(outer: &Value) -> Vec<Value> {
        let Some(d) = outer.get("d") else {
            return Vec::new();
        };
        if let Some(arr) = d.as_array() {
            return arr.clone();
        }
        if let Some(s) = d.as_str() {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed == "null" {
                return Vec::new();
            }
            if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                if let Some(arr) = parsed.as_array() {
                    return arr.clone();
                }
                if let Some(obj) = parsed.as_object() {
                    if let Some(table) = obj.get("Table").and_then(|v| v.as_array()) {
                        return table.clone();
                    }
                    return vec![parsed];
                }
            }
        }
        Vec::new()
    }

    async fn post_asmx(&self, path: &str, body: &Value) -> AppResult<Value> {
        let urls = if !self.lan_base_url.is_empty() && self.lan_base_url != self.base_url {
            vec![
                format!("{}{path}", self.base_url),
                format!("{}{path}", self.lan_base_url),
            ]
        } else {
            vec![format!("{}{path}", self.base_url)]
        };

        let mut last_err = String::new();
        for url in urls {
            assert_readonly_endpoint(&url)?;
            match self
                .http
                .post(&url)
                .header("Content-Type", "application/json; charset=UTF-8")
                .json(body)
                .send()
                .await
            {
                Ok(resp) => {
                    let status = resp.status();
                    let text = resp.text().await.unwrap_or_default();
                    if !status.is_success() {
                        last_err = format!("HIS returned HTTP {status}");
                        tracing::warn!(url = %url, status = %status, "HIS endpoint HTTP error");
                        continue;
                    }
                    let parsed: Value = serde_json::from_str(&text).map_err(|_| AppError::His {
                        code: "HIS_INVALID_JSON".into(),
                        message: "HIS returned malformed JSON.".into(),
                    })?;
                    return Ok(parsed);
                }
                Err(err) => {
                    last_err = if err.is_timeout() {
                        "HIS request timed out.".into()
                    } else {
                        "Could not connect to hospital HIS.".into()
                    };
                    tracing::warn!(url = %url, error = %err, "HIS endpoint connection error");
                }
            }
        }

        Err(AppError::His {
            code: "HIS_UNAVAILABLE".into(),
            message: if last_err.is_empty() {
                "Hospital HIS is temporarily unreachable.".into()
            } else {
                last_err
            },
        })
    }

    /// Executes an allowlisted, read-only SQL query via BB15SE QueryBuilder.
    pub async fn run_query(&self, sql: &str) -> AppResult<Vec<Value>> {
        assert_readonly_sql(sql)?;
        let outer = self
            .post_asmx(
                "/QueryBuilder/wsQueryBuilder.asmx/Getdataset1",
                &json!({
                    "strQuery": sql,
                    "strCon": "BB_CONSTR"
                }),
            )
            .await?;
        Ok(Self::parse_d_array(&outer))
    }

    /// Fast inpatient snapshot without SQL (`IPSearchWard.asmx/fnPatDtl`).
    pub async fn fn_pat_dtl(&self, ip_no: &str) -> AppResult<Vec<Value>> {
        let outer = self
            .post_asmx(
                "/ward/WebService/IPSearchWard.asmx/fnPatDtl",
                &json!({ "IPregno": ip_no }),
            )
            .await?;
        Ok(Self::parse_d_array(&outer))
    }

    /// Multi-filter IP search / IPID resolver without SQL (`IPSearchWard.asmx/GetPatdetail`).
    pub async fn get_pat_detail(&self, ip_no: &str, reg_no: &str, pat_name: &str) -> AppResult<Vec<Value>> {
        let outer = self
            .post_asmx(
                "/ward/WebService/IPSearchWard.asmx/GetPatdetail",
                &json!({
                    "Opt": 1,
                    "Patname": pat_name,
                    "Relname": "",
                    "Regno": reg_no,
                    "IPno": ip_no,
                    "Wardid": 0,
                    "Bedtype": 0,
                    "Bedno": "",
                    "Phy": 0,
                    "Age": 0,
                    "Aflg": 0,
                    "Agetwo": 0,
                    "Sex": "",
                    "Pattype": 1,
                    "Admfrmdt": "",
                    "Admtodt": "",
                    "Disfrmdt": "",
                    "Distodt": "",
                    "DOBdt": "",
                    "UsrId": "0",
                    "Cityid": 0
                }),
            )
            .await?;
        Ok(Self::parse_d_array(&outer))
    }

    pub async fn ensure_his_login(&self, force: bool) -> AppResult<()> {
        if !self.has_his_credentials() {
            return Err(AppError::His {
                code: "HIS_AUTH_NOT_CONFIGURED".into(),
                message: "EMR_USERNAME and EMR_PASSWORD are not configured for detailed HTML lab/print retrieval.".into(),
            });
        }
        if !force && *self.logged_in.read().await {
            return Ok(());
        }

        let url = format!("{}/wsLogin.asmx/chkLoginNew", self.base_url);
        let log_opt: i32 = self.log_opt.parse().unwrap_or(2);
        let resp = self
            .auth_client
            .post(&url)
            .header("Content-Type", "application/json; charset=UTF-8")
            .json(&json!({
                "UsrName": self.username,
                "UsrPwd": self.password,
                "LogOpt": log_opt
            }))
            .send()
            .await
            .map_err(|_| AppError::His {
                code: "HIS_LOGIN_FAILED".into(),
                message: "Unable to reach AOSTA HIS login endpoint.".into(),
            })?;

        let parsed: Value = resp.json().await.map_err(|_| AppError::His {
            code: "HIS_LOGIN_FAILED".into(),
            message: "Invalid response from AOSTA HIS login endpoint.".into(),
        })?;
        let d_val = parsed.get("d").cloned().unwrap_or(Value::Null);
        let normalized = if let Some(s) = d_val.as_str() {
            serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::String(s.to_string()))
        } else {
            d_val
        };
        let failed = match &normalized {
            Value::Null => true,
            Value::String(s) => matches!(s.trim(), "" | "0" | "-1"),
            Value::Number(n) => n.as_i64().map(|x| x <= 0).unwrap_or(true),
            _ => false,
        };
        if failed {
            *self.logged_in.write().await = false;
            return Err(AppError::His {
                code: "HIS_LOGIN_REJECTED".into(),
                message: "AOSTA HIS session login was rejected.".into(),
            });
        }
        *self.logged_in.write().await = true;
        Ok(())
    }

    pub async fn fetch_parsed_lab_report(&self, order_id: &str, is_culture: bool) -> AppResult<DetailedLabReport> {
        let oid = assert_int_str(order_id, "order_id")?;
        let page = if is_culture {
            "LabCultureResultHis.aspx"
        } else {
            "LabResultHis.aspx"
        };
        let report_url = format!("{}/Lab/{page}?action=Search&Orderid={oid}", self.base_url);

        self.ensure_his_login(false).await?;
        let mut html = self
            .auth_client
            .get(&report_url)
            .send()
            .await
            .map_err(|_| AppError::His {
                code: "HIS_LAB_FETCH_FAILED".into(),
                message: "Failed to fetch detailed lab report HTML.".into(),
            })?
            .text()
            .await
            .unwrap_or_default();

        // Retry once if session expired and HIS redirected to login page.
        if html.contains("txtUserName") || html.contains("Login.aspx") {
            self.ensure_his_login(true).await?;
            html = self
                .auth_client
                .get(&report_url)
                .send()
                .await
                .map_err(|_| AppError::His {
                    code: "HIS_LAB_FETCH_FAILED".into(),
                    message: "Failed to fetch detailed lab report HTML after re-login.".into(),
                })?
                .text()
                .await
                .unwrap_or_default();
        }

        let (analytes, culture_notes) = parse_lab_html(&html, &oid, is_culture);
        let status = if !analytes.is_empty() || !culture_notes.is_empty() {
            "Available".to_string()
        } else {
            "Pending".to_string()
        };

        Ok(DetailedLabReport {
            order_id: oid,
            is_culture,
            report_url,
            status,
            analytes,
            culture_notes,
        })
    }

    // ─── Stores, inventory & pharmacy procurement (KMCH_Pharmacy) ───────────

    pub async fn get_store_directory(&self) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_directory(self).await
    }

    pub async fn get_store_hierarchy(&self) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_hierarchy(self).await
    }

    pub async fn get_store_valuation(&self, store_id: Option<i32>) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_valuation(self, store_id).await
    }

    pub async fn get_store_batch_stock(
        &self,
        drug: Option<&str>,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_batch_stock(self, drug, store_id, limit).await
    }

    pub async fn get_store_flow_by_store(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<i32>,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_flow_by_store(self, from_iso, to_iso, store_id).await
    }

    pub async fn get_store_reorder(
        &self,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_reorder(self, store_id, limit).await
    }

    pub async fn get_store_expired_batches(
        &self,
        days: i32,
        include_expired: bool,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_expired_batches(self, days, include_expired, store_id, limit)
            .await
    }

    pub async fn get_stock_as_of(
        &self,
        date_iso: &str,
        store_id: Option<&str>,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_stock_as_of(self, date_iso, store_id).await
    }

    pub async fn get_store_ledger(
        &self,
        date_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_ledger(self, date_iso, store_id, limit).await
    }

    pub async fn get_store_department_usage(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_department_usage(self, from_iso, to_iso, store_id, limit)
            .await
    }

    pub async fn get_store_adjustments(
        &self,
        from_iso: &str,
        to_iso: &str,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_store_adjustments(self, from_iso, to_iso, limit).await
    }

    pub async fn get_indent_pipeline(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_indent_pipeline(self, from_iso, to_iso, store_id, limit).await
    }

    pub async fn get_grn_trace(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_grn_trace(self, from_iso, to_iso, store_id, limit).await
    }

    pub async fn get_purchase_orders_by_store(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_purchase_orders_by_store(self, from_iso, to_iso, store_id, limit)
            .await
    }

    pub async fn get_grn_receipts_by_store(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_grn_receipts_by_store(self, from_iso, to_iso, store_id, limit)
            .await
    }

    pub async fn get_movement_types(&self, days: i32) -> AppResult<Vec<Value>> {
        crate::his::store_inventory::get_movement_types(self, days).await
    }

    pub async fn get_store_dashboard(&self) -> AppResult<Value> {
        crate::his::store_inventory::get_store_dashboard(self).await
    }

    pub async fn health_check(&self) -> (bool, u128, Option<String>) {
        let start = std::time::Instant::now();
        match self
            .run_query("SELECT CONVERT(varchar(19), GETDATE(), 120) AS server_dt")
            .await
        {
            Ok(rows) => {
                let dt = rows
                    .first()
                    .and_then(|r| r.get("server_dt"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                (true, start.elapsed().as_millis(), dt)
            }
            Err(err) => (false, start.elapsed().as_millis(), Some(err.to_string())),
        }
    }
}

pub fn parse_lab_html(html: &str, order_id: &str, is_culture: bool) -> (Vec<LabAnalyteValue>, Vec<String>) {
    let doc = Html::parse_document(html);
    let tr_sel = Selector::parse("#OrdID tr").unwrap();
    let td_sel = Selector::parse("td").unwrap();
    let table_sel = Selector::parse("table tr").unwrap();

    let mut analytes = Vec::new();
    let mut culture_notes = Vec::new();
    let mut current_section = String::new();

    if !is_culture {
        for tr in doc.select(&tr_sel) {
            if tr
                .value()
                .attr("class")
                .map(|c| c.contains("trtest"))
                .unwrap_or(false)
            {
                continue;
            }
            let tds: Vec<String> = tr
                .select(&td_sel)
                .map(|td| strip_html(&td.inner_html()))
                .collect();
            if tds.is_empty() {
                continue;
            }
            if tds.len() < 3 {
                if !tds[0].is_empty() {
                    current_section = tds[0].clone();
                }
                continue;
            }
            let test = tds[0].clone();
            let value = tds[1].clone();
            let reference_range = tds[2].clone();
            if test.is_empty() && value.is_empty() {
                continue;
            }
            let flag = evaluate_lab_flag(&value, &reference_range).map(|s| s.to_string());
            let unit = extract_unit_from_range(&reference_range);
            analytes.push(LabAnalyteValue {
                section: current_section.clone(),
                test,
                numeric_value: parse_numeric_value(&value),
                value,
                unit,
                reference_range,
                flag,
                order_id: Some(order_id.to_string()),
                result_date: String::new(),
                patient_name: None,
                uhid: None,
                ip_no: None,
                department: None,
                scope: None,
            });
        }
    } else {
        for tr in doc.select(&table_sel) {
            let tds: Vec<String> = tr
                .select(&td_sel)
                .map(|td| strip_html(&td.inner_html()))
                .filter(|s| !s.is_empty())
                .collect();
            if tds.len() >= 2 {
                let line = tds.join(" | ");
                if line.len() <= 240 && !culture_notes.contains(&line) {
                    culture_notes.push(line);
                }
            }
        }
        if culture_notes.len() > 60 {
            culture_notes.truncate(60);
        }
    }

    (analytes, culture_notes)
}
