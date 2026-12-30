use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Duration, NaiveDate};
use serde_json::{json, Value};

use crate::{
    config::AppConfig,
    error::{AppError, AppResult},
    his::{
        classify_lab_scope,
        client::HisClient,
        extract_order_link, extract_pat_id,
        guard::{
            assert_csv_ints, assert_int_str, assert_iso_date, clamp_date_range, looks_like_digits,
            looks_like_ip_no, sanitize_ip_no, sanitize_sql_text,
        },
        his_dt_to_display, is_zpatient_label, iso_to_display_dmy, iso_to_his_mdy, ist_today,
        json_i64, json_str, mask_sensitive_value,
        models::{
            ActiveInpatientRow, DepartmentItem, DetailedLabReport, DischargeSummaryRecord,
            DoctorItem, IpAdmissionRecord, IpCensusReport, IpCensusRow, IpCensusTotals,
            JourneyEvent, LabAnalyteValue, LabOrderRecord, OpDepartmentStat, OpStatistics,
            OpVisitRecord, PatientMatch, PatientProfile, PatientTypeItem, WardItem,
        },
        parse_numeric_value, sanitize_discharge_html, strip_html,
    },
};

#[derive(Clone)]
pub struct HisService {
    pub client: HisClient,
    pub original_patient_types: String,
    pub zpatient_type_id: String,
}

impl HisService {
    // ─── Stores, inventory & pharmacy procurement (KMCH_Pharmacy) ───────────

    pub async fn get_store_directory(&self) -> AppResult<Vec<Value>> {
        self.client.get_store_directory().await
    }

    pub async fn get_store_hierarchy(&self) -> AppResult<Vec<Value>> {
        self.client.get_store_hierarchy().await
    }

    pub async fn get_store_valuation(&self, store_id: Option<i32>) -> AppResult<Vec<Value>> {
        self.client.get_store_valuation(store_id).await
    }

    pub async fn get_store_batch_stock(
        &self,
        drug: Option<&str>,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_store_batch_stock(drug, store_id, limit).await
    }

    pub async fn get_store_flow_by_store(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<i32>,
    ) -> AppResult<Vec<Value>> {
        self.client.get_store_flow_by_store(from_iso, to_iso, store_id).await
    }

    pub async fn get_store_reorder(
        &self,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_store_reorder(store_id, limit).await
    }

    pub async fn get_store_expired_batches(
        &self,
        days: i32,
        include_expired: bool,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_store_expired_batches(days, include_expired, store_id, limit).await
    }

    pub async fn get_stock_as_of(
        &self,
        date_iso: &str,
        store_id: Option<&str>,
    ) -> AppResult<Vec<Value>> {
        self.client.get_stock_as_of(date_iso, store_id).await
    }

    pub async fn get_store_ledger(
        &self,
        date_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_store_ledger(date_iso, store_id, limit).await
    }

    pub async fn get_store_department_usage(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_store_department_usage(from_iso, to_iso, store_id, limit).await
    }

    pub async fn get_store_adjustments(
        &self,
        from_iso: &str,
        to_iso: &str,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_store_adjustments(from_iso, to_iso, limit).await
    }

    pub async fn get_indent_pipeline(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_indent_pipeline(from_iso, to_iso, store_id, limit).await
    }

    pub async fn get_grn_trace(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_grn_trace(from_iso, to_iso, store_id, limit).await
    }

    pub async fn get_purchase_orders_by_store(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_purchase_orders_by_store(from_iso, to_iso, store_id, limit).await
    }

    pub async fn get_grn_receipts_by_store(
        &self,
        from_iso: &str,
        to_iso: &str,
        store_id: Option<&str>,
        limit: i32,
    ) -> AppResult<Vec<Value>> {
        self.client.get_grn_receipts_by_store(from_iso, to_iso, store_id, limit).await
    }

    pub async fn get_movement_types(&self, days: i32) -> AppResult<Vec<Value>> {
        self.client.get_movement_types(days).await
    }

    pub async fn get_store_dashboard(&self) -> AppResult<Value> {
        self.client.get_store_dashboard().await
    }

    pub fn new(config: &AppConfig) -> Self {
        Self {
            client: HisClient::new(config),
            original_patient_types: config.original_patient_types.clone(),
            zpatient_type_id: config.zpatient_type_id.clone(),
        }
    }

