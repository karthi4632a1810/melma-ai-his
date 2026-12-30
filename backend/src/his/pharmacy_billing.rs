use chrono::Duration;
use serde_json::{json, Value};

use crate::{
    error::{AppError, AppResult},
    his::{
        guard::{assert_int_str, assert_iso_date, clamp_date_range, sanitize_ip_no, sanitize_sql_text},
        iso_to_his_mdy, ist_today, json_i64, json_str, service::HisService, strip_html,
    },
};

fn num(row: &Value, keys: &[&str]) -> f64 {
    for k in keys {
        if let Some(v) = row.get(*k) {
            if let Some(f) = v.as_f64() {
                return f;
            }
            if let Some(i) = v.as_i64() {
                return i as f64;
            }
            if let Some(s) = v.as_str() {
                if let Ok(f) = s.trim().parse::<f64>() {
                    return f;
                }
            }
        }
    }
    0.0
}

fn clean_matrix_row(row: &Value) -> Value {
    let Some(map) = row.as_object() else {
        return row.clone();
    };
    let mut out = serde_json::Map::new();
    for (k, v) in map {
        let ck = k.replace("&nbsp;", "").trim().to_string();
        out.insert(ck, v.clone());
    }
    Value::Object(out)
}

impl HisService {
    // ─── PHARMACY (KMCH_Pharmacy) ────────────────────────────────────────────

    pub async fn get_pharmacy_stores(&self) -> AppResult<Vec<Value>> {
        let rows = self
            .client
            .run_query(
                "Use KMCH_Pharmacy; SELECT iPharma_Str_id AS store_id, cPharma_Str_Name AS name, cPharma_Str_Short_Name AS short_name, iStr_Type AS store_type, iBilling AS billing_enabled FROM Pharma_Store WHERE bActive = 1 ORDER BY iPharma_Str_id",
            )
            .await?;
        Ok(rows)
    }