    pub async fn get_patient_types(&self) -> AppResult<Vec<PatientTypeItem>> {
        let rows = self
            .client
            .run_query(
                "Use kmch_billing; SELECT iconcession_source_id, cconcession_source FROM mast_concessionsource ORDER BY iconcession_source_id",
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let id = json_i64(&r, &["iconcession_source_id"]) as i32;
                let label = json_str(&r, &["cconcession_source"]);
                let cls = if id.to_string() == self.zpatient_type_id || is_zpatient_label(&label) {
                    "ZPATIENT"
                } else {
                    "ORIGINAL"
                };
                PatientTypeItem {
                    id,
                    label,
                    classification: cls.to_string(),
                }
            })
            .collect())
    }

    pub async fn get_departments(&self) -> AppResult<Vec<DepartmentItem>> {
        let rows = self
            .client
            .run_query(
                "Use kmch_frontoffice; SELECT iDept_id, cDept_Name, cDepcode FROM Mast_Dept WHERE bActive = 1 AND iDept_Type_id = 12 ORDER BY cDept_Name",
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|r| DepartmentItem {
                id: json_i64(&r, &["iDept_id"]) as i32,
                name: json_str(&r, &["cDept_Name"]),
                code: json_str(&r, &["cDepcode"]),
            })
            .collect())
    }

    pub async fn get_wards(&self, department_filter: Option<&str>) -> AppResult<Vec<WardItem>> {
        let dept_sql = if let Some(dep) = department_filter.filter(|s| !s.trim().is_empty()) {
            let clean = sanitize_sql_text(dep, 50);
            format!(
                " AND iDept_id IN (SELECT iDept_id FROM Mast_Dept WHERE cDept_Name LIKE '%{clean}%')"
            )
        } else {
            String::new()
        };
        let sql = format!(
            "Use kmch_frontoffice; SELECT iWard_id, cWard_Desc, cWard_Short_Name, cLocation, iDept_id FROM Mast_Ward WHERE bActive = 1{dept_sql} ORDER BY cWard_Desc"
        );
        let rows = self.client.run_query(&sql).await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let dept_id = json_i64(&r, &["iDept_id"]);
                WardItem {
                    id: json_i64(&r, &["iWard_id"]) as i32,
                    name: json_str(&r, &["cWard_Desc"]),
                    short_name: json_str(&r, &["cWard_Short_Name"]),
                    location: json_str(&r, &["cLocation"]),
                    department_id: if dept_id > 0 { Some(dept_id as i32) } else { None },
                }
            })
            .collect())
    }

    pub async fn get_doctors(&self, department_filter: Option<&str>) -> AppResult<Vec<DoctorItem>> {
        let dept_sql = if let Some(dep) = department_filter.filter(|s| !s.trim().is_empty()) {
            let clean = sanitize_sql_text(dep, 50);
            format!(
                " AND iDept_id IN (SELECT iDept_id FROM Mast_Dept WHERE cDept_Name LIKE '%{clean}%')"
            )
        } else {
            String::new()
        };
        let sql = format!(
            "Use kmch_frontoffice; SELECT iDoc_id, cDocName, cDocCode, iDept_id, cSex FROM Mast_Doctor WHERE bActive = 1 AND bBlocked = 0 AND cDoctorType IN ('I'){dept_sql} ORDER BY cDocName"
        );
        let rows = self.client.run_query(&sql).await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let dept_id = json_i64(&r, &["iDept_id"]);
                DoctorItem {
                    id: json_i64(&r, &["iDoc_id"]) as i32,
                    name: json_str(&r, &["cDocName"]),
                    code: json_str(&r, &["cDocCode"]),
                    department_id: if dept_id > 0 { Some(dept_id as i32) } else { None },
                    gender: json_str(&r, &["cSex"]),
                }
            })
            .collect())
    }

    pub async fn list_lab_tests(&self, query: &str) -> AppResult<Vec<Value>> {
        let clean = sanitize_sql_text(query, 50);
        let sql = if clean.is_empty() {
            "Use KMCH_Lab; SELECT TOP 50 iProc_id, cProc_Name FROM Mast_Proc WHERE bActive = 1 ORDER BY cProc_Name".to_string()
        } else {
            format!(
                "Use KMCH_Lab; SELECT TOP 50 iProc_id, cProc_Name FROM Mast_Proc WHERE bActive = 1 AND cProc_Name LIKE '%{clean}%' ORDER BY cProc_Name"
            )
        };
        let rows = self.client.run_query(&sql).await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                json!({
                    "id": json_i64(&r, &["iProc_id"]),
                    "name": json_str(&r, &["cProc_Name"])
                })
            })
            .collect())
    }

    pub async fn get_op_statistics(
        &self,
        from_iso: &str,
        to_iso: &str,
        department: Option<&str>,
        patient_type: &str,
    ) -> AppResult<OpStatistics> {
        let from_d = assert_iso_date(from_iso)?;
        let to_d = assert_iso_date(to_iso)?;
        // Lean base-table query below is fast, so allow up to a year (covers 6-month growth reports).
        let (from_d, to_d) = clamp_date_range(from_d, to_d, 366)?;
        let from_s = from_d.format("%Y-%m-%d").to_string();
        let to_next_s = (to_d + Duration::days(1)).format("%Y-%m-%d").to_string();

        // OPStatisticsView is a heavy DISTINCT view with dozens of joins and scalar UDFs
        // (a 2-week range exceeds the HIS 30-second timeout). The base-table query below
        // returns identical department/new/review/ZPATIENT counts and runs in <1s.
        let dept_sql = if let Some(dep) = department.filter(|s| !s.trim().is_empty()) {
            let clean = sanitize_sql_text(dep, 50);
            format!(" AND ISNULL(md.cDept_Name, 'NONE') LIKE '%{clean}%'")
        } else {
            String::new()
        };
        let from_joins = "FROM Mast_OP_Admission oa \
             INNER JOIN Mast_Patient mp ON mp.iPat_id = oa.iPat_id \
             LEFT JOIN Mast_Doctor mdoc ON mdoc.iDoc_id = oa.iDoc_id \
             LEFT JOIN Mast_Dept md ON md.iDept_id = mdoc.iDept_id";
        let base_where = format!(
            "WHERE mp.bActive = 1 AND oa.bActive = 1 AND mp.iReg_No > '0' \
             AND oa.dOP_dt >= CONVERT(date, '{from_s}') \
             AND oa.dOP_dt < CONVERT(date, '{to_next_s}'){dept_sql}"
        );

        let pt_filter = match patient_type.trim().to_ascii_lowercase().as_str() {
            "all" => "all",
            "zpatient" => "zpatient",
            _ => "original",
        };
        let z_id = assert_int_str(&self.zpatient_type_id, "zpatient_type_id")?;

        let sql = format!(
            "Use kmch_frontoffice; \
             SELECT ISNULL(md.cDept_Name, 'NONE') AS Department, \
               SUM(CASE WHEN oa.iOP_Pat_Type_Id <> {z_id} AND oa.bNew = 1 THEN 1 ELSE 0 END) AS orig_new, \
               SUM(CASE WHEN oa.iOP_Pat_Type_Id <> {z_id} AND oa.bNew = 0 THEN 1 ELSE 0 END) AS orig_review, \
               SUM(CASE WHEN oa.iOP_Pat_Type_Id <> {z_id} THEN 1 ELSE 0 END) AS orig_total, \
               SUM(CASE WHEN oa.iOP_Pat_Type_Id = {z_id} THEN 1 ELSE 0 END) AS zpatient_total, \
               COUNT(*) AS grand_total \
             {from_joins} {base_where} \
             GROUP BY ISNULL(md.cDept_Name, 'NONE') \
             ORDER BY grand_total DESC"
        );

        let unique_sql = format!(
            "Use kmch_frontoffice; \
             SELECT COUNT(DISTINCT mp.iReg_No) AS unique_patients \
             {from_joins} {base_where}{}",
            match pt_filter {
                "original" => format!(" AND oa.iOP_Pat_Type_Id <> {z_id}"),
                "zpatient" => format!(" AND oa.iOP_Pat_Type_Id = {z_id}"),
                _ => String::new(),
            }
        );

        let (rows, uniq_rows) = tokio::try_join!(
            self.client.run_query(&sql),
            self.client.run_query(&unique_sql)
        )?;

        let mut by_department = Vec::new();
        let mut orig_new = 0i64;
        let mut orig_review = 0i64;
        let mut orig_total = 0i64;
        let mut zpatient_total = 0i64;
        let mut grand_total = 0i64;

        for r in rows {
            let d = OpDepartmentStat {
                department: json_str(&r, &["Department"]),
                orig_new: json_i64(&r, &["orig_new"]),
                orig_review: json_i64(&r, &["orig_review"]),
                orig_total: json_i64(&r, &["orig_total"]),
                zpatient_total: json_i64(&r, &["zpatient_total"]),
                grand_total: json_i64(&r, &["grand_total"]),
            };
            orig_new += d.orig_new;
            orig_review += d.orig_review;
            orig_total += d.orig_total;
            zpatient_total += d.zpatient_total;
            grand_total += d.grand_total;
            by_department.push(d);
        }

        let unique_patients = uniq_rows
            .first()
            .map(|r| json_i64(r, &["unique_patients"]))
            .unwrap_or(0);

        Ok(OpStatistics {
            from: from_d.format("%Y-%m-%d").to_string(),
            to: to_d.format("%Y-%m-%d").to_string(),
            patient_type_filter: pt_filter.to_string(),
            total_visits: grand_total,
            unique_patients,
            original_visits: orig_total,
            original_new: orig_new,
            original_review: orig_review,
            zpatient_visits: zpatient_total,
            by_department,
        })
    }

    pub async fn get_op_visits(
        &self,
        from_iso: &str,
        to_iso: &str,
        reg_no: &str,
        pat_name: &str,
        dept_id: &str,
        patient_type: &str,
        include_sensitive: bool,
    ) -> AppResult<Vec<OpVisitRecord>> {
        let from_d = assert_iso_date(from_iso)?;
        let to_d = assert_iso_date(to_iso)?;
        let (from_d, to_d) = clamp_date_range(from_d, to_d, 365)?;
        let frm_mdy = iso_to_his_mdy(&from_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;
        let to_mdy = iso_to_his_mdy(&to_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;

        let clean_reg = sanitize_sql_text(reg_no, 24);
        let clean_name = sanitize_sql_text(pat_name, 40);
        let clean_dep = assert_int_str(if dept_id.is_empty() { "0" } else { dept_id }, "dept_id")?;
        let sp_pat_type = if patient_type.eq_ignore_ascii_case("zpatient") {
            self.zpatient_type_id.as_str()
        } else {
            "0"
        };

        let sql = format!(
            "Use kmch_frontoffice EXEC Fo_Rpt_OPPatdetailsprint_QB \
             @frmdate='{frm_mdy}', @todate='{to_mdy}', @regno='{clean_reg}', @patname='{clean_name}', \
             @docid='0', @IncludingDirectIP='1', @Visittype='0', @PatType='{sp_pat_type}', \
             @MatrixFormat='0', @ReferredSource='0', @Type='0', @ClassId='0', @CorporateId='0', \
             @Corporate_type='0', @depid='{clean_dep}', @RefDocCity='0', @ReligionId='0', \
             @RefDocDays='0', @RefDocId='0', @VisitCategory=''"
        );
        let raw = self.client.run_query(&sql).await?;
        let mut out = Vec::new();
        for r in raw {
            let ptype = json_str(&r, &["PATIENT TYPE"]);
            let is_z = is_zpatient_label(&ptype);
            if patient_type.eq_ignore_ascii_case("original") && is_z {
                continue;
            }
            if patient_type.eq_ignore_ascii_case("zpatient") && !is_z {
                continue;
            }
            out.push(OpVisitRecord {
                reg_no: json_str(&r, &["REG NO"]),
                token_no: json_str(&r, &["TOKEN NO"]),
                visit_date: json_str(&r, &["VISIT DATE"]),
                visit_type: json_str(&r, &["VISIT TYPE"]),
                name: strip_html(&json_str(&r, &["NAME"])),
                age: json_str(&r, &["AGE"]),
                gender: json_str(&r, &["GENDER"]),
                department: json_str(&r, &["DEPARTMENT"]),
                doctor: json_str(&r, &["DOCTOR"]),
                referral_doctor: json_str(&r, &["REFERRAL DOCTOR"]),
                patient_type: ptype,
                classification: if is_z { "ZPATIENT".into() } else { "ORIGINAL".into() },
                bill_status: json_str(&r, &["BillStatus"]),
                mobile: mask_sensitive_value(&json_str(&r, &["MOBILE"]), include_sensitive),
                whatsapp_no: mask_sensitive_value(&json_str(&r, &["WhatsApp No"]), include_sensitive),
                email: mask_sensitive_value(&json_str(&r, &["EMAIL"]), include_sensitive),
                address: mask_sensitive_value(&json_str(&r, &["Address"]), include_sensitive),
                city: json_str(&r, &["City"]),
                abha_id: mask_sensitive_value(&json_str(&r, &["ABHA ID"]), include_sensitive),
                religion: mask_sensitive_value(&json_str(&r, &["RELIGION"]), include_sensitive),
                mlc: mask_sensitive_value(&json_str(&r, &["MLC"]), include_sensitive),
                mlc_record_number: mask_sensitive_value(
                    &json_str(&r, &["MLC RECORD NUMBER"]),
                    include_sensitive,
                ),
            });
        }
        Ok(out)
    }

    pub async fn get_ip_census(
        &self,
        from_iso: &str,
        to_iso: &str,
        report_type: &str,
        dept_id: &str,
        ward_id: &str,
        patient_type: &str,
    ) -> AppResult<IpCensusReport> {
        let from_d = assert_iso_date(from_iso)?;
        let to_d = assert_iso_date(to_iso)?;
        let (from_d, to_d) = clamp_date_range(from_d, to_d, 190)?;
        let frm_mdy = iso_to_his_mdy(&from_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;
        let to_mdy = iso_to_his_mdy(&to_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;

        let rpt = if report_type == "2" || report_type.eq_ignore_ascii_case("ward") {
            "2"
        } else {
            "1"
        };
        let clean_dep = assert_int_str(if dept_id.is_empty() { "0" } else { dept_id }, "dept_id")?;
        let clean_ward = assert_int_str(if ward_id.is_empty() { "0" } else { ward_id }, "ward_id")?;

        let (pt_label, pt_csv) = match patient_type.trim().to_ascii_lowercase().as_str() {
            "all" => ("all", String::new()),
            "zpatient" => ("zpatient", assert_int_str(&self.zpatient_type_id, "zpatient_type_id")?),
            _ => (
                "original",
                assert_csv_ints(&self.original_patient_types, "original_patient_types")?,
            ),
        };

        let sql = format!(
            "Use kmch_frontoffice EXEC CensusRpt_KMCTC_new \
             @Fromdate='{frm_mdy} 00:00', @Todate='{to_mdy} 23:59', \
             @DeptId='{clean_dep}', @wardid='{clean_ward}', @ReportType='{rpt}', @PatientType='{pt_csv}'"
        );
        let raw = self.client.run_query(&sql).await?;

        let mut rows = Vec::new();
        let mut opening_sum = 0i64;
        let mut adm_sum = 0i64;
        let mut dis_sum = 0i64;
        let mut active_sum = 0i64;

        for r in raw {
            let opening = json_i64(&r, &["OPENING", "PREV REM"]);
            let adm_total = json_i64(&r, &["ADM-TOTAL"]);
            let dis_total = json_i64(&r, &["DIS-TOTAL"]);
            let active_current = json_i64(&r, &["ACTIVECURRENTDATE", "TOT OCC"]);
            let occ_pct = r
                .get("OCC RATE %")
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())));

            opening_sum += opening;
            adm_sum += adm_total;
            dis_sum += dis_total;
            active_sum += active_current;

            rows.push(IpCensusRow {
                label: json_str(&r, &["Department", "Ward"]),
                opening,
                adm_child: json_i64(&r, &["ADM-CHILD"]),
                adm_male: json_i64(&r, &["ADM-MALE"]),
                adm_female: json_i64(&r, &["ADM-FEMALE"]),
                adm_total,
                dis_child: json_i64(&r, &["DIS-CHILD"]),
                dis_male: json_i64(&r, &["DIS-MALE"]),
                dis_female: json_i64(&r, &["DIS-FEMALE"]),
                dis_total,
                active_current,
                bed_available: r.get("BED AVAL").map(|_| json_i64(&r, &["BED AVAL"])),
                vacant_beds: r.get("NO OF VACC").map(|_| json_i64(&r, &["NO OF VACC"])),
                occupancy_rate_pct: occ_pct,
            });
        }

        let accounting_verified = rpt == "2" || (opening_sum + adm_sum - dis_sum == active_sum);

        Ok(IpCensusReport {
            from: from_d.format("%Y-%m-%d").to_string(),
            to: to_d.format("%Y-%m-%d").to_string(),
            report_type: if rpt == "2" { "ward".into() } else { "department".into() },
            patient_type_filter: pt_label.to_string(),
            totals: IpCensusTotals {
                opening: opening_sum,
                adm_total: adm_sum,
                dis_total: dis_sum,
                active_current: active_sum,
                accounting_verified,
            },
            rows,
        })
    }

    pub async fn get_ip_movements(
        &self,
        from_iso: &str,
        to_iso: &str,
        status: &str,
        reg_no: &str,
        ip_no: &str,
        pat_name: &str,
        dept_id: &str,
        ward_id: &str,
        patient_type: &str,
        include_sensitive: bool,
    ) -> AppResult<Vec<IpAdmissionRecord>> {
        let from_d = assert_iso_date(from_iso)?;
        let to_d = assert_iso_date(to_iso)?;
        let (from_d, to_d) = clamp_date_range(from_d, to_d, 365)?;
        let frm_mdy = iso_to_his_mdy(&from_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;
        let to_mdy = iso_to_his_mdy(&to_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;

        let status_code = if status == "1" || status.eq_ignore_ascii_case("discharged") {
            "1"
        } else {
            "0"
        };
        let clean_reg = sanitize_sql_text(reg_no, 24);
        let clean_ip = sanitize_sql_text(ip_no, 24);
        let clean_name = sanitize_sql_text(pat_name, 40);
        let clean_dep = assert_int_str(if dept_id.is_empty() { "0" } else { dept_id }, "dept_id")?;
        let clean_ward = assert_int_str(if ward_id.is_empty() { "0" } else { ward_id }, "ward_id")?;
        let sp_pat_type = if patient_type.eq_ignore_ascii_case("zpatient") {
            self.zpatient_type_id.as_str()
        } else {
            "0"
        };

        let sql = format!(
            "Use kmch_frontoffice EXEC Fo_Rpt_IPPatdetailsprint_QB \
             @frmdate='{frm_mdy}', @todate='{to_mdy}', @patname='{clean_name}', @regno='{clean_reg}', \
             @ipno='{clean_ip}', @docid='0', @MatrixFormat='0', @wardid='{clean_ward}', \
             @Status='{status_code}', @PatType='{sp_pat_type}', @Corporate_type='0', @depid='{clean_dep}', \
             @BedId='0', @RegDocCity='0', @optoip='0', @ReligionId='0', @RefDocDays='0', \
             @VisitCategory='', @CorporateId='', @unit='0', @grpby='0'"
        );
        let raw = self.client.run_query(&sql).await?;
        let mut out = Vec::new();

        for r in raw {
            let ptype = json_str(&r, &["PATIENT TYPE"]);
            let is_z = is_zpatient_label(&ptype);
            if patient_type.eq_ignore_ascii_case("original") && is_z {
                continue;
            }
            if patient_type.eq_ignore_ascii_case("zpatient") && !is_z {
                continue;
            }
            let raw_name = json_str(&r, &["PATIENT NAME"]);
            let dis_dt = json_str(&r, &["DISCHARGE DATE"]);
            out.push(IpAdmissionRecord {
                reg_no: json_str(&r, &["REG NO"]),
                ip_no: json_str(&r, &["IP NO"]),
                pat_id: extract_pat_id(&raw_name),
                patient_name: strip_html(&raw_name),
                age: json_str(&r, &["AGE"]),
                gender: json_str(&r, &["GENDER"]),
                patient_type: ptype,
                classification: if is_z { "ZPATIENT".into() } else { "ORIGINAL".into() },
                admission_date: json_str(&r, &["ADMISSION DATE"]),
                discharge_date: dis_dt.clone(),
                discharge_type: json_str(&r, &["DISCHARGE TYPE"]),
                status: if !dis_dt.is_empty() || status_code == "1" {
                    "Discharged".into()
                } else {
                    "Admitted".into()
                },
                department: json_str(&r, &["DEPARTMENT"]),
                ward: json_str(&r, &["WARD"]),
                bed_no: json_str(&r, &["BED NO"]),
                floor: json_str(&r, &["FLOOR"]),
                doctor: json_str(&r, &["DOCTOR"]),
                secondary_doctor: json_str(&r, &["SECONDARY DOCTOR"]),
                ip_diagnosis: json_str(&r, &["IP_Diagnosis"]),
                duration: json_str(&r, &["DURATION"]),
                mobile: mask_sensitive_value(&json_str(&r, &["MOBILE"]), include_sensitive),
                whatsapp_no: mask_sensitive_value(&json_str(&r, &["WhatsApp No"]), include_sensitive),
                email: mask_sensitive_value(&json_str(&r, &["EMAIL"]), include_sensitive),
                address: mask_sensitive_value(&json_str(&r, &["ADDRESS"]), include_sensitive),
                abha_id: mask_sensitive_value(&json_str(&r, &["ABHA ID"]), include_sensitive),
                religion: mask_sensitive_value(&json_str(&r, &["RELIGION"]), include_sensitive),
                mlc: mask_sensitive_value(&json_str(&r, &["MLC"]), include_sensitive),
                mlc_record_number: mask_sensitive_value(
                    &json_str(&r, &["MLC RECORD NUMBER"]),
                    include_sensitive,
                ),
            });
        }
        Ok(out)
    }

    /// Builds the live currently active inpatient list using MIS_Occ_Census_FO (opening) +
    /// date's admissions - date's discharges.
    pub async fn get_active_inpatients(
        &self,
        date_iso: &str,
        department: Option<&str>,
        ward: Option<&str>,
        patient_type: &str,
    ) -> AppResult<Vec<ActiveInpatientRow>> {
        let d = assert_iso_date(date_iso)?;
        let d_str = d.format("%Y-%m-%d").to_string();
        let z_id = assert_int_str(&self.zpatient_type_id, "zpatient_type_id")?;

        let pt_clause = match patient_type.trim().to_ascii_lowercase().as_str() {
            "all" => String::new(),
            "zpatient" => format!(" AND ip.iIP_pat_Type_id = {z_id}"),
            _ => format!(" AND ip.iIP_pat_Type_id <> {z_id}"),
        };

        let opening_sql = format!(
            "Use kmch_frontoffice; \
             SELECT c.cIPNo AS ip_no, c.iIPId AS ip_id, mp.iReg_No AS reg_no, \
               mp.cPat_Name AS patient_name, mp.cSex AS sex, md.cDept_Name AS department, \
               mw.cWard_Desc AS ward, mb.cBed_No AS bed_no, doc.cDocName AS doctor, \
               ip.iIP_pat_Type_id AS pat_type_id, \
               CASE WHEN ip.iIP_pat_Type_id = {z_id} THEN 'ZPATIENT' ELSE 'ORIGINAL' END AS classification, \
               CONVERT(varchar(19), ip.dIP_dt, 120) AS admission_dt \
             FROM MIS_Occ_Census_FO c \
             INNER JOIN IPStatisticsView_census ip ON ip.iip_id = c.iIPId \
             LEFT JOIN Mast_Patient mp ON mp.iPat_id = ip.iPat_id \
             LEFT JOIN Mast_Dept md ON md.iDept_id = ip.iDept_id \
             LEFT JOIN Mast_Ward mw ON mw.iWard_id = c.iWard_id \
             LEFT JOIN Mast_BedMaster mb ON mb.iBed_id = c.iAlloc_Bed_ID \
             LEFT JOIN Mast_Doctor doc ON doc.iDoc_id = c.iDoc_ID \
             WHERE CONVERT(date, c.dCDate) = DATEADD(day, -1, CONVERT(date, '{d_str}')){pt_clause} \
             ORDER BY md.cDept_Name, mw.cWard_Desc, mb.cBed_No"
        );

        let (opening_rows, adm_rows, dis_rows) = tokio::try_join!(
            self.client.run_query(&opening_sql),
            self.get_ip_movements(&d_str, &d_str, "0", "", "", "", "0", "0", patient_type, false),
            self.get_ip_movements(&d_str, &d_str, "1", "", "", "", "0", "0", patient_type, false)
        )?;

        let discharged_ips: HashSet<String> = dis_rows
            .into_iter()
            .map(|r| r.ip_no.trim().to_ascii_uppercase())
            .collect();

        let mut map: BTreeMap<String, ActiveInpatientRow> = BTreeMap::new();
        for r in opening_rows {
            let ip_no = json_str(&r, &["ip_no"]);
            if ip_no.is_empty() || discharged_ips.contains(&ip_no.to_ascii_uppercase()) {
                continue;
            }
            map.insert(
                ip_no.to_ascii_uppercase(),
                ActiveInpatientRow {
                    ip_no,
                    ip_id: json_str(&r, &["ip_id"]),
                    reg_no: json_str(&r, &["reg_no"]),
                    patient_name: strip_html(&json_str(&r, &["patient_name"])),
                    gender: json_str(&r, &["sex"]),
                    department: json_str(&r, &["department"]),
                    ward: json_str(&r, &["ward"]),
                    bed_no: json_str(&r, &["bed_no"]),
                    doctor: json_str(&r, &["doctor"]),
                    classification: json_str(&r, &["classification"]),
                    admission_date: his_dt_to_display(&json_str(&r, &["admission_dt"])),
                },
            );
        }

        for a in adm_rows {
            let key = a.ip_no.trim().to_ascii_uppercase();
            if key.is_empty() || discharged_ips.contains(&key) {
                continue;
            }
            map.entry(key).or_insert(ActiveInpatientRow {
                ip_no: a.ip_no,
                ip_id: String::new(),
                reg_no: a.reg_no,
                patient_name: a.patient_name,
                gender: a.gender,
                department: a.department,
                ward: a.ward,
                bed_no: a.bed_no,
                doctor: a.doctor,
                classification: a.classification,
                admission_date: a.admission_date,
            });
        }

        let dep_filter = department.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
        let ward_filter = ward.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());

        Ok(map
            .into_values()
            .filter(|r| {
                dep_filter
                    .as_ref()
                    .map(|df| r.department.to_ascii_lowercase().contains(df))
                    .unwrap_or(true)
                    && ward_filter
                        .as_ref()
                        .map(|wf| r.ward.to_ascii_lowercase().contains(wf))
                        .unwrap_or(true)
            })
            .collect())
    }

    pub async fn get_lab_orders(
        &self,
        from_iso: &str,
        to_iso: &str,
        reg_no: &str,
        ip_no: &str,
        pat_name: &str,
        scope: &str,
        dedup: bool,
    ) -> AppResult<Vec<LabOrderRecord>> {
        let from_d = assert_iso_date(from_iso)?;
        let to_d = assert_iso_date(to_iso)?;
        let max_days = if !reg_no.is_empty() || !ip_no.is_empty() { 90 } else { 7 };
        let (from_d, to_d) = clamp_date_range(from_d, to_d, max_days)?;
        let frm_mdy = iso_to_his_mdy(&from_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;
        let to_mdy = iso_to_his_mdy(&to_d.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;

        let clean_reg = sanitize_sql_text(reg_no, 24);
        let clean_ip = sanitize_sql_text(ip_no, 24);
        let clean_name = sanitize_sql_text(pat_name, 40);

        let sql = format!(
            "Use KMCH_Lab EXEC LabTestResultHistoryQB \
             @FromDate='{frm_mdy} 00:00', @ToDate='{to_mdy} 23:59', \
             @RegNo='{clean_reg}', @RequestNo='', @IPNO='{clean_ip}', @BillNo='', \
             @PatName='{clean_name}', @BedNo='', @Dept='', @Doc='0', @Proc='0', \
             @PatCategory='1,2,3', @Status='0', @bDiscaintimation='1', @PatType='0', @Result='1'"
        );
        let raw = self.client.run_query(&sql).await?;

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let scope_low = scope.trim().to_ascii_lowercase();

        for r in raw {
            let raw_scope = json_str(&r, &["IP/OP/OT"]);
            let (kind, parsed_ip) = classify_lab_scope(&raw_scope);
            if scope_low == "op" && kind != "OP" {
                continue;
            }
            if scope_low == "ip" && kind != "IP" {
                continue;
            }
            let req_html = json_str(&r, &["REQ NO"]);
            let proc_name = json_str(&r, &["PROCEDURE"]);
            let link = extract_order_link(
                self.client.base_url(),
                if !req_html.is_empty() { &req_html } else { &proc_name },
            );
            let p_name = strip_html(&json_str(&r, &["PATIENT NAME"]))
                .trim_end_matches(',')
                .trim()
                .to_string();
            let doc = json_str(&r, &["ORDERING DOCTOR"]);

            if dedup {
                if let Some(ref oid) = link.order_id {
                    let key = format!("{}|{}|{}", p_name.to_ascii_uppercase(), doc.to_ascii_uppercase(), oid);
                    if !seen.insert(key) {
                        continue;
                    }
                }
            }

            let inline_res = strip_html(&json_str(&r, &["RESULT"]));
            let numeric_value = parse_numeric_value(&inline_res);

            let in_app_report_url = link.order_id.as_deref().map(|oid| {
                format!("/api/v1/reports/lab/{oid}?is_culture={}", link.is_culture)
            });
            out.push(LabOrderRecord {
                reg_no: json_str(&r, &["REG No"]),
                scope: kind.to_string(),
                ip_no: parsed_ip,
                order_id: link.order_id,
                is_culture: link.is_culture,
                report_url: in_app_report_url,
                patient_name: p_name,
                age_gender: json_str(&r, &["AGE / GENDER"]),
                patient_type: json_str(&r, &["PATIENT TYPE"]),
                procedure_name: strip_html(&proc_name),
                numeric_value,
                inline_result: inline_res,
                status: json_str(&r, &["STATUS"]),
                request_date: json_str(&r, &["REQUEST DATE"]),
                completed_date: json_str(&r, &["COMPLETED DATE"]),
                ordering_doctor: doc,
                ordering_department: json_str(&r, &["ORDERING DEPARTMENT"]),
                ward: json_str(&r, &["WARD"]),
                bed_no: json_str(&r, &["BED NO"]),
            });
        }
        Ok(out)
    }

    /// Fetches detailed lab analytes directly from BB15SE QueryBuilder (`EMR_Order_Dtl ->
    /// Task_List_Dtl -> Proc_Result -> Mast_Proc`) with zero HIS login required! Falls back
    /// to cookie-authenticated HTML scraping only if configured and SQL returns empty.
    pub async fn get_detailed_lab_report(&self, order_id: &str, is_culture: bool) -> AppResult<DetailedLabReport> {
        let oid = assert_int_str(order_id, "order_id")?;
        let report_url = format!("/api/v1/reports/lab/{oid}?is_culture={is_culture}");

        let sql = format!(
            "Use KMCH_Lab; \
             SELECT \
               ISNULL(mp.cProc_Name, '') AS test_name, \
               ISNULL(md.cDept_Name, '') AS section_name, \
               pr.iResult_val AS num_val, \
               ISNULL(pr.cNumericResult_Prefix, '') AS num_prefix, \
               ISNULL(pr.cResult_Descriptive, '') AS desc_val, \
               ISNULL(pr.cUOM, '') AS uom, \
               pr.iProc_Low_Val AS low_val, \
               pr.iProc_High_Val AS high_val, \
               CONVERT(varchar(19), pr.dCreate_dt, 120) AS result_dt \
             FROM kmch_frontoffice.dbo.EMR_Order_Dtl d \
             INNER JOIN KMCH_Lab.dbo.Task_List_Dtl t ON t.iEMR_Order_Dtl_id = d.iEMR_Order_Dtl_id \
             INNER JOIN KMCH_Lab.dbo.Proc_Result pr ON pr.iTask_List_Dtl_id = t.iTask_list_Dtl_id \
             LEFT JOIN KMCH_Lab.dbo.Mast_Proc mp ON mp.iProc_id = t.iProc_id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_Dept md ON md.iDept_id = mp.iParent_id \
             WHERE d.iEMR_Order_id = {oid} AND pr.bActive = 1 \
             ORDER BY pr.dCreate_dt ASC"
        );

        let mut analytes = Vec::new();
        if let Ok(rows) = self.client.run_query(&sql).await {
            for r in rows {
                let test = strip_html(&json_str(&r, &["test_name"]));
                if test.is_empty() {
                    continue;
                }
                let prefix = json_str(&r, &["num_prefix"]);
                let num_opt = r.get("num_val").and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                });
                let desc = strip_html(&json_str(&r, &["desc_val"]));
                let value = if let Some(n) = num_opt {
                    let formatted = if (n.fract()).abs() < 1e-9 {
                        format!("{}", n as i64)
                    } else {
                        let s = format!("{n:.3}");
                        s.trim_end_matches('0').trim_end_matches('.').to_string()
                    };
                    if !prefix.is_empty() {
                        format!("{prefix} {formatted}")
                    } else {
                        formatted
                    }
                } else if !desc.is_empty() {
                    desc
                } else {
                    continue;
                };

                let uom = json_str(&r, &["uom"]);
                let low = r.get("low_val").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let high = r.get("high_val").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let has_range = high > 0.0 || low > 0.0;
                let reference_range = if has_range {
                    if uom.is_empty() {
                        format!("{low} - {high}")
                    } else {
                        format!("{low} - {high} {uom}")
                    }
                } else {
                    String::new()
                };
                let flag = if has_range {
                    num_opt.map(|n| {
                        if n < low {
                            "low".to_string()
                        } else if n > high {
                            "high".to_string()
                        } else {
                            "normal".to_string()
                        }
                    })
                } else {
                    None
                };

                analytes.push(LabAnalyteValue {
                    section: json_str(&r, &["section_name"]),
                    test,
                    numeric_value: num_opt.or_else(|| parse_numeric_value(&value)),
                    value,
                    unit: if uom.is_empty() { None } else { Some(uom) },
                    reference_range,
                    flag,
                    order_id: Some(oid.clone()),
                    result_date: his_dt_to_display(&json_str(&r, &["result_dt"])),
                    patient_name: None,
                    uhid: None,
                    ip_no: None,
                    department: None,
                    scope: None,
                });
            }
        }

        if !analytes.is_empty() {
            return Ok(DetailedLabReport {
                order_id: oid,
                is_culture,
                report_url,
                status: "Available".to_string(),
                analytes,
                culture_notes: Vec::new(),
            });
        }

        // Optional fallback to authenticated HTML print view only when credentials are configured.
        if self.client.has_his_credentials() {
            let mut r = self.client.fetch_parsed_lab_report(&oid, is_culture).await?;
            r.report_url = report_url;
            return Ok(r);
        }

        Ok(DetailedLabReport {
            order_id: oid,
            is_culture,
            report_url,
            status: "Pending".to_string(),
            analytes: Vec::new(),
            culture_notes: Vec::new(),
        })
    }

    /// Searches lab results strictly via zero-login BB15SE QueryBuilder (Proc_Result join)
    /// supporting numeric min/max thresholds, high/low/abnormal/normal flags, and qualitative values.
    pub async fn search_lab_results(
        &self,
        test: &str,
        patient: Option<&str>,
        ip_no: Option<&str>,
        from_iso: Option<&str>,
        to_iso: Option<&str>,
        min: Option<f64>,
        max: Option<f64>,
        status: Option<&str>,
        value_match: Option<&str>,
    ) -> AppResult<Value> {
        let today = ist_today();
        let to_final = to_iso
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| today.format("%Y-%m-%d").to_string());
        let from_final = from_iso
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let days_back = if patient.is_some() || ip_no.is_some() { 30 } else { 1 };
                (today - Duration::days(days_back)).format("%Y-%m-%d").to_string()
            });

        let from_d = assert_iso_date(&from_final)?;
        let to_d = assert_iso_date(&to_final)?;
        let max_days = if patient.is_some() || ip_no.is_some() { 366 } else { 7 };
        let (from_d, to_d) = clamp_date_range(from_d, to_d, max_days)?;

        let clean_test = sanitize_sql_text(test, 50);
        // Strip leading "serum " so "serum creatinine" matches "CREATININE" / "S. Creatinine".
        let core_test = clean_test
            .split_whitespace()
            .filter(|w| !w.eq_ignore_ascii_case("serum") && w.len() >= 2)
            .collect::<Vec<_>>()
            .join(" ");
        let search_tok = if core_test.is_empty() { clean_test.clone() } else { core_test };

        let to_next = to_d + Duration::days(1);
        let mut filters = vec![
            "pr.bActive = 1".to_string(),
            format!(
                "pr.dCreate_dt >= CONVERT(datetime, '{} 00:00:00') AND pr.dCreate_dt < CONVERT(datetime, '{} 00:00:00')",
                from_d.format("%Y-%m-%d"),
                to_next.format("%Y-%m-%d")
            ),
            format!("mp.cProc_Name LIKE '%{search_tok}%'"),
        ];

        if let Some(m) = min {
            if m.is_finite() {
                filters.push(format!("TRY_CAST(pr.iResult_val AS float) > {m}"));
            }
        }
        if let Some(m) = max {
            if m.is_finite() {
                filters.push(format!("TRY_CAST(pr.iResult_val AS float) < {m}"));
            }
        }
        if let Some(v) = value_match.map(str::trim).filter(|s| !s.is_empty()) {
            let cv = sanitize_sql_text(v, 30);
            filters.push(format!("pr.cResult_Descriptive LIKE '%{cv}%'"));
        }
        if let Some(st) = status.map(|s| s.trim().to_ascii_lowercase()) {
            match st.as_str() {
                "high" => filters.push("pr.iProc_High_Val > 0 AND TRY_CAST(pr.iResult_val AS float) > pr.iProc_High_Val".into()),
                "low" => filters.push("pr.iProc_Low_Val > 0 AND TRY_CAST(pr.iResult_val AS float) < pr.iProc_Low_Val".into()),
                "abnormal" => filters.push("((pr.iProc_High_Val > 0 AND TRY_CAST(pr.iResult_val AS float) > pr.iProc_High_Val) OR (pr.iProc_Low_Val > 0 AND TRY_CAST(pr.iResult_val AS float) < pr.iProc_Low_Val))".into()),
                "normal" => filters.push("pr.iProc_High_Val > 0 AND TRY_CAST(pr.iResult_val AS float) BETWEEN pr.iProc_Low_Val AND pr.iProc_High_Val".into()),
                _ => {}
            }
        }
        if let Some(p) = patient.map(str::trim).filter(|s| !s.is_empty()) {
            let cp = sanitize_sql_text(p, 40);
            if looks_like_digits(p) {
                filters.push(format!("CAST(pat.iReg_No AS varchar(30)) = '{cp}'"));
            } else {
                filters.push(format!("pat.cPat_Name LIKE '%{cp}%'"));
            }
        }
        if let Some(ip) = ip_no.map(str::trim).filter(|s| !s.is_empty()) {
            let cip = sanitize_ip_no(ip)?;
            filters.push(format!("ip.iIP_Reg_No = '{cip}'"));
        }

        let sql = format!(
            "Use KMCH_Lab; \
             SELECT TOP 60 \
               CAST(d.iEMR_Order_id AS varchar(24)) AS order_id, \
               ISNULL(mp.cProc_Name, '') AS test_name, \
               pr.iResult_val AS num_val, \
               ISNULL(pr.cNumericResult_Prefix, '') AS num_prefix, \
               ISNULL(pr.cResult_Descriptive, '') AS desc_val, \
               ISNULL(pr.cUOM, '') AS uom, \
               pr.iProc_Low_Val AS low_val, \
               pr.iProc_High_Val AS high_val, \
               CONVERT(varchar(19), pr.dCreate_dt, 120) AS result_dt, \
               ISNULL(pat.cPat_Name, '') AS patient_name, \
               ISNULL(CAST(pat.iReg_No AS varchar(30)), '') AS uhid, \
               ISNULL(ip.iIP_Reg_No, '') AS ip_no, \
               ISNULL(dept.cDept_Name, '') AS department \
             FROM KMCH_Lab.dbo.Proc_Result pr \
             INNER JOIN KMCH_Lab.dbo.Task_List_Dtl t ON t.iTask_list_Dtl_id = pr.iTask_List_Dtl_id \
             INNER JOIN KMCH_Lab.dbo.Mast_Proc mp ON mp.iProc_id = t.iProc_id \
             INNER JOIN kmch_frontoffice.dbo.EMR_Order_Dtl d ON d.iEMR_Order_Dtl_id = t.iEMR_Order_Dtl_id \
             INNER JOIN kmch_frontoffice.dbo.EMR_Orders o ON o.iEMR_Order_id = d.iEMR_Order_id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_Patient pat ON pat.iPat_id = o.iPat_id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_IP_Admission ip ON ip.iIP_id = o.iIP_id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_Dept dept ON dept.iDept_id = ip.iDept_id \
             WHERE {} \
             ORDER BY pr.dCreate_dt DESC",
            filters.join(" AND ")
        );

        let mut results: Vec<LabAnalyteValue> = Vec::new();
        let query_ok = self.client.run_query(&sql).await;
        if let Ok(rows) = query_ok {
            for r in rows {
                let num_opt = r.get("num_val").and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                });
                let desc = strip_html(&json_str(&r, &["desc_val"]));
                let prefix = json_str(&r, &["num_prefix"]);
                let value = if let Some(n) = num_opt {
                    let s = if (n.fract()).abs() < 1e-9 {
                        format!("{}", n as i64)
                    } else {
                        format!("{n:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
                    };
                    if !prefix.is_empty() { format!("{prefix} {s}") } else { s }
                } else {
                    desc
                };
                if value.is_empty() {
                    continue;
                }
                let uom = json_str(&r, &["uom"]);
                let low = r.get("low_val").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let high = r.get("high_val").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let has_range = high > 0.0 || low > 0.0;
                let reference_range = if has_range {
                    if uom.is_empty() { format!("{low} - {high}") } else { format!("{low} - {high} {uom}") }
                } else {
                    String::new()
                };
                let flag = if has_range {
                    num_opt.map(|n| {
                        if n < low { "low".to_string() } else if n > high { "high".to_string() } else { "normal".to_string() }
                    })
                } else {
                    None
                };
                let ip_s = json_str(&r, &["ip_no"]);
                let scope_s = if ip_s.is_empty() { "OP" } else { "IP" };
                results.push(LabAnalyteValue {
                    section: String::new(),
                    test: strip_html(&json_str(&r, &["test_name"])),
                    numeric_value: num_opt,
                    value,
                    unit: if uom.is_empty() { None } else { Some(uom) },
                    reference_range,
                    flag,
                    order_id: Some(json_str(&r, &["order_id"])).filter(|s| !s.is_empty()),
                    result_date: his_dt_to_display(&json_str(&r, &["result_dt"])),
                    patient_name: Some(strip_html(&json_str(&r, &["patient_name"]))).filter(|s| !s.is_empty()),
                    uhid: Some(json_str(&r, &["uhid"])).filter(|s| !s.is_empty()),
                    ip_no: if ip_s.is_empty() { None } else { Some(ip_s) },
                    department: Some(json_str(&r, &["department"])).filter(|s| !s.is_empty()),
                    scope: Some(scope_s.into()),
                });
            }
        }

        // Fallback to LabTestResultHistoryQB inline results if EMR_Orders join returned error/empty.
        if results.is_empty() {
            let mut reg_arg = "";
            let mut name_arg = "";
            if let Some(p) = patient.filter(|s| !s.trim().is_empty()) {
                if looks_like_digits(p) { reg_arg = p.trim(); } else { name_arg = p.trim(); }
            }
            if let Ok(orders) = self
                .get_lab_orders(&from_final, &to_final, reg_arg, ip_no.unwrap_or(""), name_arg, "all", false)
                .await
            {
                let tok_low = search_tok.to_ascii_lowercase();
                for o in orders {
                    if !o.procedure_name.to_ascii_lowercase().contains(&tok_low) || o.inline_result.is_empty() {
                        continue;
                    }
                    let num = o.numeric_value;
                    if let Some(m) = min {
                        if !num.map(|n| n > m).unwrap_or(false) { continue; }
                    }
                    if let Some(m) = max {
                        if !num.map(|n| n < m).unwrap_or(false) { continue; }
                    }
                    if let Some(v) = value_match.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
                        if !o.inline_result.to_ascii_lowercase().contains(&v) { continue; }
                    }
                    results.push(LabAnalyteValue {
                        section: o.ordering_department.clone(),
                        test: o.procedure_name,
                        value: o.inline_result,
                        numeric_value: num,
                        reference_range: String::new(),
                        unit: None,
                        flag: None,
                        order_id: o.order_id,
                        result_date: if !o.completed_date.is_empty() { o.completed_date } else { o.request_date },
                        patient_name: Some(o.patient_name),
                        uhid: Some(o.reg_no),
                        ip_no: o.ip_no,
                        department: Some(o.ordering_department),
                        scope: Some(o.scope),
                    });
                }
            }
        }

        let note = if results.is_empty() {
            format!("No matching lab results found for '{test}' in {from_final}..{to_final}.")
        } else {
            format!("Found {} matching lab result row(s) for '{test}' directly via AOSTA HIS QueryBuilder (no login required).", results.len())
        };

        Ok(json!({
            "query": {
                "test": test,
                "from": from_final,
                "to": to_final,
                "min": min,
                "max": max,
                "status": status,
                "value": value_match
            },
            "source": "AOSTA HIS QueryBuilder (no login required)",
            "note": note,
            "results": results.into_iter().take(60).collect::<Vec<_>>()
        }))
    }

    pub async fn get_discharge_summaries(
        &self,
        identifier: &str,
        ip_no_opt: Option<&str>,
    ) -> AppResult<Vec<DischargeSummaryRecord>> {
        let target_ip = if let Some(ip) = ip_no_opt.filter(|s| !s.trim().is_empty()) {
            Some(sanitize_ip_no(ip)?)
        } else if looks_like_ip_no(identifier) {
            Some(sanitize_ip_no(identifier)?)
        } else {
            None
        };

        let where_clause = if let Some(ref ip) = target_ip {
            format!("ip.iIP_Reg_No = '{ip}'")
        } else if looks_like_digits(identifier) {
            let reg = assert_int_str(identifier, "uhid")?;
            format!("mp.iReg_No = '{reg}'")
        } else {
            let clean = sanitize_sql_text(identifier, 40);
            format!("mp.cPat_Name LIKE '%{clean}%'")
        };

        let sql = format!(
            "Use kmch_frontoffice; \
             SELECT TOP 10 \
               ip.iIP_id, ip.iIP_Reg_No AS ip_no, mp.iReg_No AS reg_no, mp.cPat_Name AS patient_name, \
               CONVERT(varchar(19), ip.dIP_dt, 120) AS admission_dt, \
               CONVERT(varchar(19), s.dDisChrg_dt, 120) AS discharge_dt, \
               s.bSign AS is_signed, CONVERT(varchar(19), s.dSign_Dt, 120) AS signed_dt, \
               s.cFinal_Diag AS final_diagnosis, s.cMajor_Proce AS major_procedure, \
               s.cMeds AS medications, s.cSummary AS summary_html, \
               CONVERT(varchar(19), s.bReview_dt, 120) AS review_dt, \
               s.iHeight, s.iWeight \
             FROM Mast_Dis_Summary s \
             INNER JOIN Mast_IP_Admission ip ON ip.iIP_id = s.iIP_id \
             INNER JOIN Mast_Patient mp ON mp.iPat_id = ip.iPat_id \
             WHERE s.bActive = 1 AND {where_clause} \
             ORDER BY s.dDisChrg_dt DESC"
        );

        let rows = self.client.run_query(&sql).await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let ip_id = json_str(&r, &["iIP_id"]);
                let raw_html = json_str(&r, &["summary_html"]);
                let sanitized = if raw_html.is_empty() {
                    String::new()
                } else {
                    sanitize_discharge_html(&raw_html)
                };
                let text = strip_html(&sanitized);
                DischargeSummaryRecord {
                    preview_url: format!("/api/v1/reports/discharge/{ip_id}"),
                    summary_available: !text.is_empty(),
                    ip_id,
                    ip_no: json_str(&r, &["ip_no"]),
                    reg_no: json_str(&r, &["reg_no"]),
                    patient_name: strip_html(&json_str(&r, &["patient_name"])),
                    admission_date: his_dt_to_display(&json_str(&r, &["admission_dt"])),
                    discharge_date: his_dt_to_display(&json_str(&r, &["discharge_dt"])),
                    is_signed: json_i64(&r, &["is_signed"]) == 1,
                    signed_date: his_dt_to_display(&json_str(&r, &["signed_dt"])),
                    final_diagnosis: strip_html(&json_str(&r, &["final_diagnosis"])),
                    major_procedure: strip_html(&json_str(&r, &["major_procedure"])),
                    medications: strip_html(&json_str(&r, &["medications"])),
                    summary_html_sanitized: sanitized,
                    summary_text: text.chars().take(6000).collect(),
                    height: json_str(&r, &["iHeight"]),
                    weight: json_str(&r, &["iWeight"]),
                    review_date: his_dt_to_display(&json_str(&r, &["review_dt"])),
                }
            })
            .collect())
    }

    /// Searches across OP visits, IP admissions/active snapshot, and Mast_Patient.
    pub async fn find_patient(
        &self,
        query: &str,
        date_opt: Option<&str>,
    ) -> AppResult<Vec<PatientMatch>> {
        let q = query.trim();
        if q.is_empty() {
            return Err(AppError::Validation("Please provide a patient name, UHID, or IP number.".into()));
        }
        let today = ist_today();
        let ref_date = if let Some(ds) = date_opt.filter(|s| !s.trim().is_empty()) {
            assert_iso_date(ds)?
        } else {
            today
        };
        let from_30 = (ref_date - Duration::days(30)).format("%Y-%m-%d").to_string();
        let ref_s = ref_date.format("%Y-%m-%d").to_string();

        let mut matches: HashMap<String, PatientMatch> = HashMap::new();

        // 1. Direct Mast_Patient / IP lookup by UHID, IP NO, partial name, or mobile.
        let clean = sanitize_sql_text(q, 40);
        let mp_where = if looks_like_ip_no(q) {
            let ip = sanitize_ip_no(q)?;
            format!(
                "mp.iPat_id IN (SELECT iPat_id FROM Mast_IP_Admission WHERE iIP_Reg_No = '{ip}')"
            )
        } else if looks_like_digits(q) {
            format!(
                "(CAST(mp.iReg_No AS varchar(30)) = '{clean}' OR mp.cWhatsApp_No LIKE '%{clean}%' OR mp.cRelation_Mobile_No LIKE '%{clean}%')"
            )
        } else {
            format!("mp.cPat_Name LIKE '%{clean}%'")
        };

        // Fetch TOP 100 candidates before classifying so recent ZPATIENT rows do not push out
        // real ORIGINAL patients on common names like "Kumar". Mark ZPATIENT only when the patient
        // has ZPATIENT admissions and NO active ORIGINAL admissions.
        let mp_sql = format!(
            "Use kmch_frontoffice; \
             SELECT x.iPat_id, x.iReg_No, x.cPat_Name, x.cSex, x.abha_id, \
               CASE WHEN ( \
                      EXISTS (SELECT 1 FROM Mast_IP_Admission i WHERE i.iPat_id = x.iPat_id AND i.bActive = 1 AND i.iIP_Pat_Type_Id = {z_id}) \
                      OR EXISTS (SELECT 1 FROM Mast_OP_Admission o WHERE o.iPat_id = x.iPat_id AND o.bActive = 1 AND o.iOP_Pat_Type_Id = {z_id}) \
                    ) AND NOT ( \
                      EXISTS (SELECT 1 FROM Mast_IP_Admission i WHERE i.iPat_id = x.iPat_id AND i.bActive = 1 AND i.iIP_Pat_Type_Id <> {z_id}) \
                      OR EXISTS (SELECT 1 FROM Mast_OP_Admission o WHERE o.iPat_id = x.iPat_id AND o.bActive = 1 AND o.iOP_Pat_Type_Id <> {z_id}) \
                    ) \
                    THEN 'ZPATIENT' ELSE 'ORIGINAL' END AS sql_cls \
             FROM ( \
               SELECT TOP 100 mp.iPat_id, mp.iReg_No, mp.cPat_Name, mp.cSex, ISNULL(mp.cABHAId, '') AS abha_id \
               FROM Mast_Patient mp \
               WHERE {mp_where} \
               ORDER BY mp.iPat_id DESC \
             ) x \
             ORDER BY sql_cls ASC, x.iPat_id DESC",
            z_id = assert_int_str(&self.zpatient_type_id, "zpatient_type_id")?
        );
        if let Ok(rows) = self.client.run_query(&mp_sql).await {
            for r in rows {
                let uhid = json_str(&r, &["iReg_No"]);
                if uhid.is_empty() {
                    continue;
                }
                let cls = json_str(&r, &["sql_cls"]);
                matches.insert(
                    uhid.clone(),
                    PatientMatch {
                        patient_name: strip_html(&json_str(&r, &["cPat_Name"])),
                        uhid,
                        pat_id: Some(json_str(&r, &["iPat_id"])).filter(|s| !s.is_empty()),
                        ip_numbers: Vec::new(),
                        matching_reason: if looks_like_ip_no(q) {
                            "Matched IP number".into()
                        } else if looks_like_digits(q) {
                            "Matched UHID / phone".into()
                        } else {
                            "Matched patient name".into()
                        },
                        patient_type: if cls == "ZPATIENT" { "ZPATIENT".into() } else { "Original".into() },
                        classification: if cls == "ZPATIENT" { "ZPATIENT".into() } else { "ORIGINAL".into() },
                        department: String::new(),
                        doctor: String::new(),
                        op_visit_count: 0,
                        ip_admission_count: 0,
                        currently_admitted: false,
                        ward: None,
                        bed_no: None,
                    },
                );
            }
        }

        // 2. Fast IP lookup if IP number provided (no SQL).
        if looks_like_ip_no(q) {
            let ip = sanitize_ip_no(q)?;
            if let Ok(rows) = self.client.fn_pat_dtl(&ip).await {
                for r in rows {
                    let uhid = json_str(&r, &["iReg_No"]);
                    if uhid.is_empty() {
                        continue;
                    }
                    let discharge_dt = json_str(&r, &["DischargeDate"]);
                    let entry = matches.entry(uhid.clone()).or_insert_with(|| PatientMatch {
                        patient_name: strip_html(&json_str(&r, &["PatName"])),
                        uhid,
                        pat_id: Some(json_str(&r, &["iPat_id"])).filter(|s| !s.is_empty()),
                        ip_numbers: Vec::new(),
                        matching_reason: "Matched IP number".into(),
                        patient_type: "Unknown".into(),
                        classification: "ORIGINAL".into(),
                        department: String::new(),
                        doctor: json_str(&r, &["cAdmit_DocName"]),
                        op_visit_count: 0,
                        ip_admission_count: 1,
                        currently_admitted: discharge_dt.is_empty(),
                        ward: Some(json_str(&r, &["BedNoWard"])).filter(|s| !s.is_empty()),
                        bed_no: None,
                    });
                    if !entry.ip_numbers.contains(&ip) {
                        entry.ip_numbers.push(ip.clone());
                    }
                    entry.currently_admitted = discharge_dt.is_empty();
                    entry.doctor = json_str(&r, &["cAdmit_DocName"]);
                }
            }
        }

        // 3. Enrich from recent OP & IP movements (30 days).
        // Skip the all-patient OP movement scan for IP-number lookups (no reg/name filter).
        let is_ip_query = looks_like_ip_no(q);
        let reg_q = if looks_like_digits(q) { q } else { "" };
        let ip_q = if is_ip_query { q } else { "" };
        let name_q = if reg_q.is_empty() && ip_q.is_empty() { q } else { "" };

        if !(is_ip_query) && (!reg_q.is_empty() || !name_q.is_empty()) {
            if let Ok(op_rows) = self
                .get_op_visits(&from_30, &ref_s, reg_q, name_q, "0", "all", false)
                .await
            {
            for v in op_rows {
                if v.reg_no.is_empty() {
                    continue;
                }
                let entry = matches.entry(v.reg_no.clone()).or_insert_with(|| PatientMatch {
                    patient_name: v.name.clone(),
                    uhid: v.reg_no.clone(),
                    pat_id: None,
                    ip_numbers: Vec::new(),
                    matching_reason: "Matched OP visit history".into(),
                    patient_type: v.patient_type.clone(),
                    classification: v.classification.clone(),
                    department: v.department.clone(),
                    doctor: v.doctor.clone(),
                    op_visit_count: 0,
                    ip_admission_count: 0,
                    currently_admitted: false,
                    ward: None,
                    bed_no: None,
                });
                entry.op_visit_count += 1;
                entry.patient_type = v.patient_type;
                entry.classification = v.classification;
                if entry.department.is_empty() {
                    entry.department = v.department;
                }
                if entry.doctor.is_empty() {
                    entry.doctor = v.doctor;
                }
            }
            }
        }

        if let Ok(ip_rows) = self
            .get_ip_movements(&from_30, &ref_s, "0", reg_q, ip_q, name_q, "0", "0", "all", false)
            .await
        {
            for a in ip_rows {
                if a.reg_no.is_empty() {
                    continue;
                }
                let entry = matches.entry(a.reg_no.clone()).or_insert_with(|| PatientMatch {
                    patient_name: a.patient_name.clone(),
                    uhid: a.reg_no.clone(),
                    pat_id: a.pat_id.clone(),
                    ip_numbers: Vec::new(),
                    matching_reason: "Matched IP admission".into(),
                    patient_type: a.patient_type.clone(),
                    classification: a.classification.clone(),
                    department: a.department.clone(),
                    doctor: a.doctor.clone(),
                    op_visit_count: 0,
                    ip_admission_count: 0,
                    currently_admitted: false,
                    ward: Some(a.ward.clone()).filter(|s| !s.is_empty()),
                    bed_no: Some(a.bed_no.clone()).filter(|s| !s.is_empty()),
                });
                if !a.ip_no.is_empty() && !entry.ip_numbers.contains(&a.ip_no) {
                    entry.ip_numbers.push(a.ip_no.clone());
                }
                entry.ip_admission_count += 1;
                entry.patient_type = a.patient_type;
                entry.classification = a.classification;
                if entry.department.is_empty() {
                    entry.department = a.department;
                }
                if entry.ward.is_none() && !a.ward.is_empty() {
                    entry.ward = Some(a.ward);
                }
                if entry.bed_no.is_none() && !a.bed_no.is_empty() {
                    entry.bed_no = Some(a.bed_no);
                }
            }
        }

        // 4. Verify live active status against today's active inpatient list.
        if let Ok(active_list) = self.get_active_inpatients(&ref_s, None, None, "all").await {
            let active_by_reg: HashMap<String, &ActiveInpatientRow> = active_list
                .iter()
                .map(|r| (r.reg_no.clone(), r))
                .collect();
            for entry in matches.values_mut() {
                if let Some(act) = active_by_reg.get(&entry.uhid) {
                    entry.currently_admitted = true;
                    entry.ward = Some(act.ward.clone()).filter(|s| !s.is_empty());
                    entry.bed_no = Some(act.bed_no.clone()).filter(|s| !s.is_empty());
                    if !entry.ip_numbers.contains(&act.ip_no) {
                        entry.ip_numbers.push(act.ip_no.clone());
                    }
                }
            }
        }

        let mut list: Vec<PatientMatch> = matches.into_values().collect();
        // High-priority ordering: ORIGINAL strictly before ZPATIENT, then currently admitted, then visit counts.
        list.sort_by(|a, b| {
            let az = a.classification == "ZPATIENT";
            let bz = b.classification == "ZPATIENT";
            az.cmp(&bz)
                .then_with(|| b.currently_admitted.cmp(&a.currently_admitted))
                .then_with(|| (b.ip_admission_count + b.op_visit_count).cmp(&(a.ip_admission_count + a.op_visit_count)))
                .then_with(|| a.patient_name.cmp(&b.patient_name))
        });
        list.truncate(25);
        Ok(list)
    }

    pub async fn get_patient_profile(
        &self,
        identifier: &str,
        date_opt: Option<&str>,
        include_sensitive: bool,
        include_labs: bool,
        include_discharge: bool,
    ) -> AppResult<PatientProfile> {
        let matches = self.find_patient(identifier, date_opt).await?;
        if matches.is_empty() {
            return Err(AppError::His {
                code: "PATIENT_NOT_FOUND".into(),
                message: format!("No matching patient record found for '{identifier}'."),
            });
        }

        // Exact UHID or IP match takes priority; otherwise prefer ORIGINAL over ZPATIENT if unique ORIGINAL exists.
        let id_clean = identifier.trim();
        let orig_matches: Vec<&PatientMatch> = matches
            .iter()
            .filter(|m| m.classification != "ZPATIENT")
            .collect();
        let chosen = if let Some(exact) = matches.iter().find(|m| {
            m.uhid.eq_ignore_ascii_case(id_clean)
                || m.ip_numbers.iter().any(|ip| ip.eq_ignore_ascii_case(id_clean))
        }) {
            exact.clone()
        } else if orig_matches.len() == 1 {
            orig_matches[0].clone()
        } else if matches.len() == 1 {
            matches[0].clone()
        } else {
            let shown = if orig_matches.len() > 1 { orig_matches.len() } else { matches.len() };
            return Err(AppError::Conflict(format!(
                "Multiple patients ({shown}) matched '{identifier}'. Please specify a UHID or IP number."
            )));
        };

        let today = ist_today();
        let to_s = today.format("%Y-%m-%d").to_string();
        let from_180 = (today - Duration::days(180)).format("%Y-%m-%d").to_string();
        let from_30 = (today - Duration::days(30)).format("%Y-%m-%d").to_string();

        let (op_history, ip_adm, ip_dis) = tokio::try_join!(
            self.get_op_visits(&from_180, &to_s, &chosen.uhid, "", "0", "all", include_sensitive),
            self.get_ip_movements(&from_180, &to_s, "0", &chosen.uhid, "", "", "0", "0", "all", include_sensitive),
            self.get_ip_movements(&from_180, &to_s, "1", &chosen.uhid, "", "", "0", "0", "all", include_sensitive)
        )?;

        let mut ip_map: BTreeMap<String, IpAdmissionRecord> = BTreeMap::new();
        for a in ip_adm {
            ip_map.insert(a.ip_no.clone(), a);
        }
        for d in ip_dis {
            ip_map.insert(d.ip_no.clone(), d);
        }
        let ip_history: Vec<IpAdmissionRecord> = ip_map.into_values().collect();

        let active_admission = if chosen.currently_admitted {
            ip_history
                .iter()
                .find(|r| r.status == "Admitted")
                .cloned()
                .or_else(|| {
                    chosen.ip_numbers.last().map(|ip_no| IpAdmissionRecord {
                        reg_no: chosen.uhid.clone(),
                        ip_no: ip_no.clone(),
                        pat_id: chosen.pat_id.clone(),
                        patient_name: chosen.patient_name.clone(),
                        age: String::new(),
                        gender: String::new(),
                        patient_type: chosen.patient_type.clone(),
                        classification: chosen.classification.clone(),
                        admission_date: String::new(),
                        discharge_date: String::new(),
                        discharge_type: String::new(),
                        status: "Admitted".into(),
                        department: chosen.department.clone(),
                        ward: chosen.ward.clone().unwrap_or_default(),
                        bed_no: chosen.bed_no.clone().unwrap_or_default(),
                        floor: String::new(),
                        doctor: chosen.doctor.clone(),
                        secondary_doctor: String::new(),
                        ip_diagnosis: String::new(),
                        duration: String::new(),
                        mobile: String::new(),
                        whatsapp_no: String::new(),
                        email: String::new(),
                        address: String::new(),
                        abha_id: String::new(),
                        religion: String::new(),
                        mlc: String::new(),
                        mlc_record_number: String::new(),
                    })
                })
        } else {
            None
        };

        let lab_orders = if include_labs {
            self.get_lab_orders(&from_30, &to_s, &chosen.uhid, "", "", "all", true)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let discharge_summaries = if include_discharge {
            self.get_discharge_summaries(&chosen.uhid, None)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        // Directly read authoritative Mast_Patient demographics (ABHA ID, relation, relation name, mobile/WA, DOB, etc.)
        let mp_row: Option<Value> = if looks_like_digits(&chosen.uhid) {
            let reg_clean = assert_int_str(&chosen.uhid, "uhid").unwrap_or_default();
            let mp_q = format!(
                "Use kmch_frontoffice; \
                 SELECT TOP 1 \
                   ISNULL(cABHAId, '') AS abha_id, \
                   CONVERT(varchar(19), dAbha_CreatedDt, 120) AS abha_created_dt, \
                   ISNULL(cRelation, '') AS relation, \
                   ISNULL(cRelationName, '') AS relation_name, \
                   ISNULL(cRelation_Mobile_No, '') AS relation_mobile_no, \
                   ISNULL(cWhatsApp_No, '') AS whatsapp_no, \
                   CONVERT(varchar(10), dDob, 120) AS dob, \
                   ISNULL(cMarital_St, '') AS marital_status, \
                   ISNULL(cMother_name, '') AS mother_name, \
                   ISNULL(cNationality, '') AS nationality, \
                   ISNULL(iAge, '') AS mp_age, \
                   ISNULL(cSex, '') AS mp_gender \
                 FROM Mast_Patient WHERE iReg_No = {reg_clean}"
            );
            self.client.run_query(&mp_q).await.ok().and_then(|v| v.into_iter().next())
        } else {
            None
        };

        let age = ip_history
            .first()
            .map(|r| r.age.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| op_history.first().map(|r| r.age.clone()).filter(|s| !s.is_empty()))
            .or_else(|| mp_row.as_ref().map(|r| json_str(r, &["mp_age"])).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "Not available".into());
        let gender = ip_history
            .first()
            .map(|r| r.gender.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| op_history.first().map(|r| r.gender.clone()).filter(|s| !s.is_empty()))
            .or_else(|| mp_row.as_ref().map(|r| json_str(r, &["mp_gender"])).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "Not available".into());

        let contact = if include_sensitive {
            let src_ip = ip_history.first();
            let src_op = op_history.first();
            let mp_get = |k: &str| {
                mp_row
                    .as_ref()
                    .map(|r| strip_html(&json_str(r, &[k])))
                    .filter(|s| !s.is_empty())
            };
            let pick = |ip_v: Option<&str>, op_v: Option<&str>, mp_k: &str| -> String {
                ip_v.map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "Restricted")
                    .map(String::from)
                    .or_else(|| mp_get(mp_k))
                    .or_else(|| {
                        op_v.map(str::trim)
                            .filter(|s| !s.is_empty() && *s != "Restricted")
                            .map(String::from)
                    })
                    .unwrap_or_else(|| "Not available".into())
            };
            let mobile = pick(
                src_ip.map(|r| r.mobile.as_str()),
                src_op.map(|r| r.mobile.as_str()),
                "relation_mobile_no",
            );
            let whatsapp_no = pick(
                src_ip.map(|r| r.whatsapp_no.as_str()),
                src_op.map(|r| r.whatsapp_no.as_str()),
                "whatsapp_no",
            );
            let email = pick(
                src_ip.map(|r| r.email.as_str()),
                src_op.map(|r| r.email.as_str()),
                "",
            );
            let address = pick(
                src_ip.map(|r| r.address.as_str()),
                src_op.map(|r| r.address.as_str()),
                "",
            );
            let abha_id = pick(
                src_ip.map(|r| r.abha_id.as_str()),
                None,
                "abha_id",
            );
            json!({
                "abha_id": abha_id,
                "abha_created_dt": mp_get("abha_created_dt").unwrap_or_else(|| "Not available".into()),
                "relation": mp_get("relation").unwrap_or_else(|| "Not available".into()),
                "relation_name": mp_get("relation_name").unwrap_or_else(|| "Not available".into()),
                "relation_mobile_no": mp_get("relation_mobile_no").unwrap_or_else(|| "Not available".into()),
                "mobile": mobile,
                "whatsapp_no": whatsapp_no,
                "email": email,
                "address": address,
                "dob": mp_get("dob").unwrap_or_else(|| "Not available".into()),
                "marital_status": mp_get("marital_status").unwrap_or_else(|| "Not available".into()),
                "mother_name": mp_get("mother_name").unwrap_or_else(|| "Not available".into()),
                "nationality": mp_get("nationality").unwrap_or_else(|| "Not available".into()),
                "religion": src_ip.map(|r| r.religion.as_str()).filter(|s| !s.is_empty()).unwrap_or("Not available"),
                "mlc": src_ip.map(|r| r.mlc.as_str()).filter(|s| !s.is_empty()).unwrap_or("Not available"),
                "mlc_record_number": src_ip.map(|r| r.mlc_record_number.as_str()).filter(|s| !s.is_empty()).unwrap_or("Not available"),
            })
        } else {
            json!({
                "abha_id": "Restricted",
                "relation": "Restricted",
                "relation_name": "Restricted",
                "mobile": "Restricted",
                "whatsapp_no": "Restricted",
                "email": "Restricted",
                "address": "Restricted",
            })
        };

        let availability = json!({
            "op_history": if op_history.is_empty() { "Not available" } else { "Available" },
            "ip_history": if ip_history.is_empty() { "Not available" } else { "Available" },
            "lab_history": if !include_labs { "Restricted" } else if lab_orders.is_empty() { "Not available" } else { "Available" },
            "discharge_summary": if !include_discharge { "Restricted" } else if discharge_summaries.is_empty() { "Not available" } else { "Available" },
            "sensitive_contact_fields": if include_sensitive { "Available" } else { "Restricted" }
        });

        Ok(PatientProfile {
            status: "Available".into(),
            patient_name: chosen.patient_name,
            uhid: chosen.uhid,
            pat_id: chosen.pat_id,
            age,
            gender,
            patient_type: chosen.patient_type,
            classification: chosen.classification,
            currently_admitted: chosen.currently_admitted,
            active_admission,
            contact,
            sensitive_fields_restricted: !include_sensitive,
            op_history,
            ip_history,
            lab_orders,
            discharge_summaries,
            availability,
        })
    }

    pub async fn get_patient_journey(
        &self,
        identifier: &str,
        include_labs: bool,
        include_discharge: bool,
    ) -> AppResult<Vec<JourneyEvent>> {
        let profile = self
            .get_patient_profile(identifier, None, false, include_labs, include_discharge)
            .await?;

        let mut events = Vec::new();
        for op in &profile.op_history {
            events.push(JourneyEvent {
                timestamp: op.visit_date.clone(),
                display_date: iso_to_display_dmy(&op.visit_date),
                category: "OP Visit".into(),
                title: format!("{} — {}", op.visit_type, op.department),
                details: format!("Doctor: {} | Token: {}", op.doctor, op.token_no),
                reference: Some(op.reg_no.clone()),
            });
        }
        for ip in &profile.ip_history {
            events.push(JourneyEvent {
                timestamp: ip.admission_date.clone(),
                display_date: ip.admission_date.clone(),
                category: "IP Admission".into(),
                title: format!("Admitted {} ({})", ip.ip_no, ip.department),
                details: format!("Ward: {} Bed: {} | Doctor: {}", ip.ward, ip.bed_no, ip.doctor),
                reference: Some(ip.ip_no.clone()),
            });
            if !ip.discharge_date.is_empty() {
                events.push(JourneyEvent {
                    timestamp: ip.discharge_date.clone(),
                    display_date: ip.discharge_date.clone(),
                    category: "IP Discharge".into(),
                    title: format!("Discharged {}", ip.ip_no),
                    details: format!("Type: {} | Duration: {}", ip.discharge_type, ip.duration),
                    reference: Some(ip.ip_no.clone()),
                });
            }
        }
        for lab in &profile.lab_orders {
            events.push(JourneyEvent {
                timestamp: lab.request_date.clone(),
                display_date: lab.request_date.clone(),
                category: format!("Lab ({})", lab.scope),
                title: lab.procedure_name.clone(),
                details: format!("Status: {}{}", lab.status, if !lab.inline_result.is_empty() { format!(" | Result: {}", lab.inline_result) } else { String::new() }),
                reference: lab.order_id.clone(),
            });
        }
        for ds in &profile.discharge_summaries {
            events.push(JourneyEvent {
                timestamp: ds.discharge_date.clone(),
                display_date: ds.discharge_date.clone(),
                category: "Discharge Summary".into(),
                title: format!("Summary {} ({})", ds.ip_no, if ds.is_signed { "Signed" } else { "Draft" }),
                details: ds.final_diagnosis.clone(),
                reference: Some(ds.ip_no.clone()),
            });
        }
        events.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        Ok(events)
    }

    pub async fn compare_patients(
        &self,
        patient_a: &str,
        patient_b: Option<&str>,
        test: Option<&str>,
        a_date: Option<&str>,
        b_date: Option<&str>,
    ) -> AppResult<Value> {
        let target_b = patient_b.filter(|s| !s.trim().is_empty()).unwrap_or(patient_a);
        let is_same_patient = target_b.eq_ignore_ascii_case(patient_a);

        if let Some(test_name) = test.filter(|s| !s.trim().is_empty()) {
            let res_a = self
                .search_lab_results(test_name, Some(patient_a), None, a_date, a_date, None, None, None, None)
                .await?;
            let res_b = if is_same_patient && a_date == b_date {
                res_a.clone()
            } else {
                self.search_lab_results(test_name, Some(target_b), None, b_date, b_date, None, None, None, None)
                    .await?
            };
            let list_a = res_a.get("results").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let list_b = res_b.get("results").and_then(|v| v.as_array()).cloned().unwrap_or_default();

            let delta = if is_same_patient && a_date.is_none() && b_date.is_none() && list_a.len() >= 2 {
                let latest = list_a[0].get("numeric_value").and_then(|v| v.as_f64());
                let prev = list_a[1].get("numeric_value").and_then(|v| v.as_f64());
                match (latest, prev) {
                    (Some(l), Some(p)) => Some(l - p),
                    _ => None,
                }
            } else {
                let va = list_a.first().and_then(|x| x.get("numeric_value")).and_then(|v| v.as_f64());
                let vb = list_b.first().and_then(|x| x.get("numeric_value")).and_then(|v| v.as_f64());
                match (va, vb) {
                    (Some(a), Some(b)) => Some(b - a),
                    _ => None,
                }
            };

            return Ok(json!({
                "mode": if is_same_patient { "trend" } else { "two_patients" },
                "test": test_name,
                "patient_a": patient_a,
                "patient_b": target_b,
                "series_a": list_a,
                "series_b": list_b,
                "numeric_delta": delta,
                "note": "Compare values strictly when units match."
            }));
        }

        let (prof_a, prof_b) = tokio::try_join!(
            self.get_patient_profile(patient_a, a_date, false, true, false),
            self.get_patient_profile(target_b, b_date, false, true, false)
        )?;
        Ok(json!({
            "mode": if is_same_patient { "single_patient" } else { "two_patients" },
            "patient_a": {
                "name": prof_a.patient_name, "uhid": prof_a.uhid, "age": prof_a.age,
                "gender": prof_a.gender, "currently_admitted": prof_a.currently_admitted,
                "op_visits": prof_a.op_history.len(), "ip_admissions": prof_a.ip_history.len(),
                "lab_orders": prof_a.lab_orders.len()
            },
            "patient_b": {
                "name": prof_b.patient_name, "uhid": prof_b.uhid, "age": prof_b.age,
                "gender": prof_b.gender, "currently_admitted": prof_b.currently_admitted,
                "op_visits": prof_b.op_history.len(), "ip_admissions": prof_b.ip_history.len(),
                "lab_orders": prof_b.lab_orders.len()
            }
        }))
    }

    /// Progressive multi-year OP & IP visit history check (1 year -> 3 years -> 5 years).
    /// Queries Mast_OP_Admission and Mast_IP_Admission directly by iPat_id (fast, read-only),
    /// prioritizing ORIGINAL visits and excluding ZPATIENT (ID 62) unless explicitly requested.
    pub async fn get_patient_visit_history_progressive(
        &self,
        identifier: &str,
        include_zpatient: bool,
        min_years: Option<i64>,
    ) -> AppResult<Value> {
        let matches = self.find_patient(identifier, None).await?;
        if matches.is_empty() {
            return Err(AppError::His {
                code: "PATIENT_NOT_FOUND".into(),
                message: format!("No matching patient record found for '{identifier}'."),
            });
        }
        let id_clean = identifier.trim();
        let chosen = matches
            .iter()
            .find(|m| {
                m.uhid.eq_ignore_ascii_case(id_clean)
                    || m.ip_numbers.iter().any(|ip| ip.eq_ignore_ascii_case(id_clean))
            })
            .or_else(|| matches.iter().find(|m| include_zpatient || m.classification != "ZPATIENT"))
            .unwrap_or(&matches[0])
            .clone();

        let pat_id = if let Some(ref pid) = chosen.pat_id {
            assert_int_str(pid, "pat_id")?
        } else if looks_like_digits(&chosen.uhid) {
            let reg = assert_int_str(&chosen.uhid, "uhid")?;
            let q = format!("Use kmch_frontoffice; SELECT TOP 1 iPat_id FROM Mast_Patient WHERE iReg_No = {reg}");
            let r = self.client.run_query(&q).await?;
            let p = r.first().map(|v| json_str(v, &["iPat_id"])).unwrap_or_default();
            if p.is_empty() {
                return Err(AppError::His { code: "PATIENT_NOT_FOUND".into(), message: "Patient internal ID not found.".into() });
            }
            assert_int_str(&p, "pat_id")?
        } else {
            return Err(AppError::His { code: "PATIENT_NOT_FOUND".into(), message: "Could not resolve patient ID.".into() });
        };

        let z_id = assert_int_str(&self.zpatient_type_id, "zpatient_type_id")?;
        let op_z = if include_zpatient { String::new() } else { format!(" AND ISNULL(oa.iOP_Pat_Type_Id, 0) <> {z_id}") };
        let ip_z = if include_zpatient { String::new() } else { format!(" AND ISNULL(ia.iIP_Pat_Type_Id, 0) <> {z_id}") };
        let today = ist_today();
        let mut checked_windows: Vec<Value> = Vec::new();
        let mut final_window_years = 1i64;
        let mut final_op_rows: Vec<Value> = Vec::new();
        let mut final_ip_rows: Vec<Value> = Vec::new();
        let force_y = min_years.unwrap_or(1).clamp(1, 5);

        for years in [1i64, 3i64, 5i64] {
            let from_d = today - Duration::days(years * 365);
            let fs = from_d.format("%Y-%m-%d").to_string();
            let ts = today.format("%Y-%m-%d").to_string();

            let op_sql = format!(
                "Use kmch_frontoffice; \
                 SELECT CONVERT(varchar(10), oa.dOP_dt, 120) AS visit_dt, \
                   ISNULL(d.cDept_Name, '') AS department, \
                   ISNULL(doc.cDocName, '') AS doctor, \
                   ISNULL(oa.iOP_Pat_Type_Id, 0) AS pat_type_id \
                 FROM Mast_OP_Admission oa \
                 LEFT JOIN Mast_Dept d ON d.iDept_id = oa.iDept_id \
                 LEFT JOIN Mast_Doctor doc ON doc.iDoc_id = oa.iDoc_id \
                 WHERE oa.iPat_id = {pat_id} AND oa.bActive = 1{op_z} \
                   AND CONVERT(date, oa.dOP_dt) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}') \
                 ORDER BY oa.dOP_dt DESC"
            );
            let ip_sql = format!(
                "Use kmch_frontoffice; \
                 SELECT ia.iIP_Reg_No AS ip_no, \
                   CONVERT(varchar(19), ia.dIP_dt, 120) AS admission_dt, \
                   CONVERT(varchar(19), ia.dDisCharge_Dt, 120) AS discharge_dt, \
                   ISNULL(d.cDept_Name, '') AS department, \
                   ISNULL(doc.cDocName, '') AS doctor, \
                   ISNULL(ia.iIP_Pat_Type_Id, 0) AS pat_type_id \
                 FROM Mast_IP_Admission ia \
                 LEFT JOIN Mast_Dept d ON d.iDept_id = ia.iDept_id \
                 LEFT JOIN Mast_Doctor doc ON doc.iDoc_id = ia.iAdmit_Doc_id \
                 WHERE ia.iPat_id = {pat_id} AND ia.bActive = 1{ip_z} \
                   AND CONVERT(date, ia.dIP_dt) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}') \
                 ORDER BY ia.dIP_dt DESC"
            );

            let (op_r, ip_r) = tokio::join!(
                self.client.run_query(&op_sql),
                self.client.run_query(&ip_sql)
            );
            let ops = op_r.unwrap_or_default();
            let ips = ip_r.unwrap_or_default();
            let total_here = ops.len() + ips.len();
            let label = format!("last_{years}_year{}", if years > 1 { "s" } else { "" });
            let msg = if total_here == 0 {
                format!(
                    "Checked {label} ({} to {}): no OP or IP visits found.",
                    from_d.format("%d-%m-%Y"),
                    today.format("%d-%m-%Y")
                )
            } else {
                format!(
                    "Checked {label} ({} to {}): found {} OP visit(s) and {} IP admission(s) ({total_here} total).",
                    from_d.format("%d-%m-%Y"),
                    today.format("%d-%m-%Y"),
                    ops.len(),
                    ips.len()
                )
            };
            checked_windows.push(json!({
                "window": label,
                "years": years,
                "from": from_d.format("%d-%m-%Y").to_string(),
                "to": today.format("%d-%m-%Y").to_string(),
                "op_visits": ops.len(),
                "ip_admissions": ips.len(),
                "total_visits": total_here,
                "status_message": msg
            }));

            final_window_years = years;
            final_op_rows = ops;
            final_ip_rows = ips;
            if total_here > 0 && years >= force_y {
                break;
            }
        }

        // Also compute exact all-time counts so staff can distinguish 5-year window vs lifetime total.
        let all_op_sql = format!(
            "Use kmch_frontoffice; SELECT COUNT(*) AS cnt FROM Mast_OP_Admission oa WHERE oa.iPat_id = {pat_id} AND oa.bActive = 1{op_z}"
        );
        let all_ip_sql = format!(
            "Use kmch_frontoffice; SELECT COUNT(*) AS cnt FROM Mast_IP_Admission ia WHERE ia.iPat_id = {pat_id} AND ia.bActive = 1{ip_z}"
        );
        let (ao, ai) = tokio::join!(self.client.run_query(&all_op_sql), self.client.run_query(&all_ip_sql));
        let all_time_op = ao.ok().and_then(|v| v.first().map(|r| json_i64(r, &["cnt"]))).unwrap_or(0);
        let all_time_ip = ai.ok().and_then(|v| v.first().map(|r| json_i64(r, &["cnt"]))).unwrap_or(0);

        let mut timeline: Vec<Value> = Vec::new();
        for r in final_op_rows.iter().take(25) {
            timeline.push(json!({
                "visit_type": "OP",
                "date": iso_to_display_dmy(&json_str(r, &["visit_dt"])),
                "department": json_str(r, &["department"]),
                "doctor": json_str(r, &["doctor"]),
                "ip_no": ""
            }));
        }
        for r in final_ip_rows.iter().take(25) {
            timeline.push(json!({
                "visit_type": "IP",
                "date": his_dt_to_display(&json_str(r, &["admission_dt"])),
                "discharge_date": his_dt_to_display(&json_str(r, &["discharge_dt"])),
                "department": json_str(r, &["department"]),
                "doctor": json_str(r, &["doctor"]),
                "ip_no": json_str(r, &["ip_no"])
            }));
        }

        Ok(json!({
            "patient_name": chosen.patient_name,
            "uhid": chosen.uhid,
            "classification_filter": if include_zpatient { "all" } else { "original (excludes ZPATIENT ID 62)" },
            "matched_window_years": final_window_years,
            "checked_windows": checked_windows,
            "op_visits_in_window": final_op_rows.len(),
            "ip_admissions_in_window": final_ip_rows.len(),
            "total_visits_in_window": final_op_rows.len() + final_ip_rows.len(),
            "all_time_op_visits": all_time_op,
            "all_time_ip_admissions": all_time_ip,
            "all_time_total_visits": all_time_op + all_time_ip,
            "recent_visits": timeline
        }))
    }

    /// Fetches all finalized active KMCH_Lab analyte rows for a patient via EMR_Orders join.
    pub async fn fetch_patient_lab_analytes_for_pdf(
        &self,
        pat_id: &str,
        from_iso: &str,
        to_iso: &str,
    ) -> AppResult<Vec<Value>> {
        let pid = assert_int_str(pat_id, "pat_id")?;
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 365)?;
        let sql = format!(
            "Use KMCH_Lab; \
             SELECT TOP 1500 CAST(d.iEMR_Order_id AS varchar(24)) AS order_id, \
               ISNULL(md.cDept_Name, 'LABORATORY') AS section_name, \
               ISNULL(mp.cProc_Name, '') AS test_name, \
               ISNULL(CAST(pr.iResult_val AS varchar(100)), '') AS num_val, \
               ISNULL(pr.cNumericResult_Prefix, '') AS num_prefix, \
               ISNULL(pr.cResult_Descriptive, '') AS desc_val, \
               ISNULL(pr.cUOM, '') AS uom, \
               ISNULL(CAST(pr.iProc_Low_Val AS varchar(50)), '') AS low_val, \
               ISNULL(CAST(pr.iProc_High_Val AS varchar(50)), '') AS high_val, \
               CONVERT(varchar(19), pr.dCreate_dt, 120) AS result_dt \
             FROM KMCH_Lab.dbo.Proc_Result pr \
             INNER JOIN KMCH_Lab.dbo.Task_List_Dtl t ON t.iTask_list_Dtl_id = pr.iTask_List_Dtl_id \
             INNER JOIN KMCH_Lab.dbo.Mast_Proc mp ON mp.iProc_id = t.iProc_id \
             INNER JOIN kmch_frontoffice.dbo.EMR_Order_Dtl d ON d.iEMR_Order_Dtl_id = t.iEMR_Order_Dtl_id \
             INNER JOIN kmch_frontoffice.dbo.EMR_Orders o ON o.iEMR_Order_id = d.iEMR_Order_id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_Dept md ON md.iDept_id = mp.iParent_id \
             WHERE o.iPat_id = {pid} AND pr.bActive = 1 \
               AND pr.dCreate_dt >= CONVERT(datetime, '{} 00:00:00') \
               AND pr.dCreate_dt <= CONVERT(datetime, '{} 23:59:59') \
             ORDER BY pr.dCreate_dt DESC, d.iEMR_Order_id DESC, md.cDept_Name, mp.cProc_Name",
            f.format("%Y-%m-%d"),
            t.format("%Y-%m-%d")
        );
        self.client.run_query(&sql).await
    }

    /// Resolves official Mast_Dis_Summary (or Ward_GetSummaryinfo @opt=1) by patient iPat_id / optional IP number.
    pub async fn fetch_patient_discharge_for_pdf(
        &self,
        pat_id: &str,
        ip_no_opt: Option<&str>,
    ) -> AppResult<Option<Value>> {
        let pid = assert_int_str(pat_id, "pat_id")?;
        let ip_filter = if let Some(ip) = ip_no_opt.filter(|s| !s.trim().is_empty()) {
            format!(" AND iIP_Reg_No = '{}'", sanitize_ip_no(ip)?)
        } else {
            String::new()
        };
        let ips_sql = format!(
            "Use kmch_frontoffice; SELECT TOP 5 iIP_id, iIP_Reg_No FROM Mast_IP_Admission WHERE iPat_id = {pid}{ip_filter} ORDER BY iIP_id DESC"
        );
        let ips = self.client.run_query(&ips_sql).await.unwrap_or_default();
        for cand in &ips {
            let cid = assert_int_str(&json_str(cand, &["iIP_id"]), "iIP_id")?;
            let ds_sql = format!(
                "Use kmch_frontoffice; \
                 SELECT TOP 1 iDisChrg_id, iIP_id, CONVERT(varchar(19), dDisChrg_dt, 120) AS dis_dt, \
                   ISNULL(cFinal_Diag, '') AS final_diag, ISNULL(cMajor_Proce, '') AS major_proc, \
                   ISNULL(cSummary, '') AS summary_html, ISNULL(cMeds, '') AS meds, \
                   ISNULL(bSign, 0) AS is_signed, CONVERT(varchar(19), dSign_Dt, 120) AS sign_dt, \
                   ISNULL(iHeight, '') AS height, ISNULL(iWeight, '') AS weight \
                 FROM Mast_Dis_Summary WHERE bActive = 1 AND iIP_id = {cid} ORDER BY iDisChrg_id DESC"
            );
            if let Ok(ds_rows) = self.client.run_query(&ds_sql).await {
                if let Some(row) = ds_rows.into_iter().next() {
                    let raw_html = json_str(&row, &["summary_html"]);
                    let clean_text = if raw_html.is_empty() {
                        String::new()
                    } else {
                        strip_html(&sanitize_discharge_html(&raw_html))
                    };
                    return Ok(Some(json!({
                        "ip_id": json_str(&row, &["iIP_id"]),
                        "is_signed": json_i64(&row, &["is_signed"]) == 1,
                        "sign_dt": his_dt_to_display(&json_str(&row, &["sign_dt"])),
                        "final_diag": strip_html(&json_str(&row, &["final_diag"])),
                        "major_proc": strip_html(&json_str(&row, &["major_proc"])),
                        "meds": strip_html(&json_str(&row, &["meds"])),
                        "height": json_str(&row, &["iHeight"]),
                        "weight": json_str(&row, &["iWeight"]),
                        "summary_text": clean_text
                    })));
                }
            }
        }
        if let Some(first) = ips.first() {
            let cid = assert_int_str(&json_str(first, &["iIP_id"]), "iIP_id")?;
            let w_sql = format!("Use kmch_frontoffice; EXEC Ward_GetSummaryinfo @iIP_id={cid}, @opt=1");
            if let Ok(wr) = self.client.run_query(&w_sql).await {
                if let Some(row) = wr.into_iter().next() {
                    let raw_html = json_str(&row, &["cSummary", "summary_html"]);
                    let clean_text = if raw_html.is_empty() {
                        String::new()
                    } else {
                        strip_html(&sanitize_discharge_html(&raw_html))
                    };
                    return Ok(Some(json!({
                        "ip_id": cid,
                        "is_signed": json_i64(&row, &["bSign", "is_signed"]) == 1,
                        "sign_dt": his_dt_to_display(&json_str(&row, &["dSign_Dt", "sign_dt"])),
                        "final_diag": strip_html(&json_str(&row, &["cFinal_Diag", "final_diag"])),
                        "major_proc": strip_html(&json_str(&row, &["cMajor_Proce", "major_proc"])),
                        "meds": strip_html(&json_str(&row, &["cMeds", "meds"])),
                        "height": json_str(&row, &["iHeight"]),
                        "weight": json_str(&row, &["iWeight"]),
                        "summary_text": clean_text
                    })));
                }
            }
        }
        Ok(None)
    }
}

#[allow(dead_code)]
pub fn default_date_range_iso(days_back: i64) -> (String, String) {
    let today: NaiveDate = ist_today();
    let from = today - Duration::days(days_back);
    (from.format("%Y-%m-%d").to_string(), today.format("%Y-%m-%d").to_string())
}