    pub async fn search_medications(&self, query: &str) -> AppResult<Vec<Value>> {
        let clean = sanitize_sql_text(query, 50);
        let where_q = if clean.is_empty() {
            String::new()
        } else {
            format!(" AND (db.cDrug_Brand LIKE '%{clean}%' OR dg.cDrug_Generic LIKE '%{clean}%')")
        };
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 40 db.iDrug_Brand_id AS drug_id, db.cDrug_Brand AS brand_name, \
               ISNULL(db.cStrength, '') AS strength, ISNULL(dg.cDrug_Generic, '') AS generic_name, \
               ISNULL(db.cHSNCode, '') AS hsn_code, db.iHigh_Risk AS high_risk, db.iSchedule_Type AS schedule_type \
             FROM Drug_Brand db \
             LEFT JOIN Drug_Brand_Generic dbg ON dbg.iDrug_Brand_id = db.iDrug_Brand_id AND dbg.bActive = 1 \
             LEFT JOIN Drug_Generic dg ON dg.iDrug_Generic_id = dbg.iDrug_Generic_id AND dg.bActive = 1 \
             WHERE db.bActive = 1{where_q} \
             ORDER BY db.cDrug_Brand"
        );
        self.client.run_query(&sql).await
    }

    pub async fn get_pharmacy_stock(&self, drug: Option<&str>, store_id: Option<&str>) -> AppResult<Vec<Value>> {
        let mut clauses = vec!["bs.bActive = 1".to_string(), "bs.iBatch_Qty > 0".to_string()];
        if let Some(sid) = store_id.filter(|s| !s.trim().is_empty() && *s != "0") {
            clauses.push(format!("bs.iPharma_Str_id = {}", assert_int_str(sid, "store_id")?));
        }
        if let Some(d) = drug.filter(|s| !s.trim().is_empty()) {
            let cd = sanitize_sql_text(d, 40);
            clauses.push(format!("db.cDrug_Brand LIKE '%{cd}%'"));
        }
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 60 ps.cPharma_Str_Name AS store_name, db.iDrug_Brand_id AS drug_id, \
               db.cDrug_Brand AS drug_name, bs.cBatch AS batch_no, \
               CONVERT(varchar(10), bs.dExp_dt, 121) AS expiry_dt, \
               bs.iBatch_Qty AS qty_on_hand, bs.iMRP AS mrp, bs.iPO_Price AS purchase_rate, \
               ROUND(bs.iBatch_Qty * ISNULL(bs.iPO_Price, 0), 2) AS stock_cost_value \
             FROM Item_Batchwise_Stk bs \
             INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id \
             INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id \
             WHERE {} ORDER BY bs.dExp_dt ASC",
            clauses.join(" AND ")
        );
        self.client.run_query(&sql).await
    }

    pub async fn get_low_stock_items(&self, store_id: Option<&str>) -> AppResult<Vec<Value>> {
        let sc = if let Some(sid) = store_id.filter(|s| !s.trim().is_empty() && *s != "0") {
            format!(" AND s.iPharma_Str_id = {}", assert_int_str(sid, "store_id")?)
        } else {
            String::new()
        };
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 50 ps.cPharma_Str_Name AS store_name, db.cDrug_Brand AS drug_name, \
               s.iStk_On_Hand AS stock_on_hand, s.iReorder_Level AS reorder_level, \
               s.iMin_Stk_Level AS min_level, s.iReorder_Qty AS reorder_qty \
             FROM Item_Stk_Detail s \
             INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = s.iDrug_Brand_id \
             INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = s.iPharma_Str_id \
             WHERE db.bActive = 1 AND ps.bActive = 1 AND s.iReorder_Level > 0 AND s.iStk_On_Hand <= s.iReorder_Level{sc} \
             ORDER BY (s.iReorder_Level - s.iStk_On_Hand) DESC"
        );
        self.client.run_query(&sql).await
    }

    pub async fn get_expired_or_expiring_stock(&self, days: i32, include_expired: bool, store_id: Option<&str>) -> AppResult<Value> {
        let safe_days = days.clamp(1, 365);
        let sc = if let Some(sid) = store_id.filter(|s| !s.trim().is_empty() && *s != "0") {
            format!(" AND bs.iPharma_Str_id = {}", assert_int_str(sid, "store_id")?)
        } else {
            String::new()
        };
        let date_cond = if include_expired {
            "bs.dExp_dt < GETDATE()".to_string()
        } else {
            format!("bs.dExp_dt BETWEEN GETDATE() AND DATEADD(day, {safe_days}, GETDATE())")
        };
        let count_sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT COUNT(*) AS batch_count, SUM(ISNULL(bs.iBatch_Qty, 0)) AS total_units, \
               ROUND(SUM(bs.iBatch_Qty * ISNULL(bs.iMRP, 0)), 2) AS total_mrp_value \
             FROM Item_Batchwise_Stk bs \
             WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0 AND {date_cond}{sc}"
        );
        let list_sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 40 ps.cPharma_Str_Name AS store_name, db.cDrug_Brand AS drug_name, \
               bs.cBatch AS batch_no, CONVERT(varchar(10), bs.dExp_dt, 121) AS expiry_dt, \
               DATEDIFF(day, GETDATE(), bs.dExp_dt) AS days_to_expiry, bs.iBatch_Qty AS qty_on_hand, \
               ROUND(bs.iBatch_Qty * ISNULL(bs.iMRP, 0), 2) AS mrp_value \
             FROM Item_Batchwise_Stk bs \
             INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id \
             INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id \
             WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0 AND {date_cond}{sc} \
             ORDER BY bs.dExp_dt ASC"
        );
        let (summary_rows, items) = tokio::try_join!(self.client.run_query(&count_sql), self.client.run_query(&list_sql))?;
        Ok(json!({
            "mode": if include_expired { "expired" } else { "near_expiry" },
            "days_window": if include_expired { 0 } else { safe_days },
            "summary": summary_rows.first().cloned().unwrap_or(json!({})),
            "items": items
        }))
    }

    pub async fn get_pharmacy_sales_summary(&self, from_iso: &str, to_iso: &str, include_zpatient: bool) -> AppResult<Value> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 93)?;
        let z_filter = if include_zpatient {
            String::new()
        } else {
            format!(" AND ISNULL(pm.iPat_type_id, 0) <> {}", assert_int_str(&self.zpatient_type_id, "zpatient_type_id")?)
        };
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT ps.iPharma_Str_id AS store_id, ps.cPharma_Str_Name AS store_name, \
               ISNULL(it.cIssue_Type, 'Other') AS issue_type, COUNT(*) AS bill_count, \
               SUM(CASE WHEN ISNULL(pm.iIP_id, 0) > 0 THEN 1 ELSE 0 END) AS ip_linked_bills, \
               SUM(CASE WHEN ISNULL(pm.iIP_id, 0) = 0 THEN 1 ELSE 0 END) AS op_or_walkin_bills, \
               ROUND(SUM(ISNULL(pm.iSel_Amt, 0)), 2) AS gross_sel_amt, \
               ROUND(SUM(ISNULL(pm.iDis_Amt, 0)), 2) AS discount_amt, \
               ROUND(SUM(ISNULL(pm.iVat_Amt, 0)), 2) AS tax_amt, \
               ROUND(SUM(ISNULL(pm.iBilled_Amt, 0)), 2) AS net_billed_amt \
             FROM PatMeds_Issue pm \
             LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = pm.iPharma_Str_id \
             LEFT JOIN Issue_Type it ON it.iIssue_Type_id = pm.iIssue_Type_id \
             WHERE pm.bActive = 1{z_filter} \
               AND CONVERT(date, pm.dPatMeds_Issue_dt) BETWEEN CONVERT(date, '{}') AND CONVERT(date, '{}') \
             GROUP BY ps.iPharma_Str_id, ps.cPharma_Str_Name, it.cIssue_Type \
             ORDER BY bill_count DESC",
            f.format("%Y-%m-%d"),
            t.format("%Y-%m-%d")
        );
        let rows = self.client.run_query(&sql).await?;
        let mut bills = 0i64;
        let mut gross = 0.0;
        let mut disc = 0.0;
        let mut tax = 0.0;
        let mut net = 0.0;
        for r in &rows {
            bills += json_i64(r, &["bill_count"]);
            gross += num(r, &["gross_sel_amt"]);
            disc += num(r, &["discount_amt"]);
            tax += num(r, &["tax_amt"]);
            net += num(r, &["net_billed_amt"]);
        }
        Ok(json!({
            "from": f.format("%Y-%m-%d").to_string(),
            "to": t.format("%Y-%m-%d").to_string(),
            "classification": if include_zpatient { "all" } else { "original" },
            "totals": {
                "bill_count": bills,
                "gross_sel_amt": (gross * 100.0).round() / 100.0,
                "discount_amt": (disc * 100.0).round() / 100.0,
                "tax_amt": (tax * 100.0).round() / 100.0,
                "net_billed_amt": (net * 100.0).round() / 100.0
            },
            "note": "OP pharmacy uses iPharma_Str_id (6=OP, 5=IP) or iIP_id=0 rather than iOP_id>0. Paying bills with 100% discount show iBilled_Amt=0.",
            "by_store": rows
        }))
    }

    pub async fn get_patient_medications(&self, identifier: &str) -> AppResult<Vec<Value>> {
        let id = identifier.trim();
        let where_pat = if id.to_ascii_uppercase().starts_with("IP") {
            format!("mip.iIP_Reg_No = '{}'", sanitize_ip_no(id)?)
        } else if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
            format!("CAST(mp.iReg_No AS varchar(30)) = '{}'", sanitize_sql_text(id, 24))
        } else {
            format!("COALESCE(NULLIF(pa.cPat_Name, ''), pm.cPatient_Name, mp.cPat_Name) LIKE '%{}%'", sanitize_sql_text(id, 40))
        };
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 60 CONCAT(ISNULL(pm.cPreFix, ''), pm.iIssue_no) AS bill_no, \
               CONVERT(varchar(19), pm.dPatMeds_Issue_dt, 120) AS bill_dt, \
               ps.cPharma_Str_Name AS store_name, it.cIssue_Type AS issue_type, \
               CAST(mp.iReg_No AS varchar(30)) AS uhid, ISNULL(mip.iIP_Reg_No, '') AS ip_no, \
               db.cDrug_Brand AS drug_name, bs.cBatch AS batch_no, \
               CONVERT(varchar(10), d.dExp_dt, 121) AS expiry_dt, \
               d.iTransfer_Qty AS qty, d.iMRP AS mrp, pm.iBilled_Amt AS bill_net_amt \
             FROM PatMeds_Issue pm \
             INNER JOIN PatMeds_Issue_Dtl d ON d.iPatMeds_Issue_id = pm.iPatMeds_Issue_id \
             LEFT JOIN PatMeds_Issue_Addr pa ON pa.iPatMeds_Issue_id = pm.iPatMeds_Issue_id \
             LEFT JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = d.iBatch_Stk_Dtl_id \
             LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id \
             LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = pm.iPharma_Str_id \
             LEFT JOIN Issue_Type it ON it.iIssue_Type_id = pm.iIssue_Type_id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_Patient mp ON mp.iPat_id = pm.iPat_id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = pm.iIP_id \
             WHERE pm.bActive = 1 AND {where_pat} \
             ORDER BY pm.dPatMeds_Issue_dt DESC"
        );
        self.client.run_query(&sql).await
    }

    pub async fn get_pharmacy_returns(&self, from_iso: &str, to_iso: &str) -> AppResult<Vec<Value>> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 31)?;
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 50 CONCAT(ISNULL(sr.cPreFix, ''), sr.iSales_Rtn_No) AS return_no, \
               CONVERT(varchar(19), sr.dSales_Return_Dt, 120) AS return_dt, \
               ps.cPharma_Str_Name AS store_name, sr.iRtn_Amt AS rtn_amt, \
               sr.iRefund_Amt AS refund_amt, sr.iApproved AS is_approved \
             FROM Sales_Return sr \
             LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = sr.iPharma_Str_id \
             WHERE sr.bActive = 1 AND CONVERT(date, sr.dSales_Return_Dt) BETWEEN CONVERT(date, '{}') AND CONVERT(date, '{}') \
             ORDER BY sr.dSales_Return_Dt DESC",
            f.format("%Y-%m-%d"),
            t.format("%Y-%m-%d")
        );
        self.client.run_query(&sql).await
    }

    pub async fn get_purchase_orders(&self, days: i32) -> AppResult<Vec<Value>> {
        let d = days.clamp(1, 90);
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 40 po.iPO_No AS po_no, CONVERT(varchar(10), po.dPO_Dt, 121) AS po_dt, \
               sup.cSupplier_Name AS supplier, ps.cPharma_Str_Name AS store_name, \
               po.iPO_Cost AS total_cost, po.iGRN_Raised AS grn_raised \
             FROM PO_Hdr po \
             LEFT JOIN Supplier sup ON sup.iSupplier_id = po.iSupplier_id \
             LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = po.iPharma_Str_id \
             WHERE po.bActive = 1 AND CONVERT(date, po.dPO_Dt) >= DATEADD(day, -{d}, CONVERT(date, GETDATE())) \
             ORDER BY po.dPO_Dt DESC"
        );
        self.client.run_query(&sql).await
    }

    pub async fn get_grn_receipts(&self, days: i32) -> AppResult<Vec<Value>> {
        let d = days.clamp(1, 90);
        let sql = format!(
            "Use KMCH_Pharmacy; \
             SELECT TOP 40 g.iGRN_No AS grn_no, CONVERT(varchar(10), g.dGRN_dt, 121) AS grn_dt, \
               g.cInvNo AS invoice_no, sup.cSupplier_Name AS supplier, \
               ps.cPharma_Str_Name AS store_name, g.iGRN_Total AS total_amt \
             FROM GRN_Hdr g \
             LEFT JOIN Supplier sup ON sup.iSupplier_id = g.iSupplier_id \
             LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = g.iPharma_Str_id \
             WHERE g.bActive = 1 AND CONVERT(date, g.dGRN_dt) >= DATEADD(day, -{d}, CONVERT(date, GETDATE())) \
             ORDER BY g.dGRN_dt DESC"
        );
        self.client.run_query(&sql).await
    }

    // ─── BILLING (KMCH_Billing) ──────────────────────────────────────────────

    pub async fn get_department_revenue(&self, from_iso: &str, to_iso: &str) -> AppResult<Value> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 31)?;
        let fm = iso_to_his_mdy(&f.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;
        let tm = iso_to_his_mdy(&t.format("%Y-%m-%d").to_string()).map_err(AppError::Validation)?;
        let sql = format!(
            "Use KMCH_Billing; EXEC ASTIL_RevenueReport_QB_New \
             @Fromdate='{fm}', @Todate='{tm}', @SessionCompanyId='1', @ReportType='1', \
             @BillType='', @Matrix='1', @RevenueType='3', @Headerid='', @Serviceid='', \
             @CompanyId='', @OrderingDocid='0', @HeaderGroupid='', @PaidFlag='2', \
             @UserDeptId='0', @GroupBy='0'"
        );
        let raw = self.client.run_query(&sql).await?;
        let cleaned: Vec<Value> = raw.iter().map(clean_matrix_row).collect();
        let total: f64 = cleaned.iter().map(|r| num(r, &["Total"])).sum();
        Ok(json!({
            "from": f.format("%Y-%m-%d").to_string(),
            "to": t.format("%Y-%m-%d").to_string(),
            "total_revenue": (total * 100.0).round() / 100.0,
            "groups": cleaned
        }))
    }

    pub async fn get_billing_collections(&self, from_iso: &str, to_iso: &str) -> AppResult<Value> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 93)?;
        let sql = format!(
            "Use KMCH_Billing; \
             SELECT CASE WHEN br.bBill_Type = 1 THEN 'OP' ELSE 'IP' END AS scope, \
               CASE br.bAdv WHEN 1 THEN 'Advance' WHEN 2 THEN 'Split/Adjustment' ELSE 'Bill Receipt' END AS receipt_kind, \
               ISNULL(pm.cPay_Mode, 'Counter Cash / Default') AS pay_mode, \
               COUNT(*) AS receipt_count, ROUND(SUM(ISNULL(br.iRept_Amt, 0)), 2) AS total_collected \
             FROM Bill_Rept br \
             LEFT JOIN Mast_PaymentMode pm ON pm.iPay_Mode_Id = br.ipay_mode_id \
             WHERE CONVERT(date, br.dRept_dt) BETWEEN CONVERT(date, '{}') AND CONVERT(date, '{}') \
             GROUP BY br.bBill_Type, br.bAdv, pm.cPay_Mode \
             ORDER BY scope, receipt_kind, total_collected DESC",
            f.format("%Y-%m-%d"),
            t.format("%Y-%m-%d")
        );
        let rows = self.client.run_query(&sql).await?;
        let total: f64 = rows.iter().map(|r| num(r, &["total_collected"])).sum();
        Ok(json!({
            "from": f.format("%Y-%m-%d").to_string(),
            "to": t.format("%Y-%m-%d").to_string(),
            "total_collected": (total * 100.0).round() / 100.0,
            "breakdown": rows
        }))
    }

    pub async fn get_billing_statistics(&self, from_iso: &str, to_iso: &str) -> AppResult<Value> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 93)?;
        let fs = f.format("%Y-%m-%d").to_string();
        let ts = t.format("%Y-%m-%d").to_string();
        let z_id = assert_int_str(&self.zpatient_type_id, "zpatient_type_id")?;

        let op_sql = format!(
            "Use KMCH_Billing; \
             SELECT COUNT(*) AS bills, COUNT(DISTINCT bh.iPat_Id) AS unique_patients, \
               ROUND(SUM(ISNULL(bh.iBill_Tot_Amt, 0)), 2) AS gross_amt, \
               ROUND(SUM(ISNULL(bh.iTax_Amt, 0)), 2) AS tax_amt, \
               ROUND(SUM(ISNULL(bh.iOutStanding_Amt, 0)), 2) AS outstanding_amt \
             FROM Bill_Header bh \
             LEFT JOIN kmch_frontoffice.dbo.Mast_OP_Admission oa ON oa.iOP_id = bh.iOP_Id \
             WHERE bh.bActive = 1 AND ISNULL(bh.bBill_Cancel, 0) = 0 \
               AND ISNULL(oa.iOP_Pat_Type_Id, 0) <> {z_id} \
               AND CONVERT(date, bh.dBill_dt) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}')"
        );
        let ip_sql = format!(
            "Use KMCH_Billing; \
             SELECT COUNT(*) AS bills, ROUND(SUM(ISNULL(ib.iBill_Tot_Amt, 0)), 2) AS gross_amt, \
               ROUND(SUM(ISNULL(ib.iPayable_Amt, 0)), 2) AS payable_amt \
             FROM IP_Bill_Header ib \
             INNER JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = ib.iIP_Id \
             WHERE ib.bActive = 1 AND mip.iIP_Pat_Type_Id <> {z_id} \
               AND CONVERT(date, ib.dBill_dt) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}')"
        );
        let adv_sql = format!(
            "Use KMCH_Billing; \
             SELECT COUNT(*) AS advances, ROUND(SUM(ISNULL(a.iAdv_Amt, 0)), 2) AS total_adv \
             FROM Advance_Payment a \
             LEFT JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = a.iIP_Id \
             WHERE a.bActive = 1 AND ISNULL(mip.iIP_Pat_Type_Id, 0) <> {z_id} \
               AND CONVERT(date, a.dAdv_Rec_Date) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}')"
        );
        let conc_sql = format!(
            "Use KMCH_Billing; \
             SELECT (SELECT ISNULL(ROUND(SUM(iConc_Amt), 2), 0) FROM Bill_Concession WHERE bActive = 1 AND CONVERT(date, dCon_Voucher_Dt) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}')) AS op_concession, \
                    (SELECT ISNULL(ROUND(SUM(iConc_Tot_Amt), 2), 0) FROM IP_Bill_Concession WHERE bActive = 1 AND CONVERT(date, dCon_Voucher_Dt) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}')) AS ip_concession, \
                    (SELECT ISNULL(ROUND(SUM(iRefund_Amt), 2), 0) FROM Bill_Refund_Dtl WHERE CONVERT(date, dRefund_Dtl_Dt) BETWEEN CONVERT(date, '{fs}') AND CONVERT(date, '{ts}')) AS op_refunds"
        );

        let (op_r, ip_r, adv_r, conc_r) = tokio::try_join!(
            self.client.run_query(&op_sql),
            self.client.run_query(&ip_sql),
            self.client.run_query(&adv_sql),
            self.client.run_query(&conc_sql),
        )?;

        Ok(json!({
            "from": fs,
            "to": ts,
            "classification": "original (excludes ZPATIENT ID 62)",
            "source": "live intraday tables (Bill_Header, IP_Bill_Header, Advance_Payment)",
            "op_billing": op_r.first().cloned().unwrap_or(json!({})),
            "ip_billing": ip_r.first().cloned().unwrap_or(json!({})),
            "advances": adv_r.first().cloned().unwrap_or(json!({})),
            "concessions_and_refunds": conc_r.first().cloned().unwrap_or(json!({}))
        }))
    }

    pub async fn get_outstanding_receivables(&self) -> AppResult<Value> {
        let sql = "Use KMCH_Billing; \
                   SELECT TOP 30 ISNULL(NULLIF(cos_source, ''), 'UNKNOWN') AS source_type, \
                     ISNULL(NULLIF(cos_source_name, ''), 'UNKNOWN') AS source_name, \
                     COUNT(*) AS unpaid_bills, \
                     ROUND(SUM(ISNULL(iOutStanding_Amt, 0)), 2) AS orig_os_amt, \
                     ROUND(SUM(ISNULL(iBal_Amt, 0)), 2) AS balance_due \
                   FROM Bill_Outstanding \
                   WHERE bPaid = 0 AND ISNULL(iBal_Amt, 0) > 0 \
                   GROUP BY cos_source, cos_source_name \
                   ORDER BY balance_due DESC";
        let rows = self.client.run_query(sql).await?;
        let total_due: f64 = rows.iter().map(|r| num(r, &["balance_due"])).sum();
        let unpaid_bills: i64 = rows.iter().map(|r| json_i64(r, &["unpaid_bills"])).sum();
        Ok(json!({
            "unpaid_bills": unpaid_bills,
            "total_balance_due": (total_due * 100.0).round() / 100.0,
            "by_source": rows
        }))
    }

    pub async fn get_patient_bills(&self, identifier: &str) -> AppResult<Value> {
        let id = identifier.trim();
        let (op_where, ip_where) = if id.to_ascii_uppercase().starts_with("IP") {
            let ip = sanitize_ip_no(id)?;
            ("1=0".to_string(), format!("mip.iIP_Reg_No = '{ip}'"))
        } else if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
            let reg = sanitize_sql_text(id, 24);
            (
                format!("CAST(mp.iReg_No AS varchar(30)) = '{reg}'"),
                format!("CAST(mp.iReg_No AS varchar(30)) = '{reg}'"),
            )
        } else {
            let name = sanitize_sql_text(id, 40);
            (
                format!("mp.cPat_Name LIKE '%{name}%'"),
                format!("mp.cPat_Name LIKE '%{name}%'"),
            )
        };
        let op_sql = format!(
            "Use KMCH_Billing; \
             SELECT TOP 20 bh.iBill_No AS bill_no, CONVERT(varchar(19), bh.dBill_dt, 120) AS bill_dt, \
               CAST(mp.iReg_No AS varchar(30)) AS uhid, bh.iBill_Tot_Amt AS total_amt, \
               bh.iTax_Amt AS tax_amt, bh.iOutStanding_Amt AS outstanding_amt \
             FROM Bill_Header bh \
             LEFT JOIN kmch_frontoffice.dbo.Mast_Patient mp ON mp.iPat_id = bh.iPat_Id \
             WHERE bh.bActive = 1 AND ISNULL(bh.bBill_Cancel, 0) = 0 AND {op_where} \
             ORDER BY bh.dBill_dt DESC"
        );
        let ip_sql = format!(
            "Use KMCH_Billing; \
             SELECT TOP 20 ib.iBill_No AS bill_no, CONVERT(varchar(19), ib.dBill_dt, 120) AS bill_dt, \
               mip.iIP_Reg_No AS ip_no, CAST(mp.iReg_No AS varchar(30)) AS uhid, \
               ib.iBill_Tot_Amt AS total_amt, ib.iPayable_Amt AS payable_amt, ib.bOS AS has_outstanding \
             FROM IP_Bill_Header ib \
             INNER JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = ib.iIP_Id \
             LEFT JOIN kmch_frontoffice.dbo.Mast_Patient mp ON mp.iPat_id = ib.iPat_Id \
             WHERE ib.bActive = 1 AND {ip_where} \
             ORDER BY ib.dBill_dt DESC"
        );
        let (op_bills, ip_bills) = tokio::try_join!(self.client.run_query(&op_sql), self.client.run_query(&ip_sql))?;
        Ok(json!({ "identifier": id, "op_bills": op_bills, "ip_bills": ip_bills }))
    }

    pub async fn get_ip_running_charges(&self, ip_no: &str) -> AppResult<Value> {
        let cip = sanitize_ip_no(ip_no)?;
        let sql = format!(
            "Use KMCH_Billing; \
             SELECT TOP 100 sl.cHeader_Name AS header_name, sl.cService_Name AS service_name, \
               CONVERT(varchar(19), sl.dService_dt, 120) AS service_dt, \
               sl.iQty AS qty, sl.iService_Rate AS rate, sl.iTot_Service_Rate AS total_amt, \
               sl.iTax_Value AS tax_amt, sl.iBill_Hdr_id AS linked_bill_hdr_id \
             FROM IP_Service_Log sl \
             INNER JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = sl.iIP_id \
             WHERE sl.bActive = 1 AND mip.iIP_Reg_No = '{cip}' \
             ORDER BY sl.dService_dt DESC"
        );
        let rows = self.client.run_query(&sql).await?;
        let unbilled_total: f64 = rows
            .iter()
            .filter(|r| json_i64(r, &["linked_bill_hdr_id"]) == 0)
            .map(|r| num(r, &["total_amt"]))
            .sum();
        Ok(json!({
            "ip_no": cip,
            "count": rows.len(),
            "unbilled_total": (unbilled_total * 100.0).round() / 100.0,
            "charges": rows
        }))
    }

    pub async fn get_refund_history(&self, from_iso: &str, to_iso: &str) -> AppResult<Vec<Value>> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 93)?;
        let sql = format!(
            "Use KMCH_Billing; \
             SELECT TOP 50 iRefund_Dtl_id AS refund_id, CONVERT(varchar(19), dRefund_Dtl_Dt, 120) AS refund_dt, \
               iRefund_Amt AS refund_amt, iRefund_Qty AS qty, ISNULL(cRemarks, '') AS remarks \
             FROM Bill_Refund_Dtl \
             WHERE CONVERT(date, dRefund_Dtl_Dt) BETWEEN CONVERT(date, '{}') AND CONVERT(date, '{}') \
             ORDER BY dRefund_Dtl_Dt DESC",
            f.format("%Y-%m-%d"),
            t.format("%Y-%m-%d")
        );
        self.client.run_query(&sql).await
    }

    pub async fn get_bed_availability(&self, ward_filter: Option<&str>) -> AppResult<Value> {
        let wc = if let Some(w) = ward_filter.filter(|s| !s.trim().is_empty()) {
            format!(" AND mw.cWard_Desc LIKE '%{}%'", sanitize_sql_text(w, 40))
        } else {
            String::new()
        };
        let sql = format!(
            "Use kmch_frontoffice; \
             SELECT mw.cWard_Desc AS ward, \
               COUNT(*) AS total_beds, \
               SUM(CASE WHEN ISNULL(mb.bOccStatus, 0) = 1 THEN 1 ELSE 0 END) AS occupied_beds, \
               SUM(CASE WHEN ISNULL(mb.bOccStatus, 0) = 0 THEN 1 ELSE 0 END) AS vacant_beds \
             FROM Mast_BedMaster mb \
             INNER JOIN Mast_Ward mw ON mw.iWard_id = mb.iWard_id \
             WHERE mb.bActive = 1 AND mw.bActive = 1{wc} \
             GROUP BY mw.cWard_Desc \
             ORDER BY mw.cWard_Desc"
        );
        let rows = self.client.run_query(&sql).await?;
        let total: i64 = rows.iter().map(|r| json_i64(r, &["total_beds"])).sum();
        let occ: i64 = rows.iter().map(|r| json_i64(r, &["occupied_beds"])).sum();
        Ok(json!({
            "total_beds": total,
            "occupied_beds": occ,
            "vacant_beds": total - occ,
            "occupancy_pct": if total > 0 { ((occ as f64 / total as f64) * 1000.0).round() / 10.0 } else { 0.0 },
            "by_ward": rows
        }))
    }

    // ─── RADIOLOGY & PACS (KMCH_Radiology) ───────────────────────────────────

    pub async fn search_radiology_reports(
        &self,
        patient_opt: Option<&str>,
        from_iso: &str,
        to_iso: &str,
        modality: Option<&str>,
        status: Option<&str>,
    ) -> AppResult<Value> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 93)?;
        let from_s = f.format("%Y-%m-%d").to_string();
        let to_next_s = (t + Duration::days(1)).format("%Y-%m-%d").to_string();

        // Live radiology orders live in kmch_frontoffice.EMR_Rad_Orders / EMR_Rad_Order_Dtl,
        // with PACS dispatch status in KMCH_Radiology..PACS_Denormalize_info_Log.
        // (KMCH_Radiology..PACS_Denormalize_info and PACS_Result_info are empty in this instance.)
        let pat_clause = if let Some(p) = patient_opt.filter(|s| !s.trim().is_empty()) {
            let cp = sanitize_sql_text(p, 40);
            if p.trim().to_ascii_uppercase().starts_with("IP") {
                format!(" AND mip.iIP_Reg_No = '{}'", sanitize_ip_no(p)?)
            } else if p.trim().chars().all(|c| c.is_ascii_digit()) {
                format!(" AND mp.iReg_No = '{cp}'")
            } else {
                format!(" AND mp.cPat_Name LIKE '%{cp}%'")
            }
        } else {
            String::new()
        };
        let modality_clause = if let Some(m) = modality.filter(|s| !s.trim().is_empty()) {
            let low = m.trim().to_ascii_lowercase();
            let group = if low.contains("x-ray") || low.contains("xray") || low == "dx" || low.contains("radiograph") {
                "DX"
            } else if low.contains("ultra") || low == "us" || low == "usg" {
                "US"
            } else if low.contains("mri") || low == "mr" {
                "MR"
            } else if low.contains("ct") {
                "CT"
            } else if low.contains("function") {
                "FUNCTIONAL TEST"
            } else {
                ""
            };
            if group.is_empty() {
                let clean = sanitize_sql_text(m, 30);
                format!(" AND UPPER(ISNULL(pg.cGroup_Name, '')) LIKE UPPER('%{clean}%')")
            } else {
                format!(" AND UPPER(ISNULL(pg.cGroup_Name, '')) = '{group}'")
            }
        } else {
            String::new()
        };
        let status_clause = match status.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("pending") | Some("not approved") | Some("awaiting") => {
                " AND ISNULL(d.bApproved, 0) = 0".to_string()
            }
            Some("approved") | Some("completed") => " AND ISNULL(d.bApproved, 0) = 1".to_string(),
            Some("urgent") => " AND ISNULL(d.bUrgent, 0) = 1".to_string(),
            _ => String::new(),
        };

        let sql = format!(
            "Use kmch_frontoffice; \
             SELECT TOP 100 o.iEMR_Rad_Order_id AS order_id, o.cEMR_RadNo AS rad_no, \
               CONVERT(varchar(19), o.dEMR_Rad_Order_Dt, 120) AS order_dt, \
               CASE WHEN ISNULL(o.iIP_id, 0) > 0 THEN 'IP' ELSE 'OP' END AS scope, \
               mp.iReg_No AS uhid, ISNULL(mip.iIP_Reg_No, '') AS ip_no, \
               mp.cPat_Name AS patient_name, mp.cSex AS gender, \
               ISNULL(pg.cGroup_Name, '') AS modality, ISNULL(rp.cProc_Name, '') AS procedure_name, \
               ISNULL(o.cDoc_Name, '') AS ordering_doctor, \
               ISNULL(d.bUrgent, 0) AS is_urgent, ISNULL(d.bApproved, 0) AS approved, \
               ISNULL(d.bFrontOffice_Approval, 0) AS fo_approved, \
               ISNULL(d.cScan_Description, '') AS scan_description, \
               ISNULL(pacs.bPACS_Status, 0) AS pacs_status, \
               CONVERT(varchar(19), pacs.dSent_dt, 120) AS pacs_sent_dt, \
               COUNT(*) OVER() AS total_matches \
             FROM EMR_Rad_Orders o \
             INNER JOIN EMR_Rad_Order_Dtl d ON d.iEMR_Rad_Order_id = o.iEMR_Rad_Order_id \
             LEFT JOIN Mast_Patient mp ON mp.iPat_id = o.iPat_id \
             LEFT JOIN Mast_IP_Admission mip ON mip.iIP_id = o.iIP_id \
             LEFT JOIN KMCH_Radiology.dbo.Mast_Proc rp ON rp.iProc_id = d.iProc_id \
             LEFT JOIN KMCH_Radiology.dbo.Proc_Group pg ON pg.iProc_Group_id = rp.iProc_Group_id \
             OUTER APPLY ( \
               SELECT TOP 1 l.bPACS_Status, l.dSent_dt \
               FROM KMCH_Radiology.dbo.PACS_Denormalize_info_Log l \
               WHERE l.iEMR_Rad_Order_Dtl_id = d.iEMR_Rad_Order_Dtl_id \
               ORDER BY l.dSent_dt DESC \
             ) pacs \
             WHERE o.bActive = 1 \
               AND o.dEMR_Rad_Order_Dt >= CONVERT(date, '{from_s}') \
               AND o.dEMR_Rad_Order_Dt < CONVERT(date, '{to_next_s}'){pat_clause}{modality_clause}{status_clause} \
             ORDER BY o.dEMR_Rad_Order_Dt DESC"
        );
        let rows = self.client.run_query(&sql).await?;
        let total_matches = rows
            .first()
            .map(|r| json_i64(r, &["total_matches"]))
            .unwrap_or(0);
        let cleaned: Vec<Value> = rows
            .into_iter()
            .map(|r| {
                json!({
                    "order_id": json_str(&r, &["order_id"]),
                    "rad_no": json_str(&r, &["rad_no"]),
                    "order_dt": json_str(&r, &["order_dt"]),
                    "scope": json_str(&r, &["scope"]),
                    "uhid": json_str(&r, &["uhid"]),
                    "ip_no": json_str(&r, &["ip_no"]),
                    "patient_name": strip_html(&json_str(&r, &["patient_name"])),
                    "gender": json_str(&r, &["gender"]),
                    "modality": json_str(&r, &["modality"]),
                    "procedure_name": json_str(&r, &["procedure_name"]),
                    "ordering_doctor": json_str(&r, &["ordering_doctor"]),
                    "is_urgent": json_i64(&r, &["is_urgent"]),
                    "approved": json_i64(&r, &["approved"]),
                    "fo_approved": json_i64(&r, &["fo_approved"]),
                    "scan_description": json_str(&r, &["scan_description"]),
                    "pacs_status": json_i64(&r, &["pacs_status"]),
                    "pacs_sent_dt": json_str(&r, &["pacs_sent_dt"])
                })
            })
            .collect();
        let showing = cleaned.len();
        let effective_total = total_matches.max(showing as i64);
        let truncated = effective_total > showing as i64;
        let note = if truncated {
            format!("Showing the latest {showing} of {effective_total} matching radiology studies. Do NOT report {showing} as the total.")
        } else {
            String::new()
        };
        Ok(json!({
            "from": f.format("%Y-%m-%d").to_string(),
            "to": t.format("%Y-%m-%d").to_string(),
            "count": effective_total,
            "total_count": effective_total,
            "showing": showing,
            "truncated": truncated,
            "note": note,
            "studies": cleaned
        }))
    }

    pub async fn get_radiology_statistics(&self, from_iso: &str, to_iso: &str) -> AppResult<Value> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 93)?;
        let from_s = f.format("%Y-%m-%d").to_string();
        let to_next_s = (t + Duration::days(1)).format("%Y-%m-%d").to_string();
        let sql = format!(
            "Use kmch_frontoffice; \
             SELECT ISNULL(pg.cGroup_Name, 'UNKNOWN') AS modality, COUNT(*) AS total_items, \
               SUM(CASE WHEN ISNULL(o.iIP_id, 0) > 0 THEN 1 ELSE 0 END) AS ip_items, \
               SUM(CASE WHEN ISNULL(o.iIP_id, 0) = 0 THEN 1 ELSE 0 END) AS op_items, \
               SUM(CASE WHEN ISNULL(d.bUrgent, 0) = 1 THEN 1 ELSE 0 END) AS urgent_items, \
               SUM(CASE WHEN ISNULL(d.bApproved, 0) = 1 THEN 1 ELSE 0 END) AS approved_items, \
               SUM(CASE WHEN ISNULL(d.bApproved, 0) = 0 THEN 1 ELSE 0 END) AS pending_items \
             FROM EMR_Rad_Orders o \
             INNER JOIN EMR_Rad_Order_Dtl d ON d.iEMR_Rad_Order_id = o.iEMR_Rad_Order_id \
             LEFT JOIN KMCH_Radiology.dbo.Mast_Proc rp ON rp.iProc_id = d.iProc_id \
             LEFT JOIN KMCH_Radiology.dbo.Proc_Group pg ON pg.iProc_Group_id = rp.iProc_Group_id \
             WHERE o.bActive = 1 \
               AND o.dEMR_Rad_Order_Dt >= CONVERT(date, '{from_s}') \
               AND o.dEMR_Rad_Order_Dt < CONVERT(date, '{to_next_s}') \
             GROUP BY ISNULL(pg.cGroup_Name, 'UNKNOWN') \
             ORDER BY total_items DESC"
        );
        let rows = self.client.run_query(&sql).await?;
        let mut total = 0i64;
        let mut approved = 0i64;
        let mut pending = 0i64;
        let mut urgent = 0i64;
        let mut by_modality: Vec<Value> = Vec::new();
        for r in rows {
            let tot = json_i64(&r, &["total_items"]);
            total += tot;
            approved += json_i64(&r, &["approved_items"]);
            pending += json_i64(&r, &["pending_items"]);
            urgent += json_i64(&r, &["urgent_items"]);
            by_modality.push(json!({
                "modality": json_str(&r, &["modality"]),
                "total_items": tot,
                "ip_items": json_i64(&r, &["ip_items"]),
                "op_items": json_i64(&r, &["op_items"]),
                "urgent_items": json_i64(&r, &["urgent_items"]),
                "approved_items": json_i64(&r, &["approved_items"]),
                "pending_items": json_i64(&r, &["pending_items"])
            }));
        }
        Ok(json!({
            "from": f.format("%Y-%m-%d").to_string(),
            "to": t.format("%Y-%m-%d").to_string(),
            "stats": {
                "total_studies": total,
                "approved_reports": approved,
                "pending_reports": pending,
                "urgent_items": urgent
            },
            "by_modality": by_modality
        }))
    }

    pub async fn get_lab_daily_statistics(&self, from_iso: &str, to_iso: &str) -> AppResult<Value> {
        let f = assert_iso_date(from_iso)?;
        let t = assert_iso_date(to_iso)?;
        let (f, t) = clamp_date_range(f, t, 190)?;
        let from_s = f.format("%Y-%m-%d").to_string();
        let to_next_s = (t + Duration::days(1)).format("%Y-%m-%d").to_string();
        let sql = format!(
            "Use KMCH_Lab; \
             SELECT COUNT(*) AS total_tests, \
               SUM(CASE WHEN ISNULL(bApproved, 0) = 1 THEN 1 ELSE 0 END) AS completed_tests, \
               SUM(CASE WHEN ISNULL(bApproved, 0) = 0 THEN 1 ELSE 0 END) AS pending_tests, \
               AVG(CASE WHEN dApprove_time IS NOT NULL AND dCreate_dt IS NOT NULL THEN DATEDIFF(minute, dCreate_dt, dApprove_time) ELSE NULL END) AS avg_tat_minutes \
             FROM Task_List_Dtl \
             WHERE dCreate_dt >= CONVERT(date, '{from_s}') \
               AND dCreate_dt < CONVERT(date, '{to_next_s}')"
        );
        let rows = self.client.run_query(&sql).await?;
        Ok(json!({
            "from": f.format("%Y-%m-%d").to_string(),
            "to": t.format("%Y-%m-%d").to_string(),
            "stats": rows.first().cloned().unwrap_or(json!({}))
        }))
    }
}

pub fn default_today_iso() -> String {
    ist_today().format("%Y-%m-%d").to_string()
}
