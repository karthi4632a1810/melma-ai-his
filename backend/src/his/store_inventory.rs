use serde_json::{json, Value};

use crate::{
    error::AppResult,
    his::guard::{assert_int_str, assert_iso_date, clamp_date_range, sanitize_sql_text},
    his::iso_to_his_mdy,
    his::pharmacy_billing::default_today_iso,
};

const MAX_DAYS: i32 = 90;

fn iso_range(from: Option<&str>, to: Option<&str>, max_days: i32) -> AppResult<(String, String)> {
    let today = default_today_iso();
    let from_iso = from.unwrap_or(&today);
    let to_iso = to.unwrap_or(from_iso);
    let f = assert_iso_date(from_iso)?;
    let t = assert_iso_date(to_iso)?;
    let (f, t) = clamp_date_range(f, t, max_days as i64)?;
    Ok((f.to_string(), t.to_string()))
}

fn parse_store_id(store_id: Option<&str>) -> AppResult<Option<i32>> {
    let raw = store_id.filter(|s| !s.trim().is_empty() && *s != "0");
    match raw {
        Some(s) => Ok(Some(assert_int_str(s, "store_id")?.parse::<i32>().map_err(|e| crate::error::AppError::Validation(e.to_string()))?)),
        None => Ok(None),
    }
}

fn mdy(iso: &str) -> AppResult<String> {
    iso_to_his_mdy(iso).map_err(|e| crate::error::AppError::Validation(e))
}

fn report_limit(limit: Option<i32>, max: i32, default: i32) -> i32 {
    limit.unwrap_or(default).clamp(1, max)
}

fn in_range(col: &str, from: &str, to: &str) -> String {
    format!("CONVERT(date, {col}) BETWEEN CONVERT(date, '{from}') AND CONVERT(date, '{to}')")
}

/// 1. All active stores with tier, parent, department and PO/GRN flags.
pub async fn get_store_directory(client: &crate::his::client::HisClient) -> AppResult<Vec<Value>> {
    let sql = r#"
Use KMCH_Pharmacy;
SELECT
  ps.iPharma_Str_id AS store_id,
  ps.cPharma_Str_Name AS store_name,
  ps.cPharma_Str_Short_Name AS short_name,
  ps.iStr_Type AS store_type,
  ps.iStr_Reports_To AS parent_store_id,
  p.cPharma_Str_Name AS parent_store_name,
  ps.iDept_id AS dept_id,
  md.cDept_Name AS dept_name,
  ps.iBilling AS billing_enabled,
  ps.iRaise_PO AS raise_po
FROM Pharma_Store ps
LEFT JOIN Pharma_Store p ON p.iPharma_Str_id = ps.iStr_Reports_To
LEFT JOIN kmch_frontoffice.dbo.Mast_Dept md ON md.iDept_id = ps.iDept_id
WHERE ps.bActive = 1
ORDER BY ps.iStr_Type, ps.cPharma_Str_Name;
"#;
    client.run_query(sql).await
}

/// 2. Store hierarchy summary: stores, items, batches and stock value by store type tier.
pub async fn get_store_hierarchy(client: &crate::his::client::HisClient) -> AppResult<Vec<Value>> {
    let sql = r#"
Use KMCH_Pharmacy;
SELECT
  ps.iStr_Type AS store_type_tier,
  COUNT(DISTINCT ps.iPharma_Str_id) AS active_stores,
  COUNT(DISTINCT bs.iDrug_Brand_id) AS distinct_items,
  COUNT(DISTINCT bs.iBatch_Stk_Dtl_id) AS batches_on_hand,
  ROUND(SUM(ISNULL(bs.iBatch_Qty, 0)), 2) AS total_units,
  ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iPO_Price, 0)), 2) AS cost_value,
  ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iMRP, 0)), 2) AS mrp_value,
  SUM(CASE WHEN bs.dExp_dt < GETDATE() THEN 1 ELSE 0 END) AS expired_batches,
  SUM(CASE WHEN bs.dExp_dt >= GETDATE() AND bs.dExp_dt < DATEADD(day, 90, GETDATE()) THEN 1 ELSE 0 END) AS expiring_90d_batches
FROM Pharma_Store ps
LEFT JOIN Item_Batchwise_Stk bs
  ON bs.iPharma_Str_id = ps.iPharma_Str_id AND bs.bActive = 1 AND bs.iBatch_Qty > 0
WHERE ps.bActive = 1
GROUP BY ps.iStr_Type
ORDER BY ps.iStr_Type;
"#;
    client.run_query(sql).await
}

/// 3. Stock valuation per store: batches, units, cost/MRP value and expiry exposure.
pub async fn get_store_valuation(
    client: &crate::his::client::HisClient,
    store_id: Option<i32>,
) -> AppResult<Vec<Value>> {
    let scope = match store_id {
        Some(s) => format!(" AND bs.iPharma_Str_id = {s}"),
        None => String::new(),
    };
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT ps.iPharma_Str_id AS store_id, ps.cPharma_Str_Name AS store_name, ps.iStr_Type AS store_type_tier, \
           COUNT(*) AS active_batches, \
           ROUND(SUM(ISNULL(bs.iBatch_Qty, 0)), 2) AS total_units, \
           ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iPO_Price, 0)), 2) AS cost_value, \
           ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iMRP, 0)), 2) AS mrp_value, \
           ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * (ISNULL(bs.iMRP, 0) - ISNULL(bs.iPO_Price, 0))), 2) AS margin_value, \
           SUM(CASE WHEN bs.dExp_dt < GETDATE() THEN 1 ELSE 0 END) AS expired_batches, \
           SUM(CASE WHEN bs.dExp_dt >= GETDATE() AND bs.dExp_dt < DATEADD(day, 90, GETDATE()) THEN 1 ELSE 0 END) AS expiring_90d_batches, \
           SUM(CASE WHEN sd.iReorder_Level IS NOT NULL AND bs.iBatch_Qty <= sd.iReorder_Level THEN 1 ELSE 0 END) AS reorder_batches \
         FROM Item_Batchwise_Stk bs \
         INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id \
         LEFT JOIN Item_Stk_Detail sd ON sd.iPharma_Str_id = bs.iPharma_Str_id AND sd.iDrug_Brand_id = bs.iDrug_Brand_id AND sd.bActive = 1 \
         WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0{scope} \
         GROUP BY ps.iPharma_Str_id, ps.cPharma_Str_Name, ps.iStr_Type \
         ORDER BY cost_value DESC"
    );
    client.run_query(&sql).await
}

/// 4. Live batch stock for a drug and/or store, with expiry and cost value.
pub async fn get_store_batch_stock(
    client: &crate::his::client::HisClient,
    drug: Option<&str>,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let mut clauses = vec![
        "bs.bActive = 1".to_string(),
        "bs.iBatch_Qty > 0".to_string(),
    ];
    if let Some(s) = parse_store_id(store_id)? {
        clauses.push(format!("bs.iPharma_Str_id = {s}"));
    }
    if let Some(d) = drug.filter(|s| !s.trim().is_empty()) {
        let cd = sanitize_sql_text(d, 40);
        clauses.push(format!(
            "db.cDrug_Brand LIKE '%{cd}%' OR dg.cDrug_Generic LIKE '%{cd}%'"
        ));
    }
    let lim = report_limit(Some(limit), 300, 60);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} ps.cPharma_Str_Name AS store_name, \
           db.cDrug_Brand AS drug_name, dg.cDrug_Generic AS generic_name, \
           bs.cBatch AS batch_no, CONVERT(varchar(10), bs.dExp_dt, 121) AS expiry_dt, \
           DATEDIFF(day, GETDATE(), bs.dExp_dt) AS days_to_expiry, \
           bs.iBatch_Qty AS qty_on_hand, bs.iFree_Qty AS free_qty, \
           ROUND(ISNULL(bs.iPO_Price, 0), 4) AS purchase_rate, \
           ROUND(ISNULL(bs.iMRP, 0), 2) AS mrp, \
           ROUND(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iPO_Price, 0), 2) AS stock_cost_value, \
           bs.iBatch_Stk_Dtl_id AS batch_stock_detail_id \
         FROM Item_Batchwise_Stk bs \
         INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id \
         LEFT JOIN Drug_Brand_Generic dbg ON dbg.iDrug_Brand_id = db.iDrug_Brand_id AND dbg.bActive = 1 \
         LEFT JOIN Drug_Generic dg ON dg.iDrug_Generic_id = dbg.iDrug_Generic_id AND dg.bActive = 1 \
         INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id \
         WHERE {} \
         ORDER BY bs.dExp_dt ASC",
        clauses.join(" AND ")
    );
    client.run_query(&sql).await
}

/// 5. Procurement and dispensing volume per store over a date range.
pub async fn get_store_flow_by_store(
    client: &crate::his::client::HisClient,
    from_iso: &str,
    to_iso: &str,
    store_id: Option<i32>,
) -> AppResult<Vec<Value>> {
    let (f, t) = iso_range(Some(from_iso), Some(to_iso), MAX_DAYS)?;
    let fm = mdy(&f)?;
    let tm = mdy(&t)?;
    let scope = match store_id {
        Some(s) => format!(" WHERE ps.iPharma_Str_id = {s}"),
        None => String::new(),
    };
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT ps.iPharma_Str_id AS store_id, ps.cPharma_Str_Name AS store_name, ps.iStr_Type AS store_type_tier, \
           COUNT(DISTINCT CASE WHEN po.bActive = 1 THEN po.iPO_id END) AS pos, \
           COUNT(DISTINCT CASE WHEN g.bActive = 1 THEN g.iGRN_id END) AS grns, \
           COUNT(DISTINCT CASE WHEN r.bActive = 1 THEN r.iStk_Req_id END) AS indents, \
           COUNT(DISTINCT CASE WHEN t.bActive = 1 THEN t.iStk_Transfer_Nt_id END) AS transfers, \
           COUNT(DISTINCT CASE WHEN pi.bActive = 1 THEN pi.iPatMeds_Issue_id END) AS dispenses \
         FROM Pharma_Store ps \
         LEFT JOIN PO_Hdr po ON po.iPharma_Str_id = ps.iPharma_Str_id AND po.bActive = 1 AND {} \
         LEFT JOIN GRN_Hdr g ON g.iPharma_Str_id = ps.iPharma_Str_id AND g.bActive = 1 AND {} \
         LEFT JOIN Stk_Request r ON r.iPharma_Str_id = ps.iPharma_Str_id AND r.bActive = 1 AND {} \
         LEFT JOIN Stk_Transfer_Note t ON t.iPharma_Str_id_To = ps.iPharma_Str_id AND t.bActive = 1 AND {} \
         LEFT JOIN PatMeds_Issue pi ON pi.iPharma_Str_id = ps.iPharma_Str_id AND {} AND ISNULL(pi.iPat_type_id, 0) <> 62 \
         {} \
         GROUP BY ps.iPharma_Str_id, ps.cPharma_Str_Name, ps.iStr_Type \
         ORDER BY dispenses DESC, store_id",
        in_range("po.dPO_Dt", &fm, &tm),
        in_range("g.dGRN_dt", &fm, &tm),
        in_range("r.dStk_Req_dt", &fm, &tm),
        in_range("t.dStk_Transfer_Nt_dt", &fm, &tm),
        in_range("pi.dCreate_dt", &fm, &tm),
        scope
    );
    client.run_query(&sql).await
}

/// 6. Reorder / low stock items per store using Item_Stk_Detail reorder levels.
pub async fn get_store_reorder(
    client: &crate::his::client::HisClient,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let mut where_clause =
        String::from("sd.iReorder_Level IS NOT NULL AND sd.iReorder_Level > 0 AND sd.iStk_On_Hand <= sd.iReorder_Level");
    if let Some(s) = parse_store_id(store_id)? {
        where_clause.push_str(&format!(" AND sd.iPharma_Str_id = {s}"));
    }
    let lim = report_limit(Some(limit), 200, 50);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} sd.iPharma_Str_id AS store_id, ps.cPharma_Str_Name AS store_name, \
           sd.iDrug_Brand_id AS drug_id, db.cDrug_Brand AS drug_name, \
           sd.iStk_On_Hand AS on_hand, sd.iReorder_Level AS reorder_level, \
           sd.iReorder_Qty AS reorder_qty, sd.iMax_Stk_Level AS max_stock, sd.iMin_Stk_Level AS min_stock, \
           sd.dLast_Issue_Dt AS last_issue_dt, sd.dLast_GRN_Dt AS last_grn_dt \
         FROM Item_Stk_Detail sd \
         INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = sd.iPharma_Str_id \
         INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = sd.iDrug_Brand_id \
         WHERE {where_clause} AND sd.bActive = 1 \
         ORDER BY (sd.iReorder_Level - sd.iStk_On_Hand) DESC"
    );
    client.run_query(&sql).await
}

/// 7. Expired / near-expiry batches per store.
pub async fn get_store_expired_batches(
    client: &crate::his::client::HisClient,
    days: i32,
    include_expired: bool,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let window = days.clamp(0, 365);
    let where_clause = if include_expired {
        String::from("bs.bActive = 1 AND bs.dExp_dt < GETDATE()")
    } else {
        format!(
            "bs.bActive = 1 AND bs.dExp_dt >= GETDATE() AND bs.dExp_dt < DATEADD(day, {window}, GETDATE())"
        )
    };
    let mut full = where_clause;
    if let Some(s) = parse_store_id(store_id)? {
        full.push_str(&format!(" AND bs.iPharma_Str_id = {s}"));
    }
    let lim = report_limit(Some(limit), 300, 100);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} ps.cPharma_Str_Name AS store_name, \
           db.cDrug_Brand AS drug_name, bs.cBatch AS batch_no, \
           CONVERT(varchar(10), bs.dExp_dt, 121) AS expiry_dt, \
           DATEDIFF(day, GETDATE(), bs.dExp_dt) AS days_to_expiry, \
           bs.iBatch_Qty AS qty_on_hand, bs.iMRP AS mrp, \
           ROUND(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iMRP, 0), 2) AS mrp_value \
         FROM Item_Batchwise_Stk bs \
         INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id \
         INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id \
         WHERE {full} AND bs.iBatch_Qty > 0 \
         ORDER BY bs.dExp_dt ASC"
    );
    client.run_query(&sql).await
}

/// 8. Stock as of a past date from the daily backup snapshot (ASTIL_Stock).
pub async fn get_stock_as_of(
    client: &crate::his::client::HisClient,
    date_iso: &str,
    store_id: Option<&str>,
) -> AppResult<Vec<Value>> {
    let d = assert_iso_date(date_iso)?;
    let scope = match parse_store_id(store_id)? {
        Some(s) => format!(" AND b.iPharma_Str_id = {s}"),
        None => String::new(),
    };
    let sql = format!(
        "Use ASTIL_Stock; \
         SELECT TOP 300 CONVERT(varchar(10), b.dStk_dt, 121) AS stock_date, \
           b.iPharma_Str_id AS store_id, ps.cPharma_Str_Name AS store_name, \
           db.cDrug_Brand AS drug_name, b.cBatch AS batch_no, \
           b.iBatch_Qty AS closing_qty, ROUND(ISNULL(b.iPO_Price, 0), 4) AS purchase_rate, \
           ROUND(ISNULL(b.iBatch_Qty, 0) * ISNULL(b.iPO_Price, 0), 2) AS stock_cost_value \
         FROM PH_Item_Batchwise_StkDailyBackup b \
         LEFT JOIN KMCH_Pharmacy.dbo.Pharma_Store ps ON ps.iPharma_Str_id = b.iPharma_Str_id \
         LEFT JOIN KMCH_Pharmacy.dbo.Drug_Brand db ON db.iDrug_Brand_id = b.iDrug_Brand_id \
         WHERE CONVERT(date, b.dStk_dt) = CONVERT(date, '{d}') AND b.iBatch_Qty > 0{scope} \
         ORDER BY b.iPharma_Str_id, db.cDrug_Brand"
    );
    let _ = d;
    client.run_query(&sql).await
}

/// 9. Ledger movements for one store on one date (bounded, read-only).
pub async fn get_store_ledger(
    client: &crate::his::client::HisClient,
    date_iso: &str,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let d = assert_iso_date(date_iso)?;
    let mut where_clause = format!(
        "r.bActive = 1 AND CONVERT(date, r.dTrans_dt) = CONVERT(date, '{d}')"
    );
    if let Some(s) = parse_store_id(store_id)? {
        where_clause.push_str(&format!(" AND r.iPharma_Str_id = {s}"));
    }
    let lim = report_limit(Some(limit), 300, 100);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} CONVERT(varchar(19), r.dTrans_dt, 120) AS trans_dt, \
           r.iTrans_Type AS trans_type, r.iTrans_no AS trans_no, \
           r.iPharma_Str_id AS from_store_id, pf.cPharma_Str_Name AS from_store_name, \
           r.iStr_id_To AS to_store_id, pt.cPharma_Str_Name AS to_store_name, \
           db.cDrug_Brand AS drug_name, bs.cBatch AS batch_no, \
           r.iTrans_qty AS qty, r.iBal_Qty AS balance_after, r.iBatch_Stk_Dtl_id AS batch_stock_detail_id \
         FROM Stock_Ctrl_Register r \
         LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = r.iDrug_Brand_id \
         LEFT JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = r.iBatch_Stk_Dtl_id \
         LEFT JOIN Pharma_Store pf ON pf.iPharma_Str_id = r.iPharma_Str_id \
         LEFT JOIN Pharma_Store pt ON pt.iPharma_Str_id = r.iStr_id_To \
         WHERE {where_clause} \
         ORDER BY r.dTrans_dt DESC"
    );
    let _ = d;
    client.run_query(&sql).await
}

/// 10. Department consumption for one store over a date range.
pub async fn get_store_department_usage(
    client: &crate::his::client::HisClient,
    from_iso: &str,
    to_iso: &str,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let (f, t) = iso_range(Some(from_iso), Some(to_iso), MAX_DAYS)?;
    let fm = mdy(&f)?;
    let tm = mdy(&t)?;
    let mut where_clause = format!(
        "u.dCreate_dt BETWEEN CONVERT(datetime, '{fm}') AND CONVERT(datetime, '{tm} 23:59:59')"
    );
    if let Some(s) = parse_store_id(store_id)? {
        where_clause.push_str(&format!(" AND u.iPharma_Str_id = {s}"));
    }
    let lim = report_limit(Some(limit), 300, 100);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} u.iStkDept_Usage_No AS usage_no, \
           ps.cPharma_Str_Name AS store_name, \
           db.cDrug_Brand AS drug_name, \
           u.iUsage_Qty AS usage_qty, u.cUsage_Reason AS usage_reason, \
           u.iUsage_Type AS usage_type, u.iIP_Id AS ip_id, \
           CONVERT(varchar(19), u.dCreate_dt, 120) AS created_at \
         FROM StkDept_Usage u \
         INNER JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = u.iBatch_Stk_Dtl_id \
         INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id \
         INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = u.iPharma_Str_id \
         WHERE {where_clause} \
         ORDER BY u.dCreate_dt DESC"
    );
    client.run_query(&sql).await
}

/// 11. Stock adjustments for a date range.
pub async fn get_store_adjustments(
    client: &crate::his::client::HisClient,
    from_iso: &str,
    to_iso: &str,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let (f, t) = iso_range(Some(from_iso), Some(to_iso), MAX_DAYS)?;
    let lim = report_limit(Some(limit), 300, 100);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} a.iStk_Adj_id AS adjustment_id, \
           ps.cPharma_Str_Name AS store_name, \
           a.iAdj_Qty AS adj_qty, a.iOP_Stk AS opening_stock, a.iTrns_Stk AS trans_stock, a.iCls_Stk AS closing_stock, \
           a.cAdj_Reason AS adj_reason, a.iAdj_Reason_Type AS reason_type, a.iStk_Adj_Mode AS mode, \
           CONVERT(varchar(19), a.dCreate_dt, 120) AS created_at \
         FROM Stk_Adj a \
         LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = a.iPharma_Str_id \
         WHERE CONVERT(date, a.dCreate_dt) BETWEEN CONVERT(date, '{f}') AND CONVERT(date, '{t}') \
         ORDER BY a.dCreate_dt DESC"
    );
    client.run_query(&sql).await
}

/// 12. Indent pipeline: request -> approval -> transfer note for a date range and optional store.
pub async fn get_indent_pipeline(
    client: &crate::his::client::HisClient,
    from_iso: &str,
    to_iso: &str,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let (f, t) = iso_range(Some(from_iso), Some(to_iso), MAX_DAYS)?;
    let fm = mdy(&f)?;
    let tm = mdy(&t)?;
    let mut where_clause = format!(
        "r.bActive = 1 AND CONVERT(date, r.dStk_Req_dt) BETWEEN CONVERT(date, '{fm}') AND CONVERT(date, '{tm}')"
    );
    if let Some(s) = parse_store_id(store_id)? {
        where_clause.push_str(&format!(
            " AND (r.iPharma_Str_id = {s} OR r.iPharma_Str_id_To = {s})"
        ));
    }
    let lim = report_limit(Some(limit), 200, 50);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} \
           r.iReq_no AS indent_no, CONVERT(varchar(19), r.dStk_Req_dt, 120) AS indent_dt, \
           pf.cPharma_Str_Name AS requesting_store, pt.cPharma_Str_Name AS supplying_store, \
           r.iReq_Status AS req_status, r.bUrgent AS is_urgent, \
           db.cDrug_Brand AS drug_name, rd.iReq_Qty AS req_qty, rd.iPending_Qty AS pending_qty, \
           a.iStk_App_No AS app_no, CONVERT(varchar(19), a.dStk_App_dt, 120) AS app_dt, \
           ad.iApprove_Qty AS approved_qty, \
           t.iStk_Transfer_Nt_id AS transfer_id, t.cRec_Issue_No AS issue_no, \
           CONVERT(varchar(19), t.dStk_Transfer_Nt_dt, 120) AS transfer_dt, \
           td.iTransfer_Qty AS transferred_qty \
         FROM Stk_Request r \
         INNER JOIN Stk_Request_Dtl rd ON rd.iStk_Req_id = r.iStk_Req_id \
         LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = rd.iDrug_Brand_id \
         LEFT JOIN Pharma_Store pf ON pf.iPharma_Str_id = r.iPharma_Str_id \
         LEFT JOIN Pharma_Store pt ON pt.iPharma_Str_id = r.iPharma_Str_id_To \
         LEFT JOIN Stk_Request_App a ON a.iStk_Req_id = r.iStk_Req_id \
         LEFT JOIN Stk_Request_App_Dtl ad ON ad.iStk_Req_App_id = a.iStk_Req_App_id AND ad.iStk_Request_Dtl_id = rd.iStk_Request_Dtl_id \
         LEFT JOIN Stk_Transfer_Note t ON t.iStk_Req_id = r.iStk_Req_id AND t.bActive = 1 \
         LEFT JOIN Stk_Transfer_Note_Dtl td ON td.iStk_Transfer_Nt_id = t.iStk_Transfer_Nt_id AND td.iStk_Request_Dtl_id = rd.iStk_Request_Dtl_id \
         WHERE {where_clause} \
         ORDER BY r.dStk_Req_dt DESC, r.iReq_no"
    );
    client.run_query(&sql).await
}

/// 13. PO -> temp GRN -> final GRN -> live batch stock trace for one store and date range.
pub async fn get_grn_trace(
    client: &crate::his::client::HisClient,
    from_iso: &str,
    to_iso: &str,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let (f, t) = iso_range(Some(from_iso), Some(to_iso), MAX_DAYS)?;
    let fm = mdy(&f)?;
    let tm = mdy(&t)?;
    let mut where_clause = format!(
        "g.bActive = 1 AND CONVERT(date, g.dGRN_dt) BETWEEN CONVERT(date, '{fm}') AND CONVERT(date, '{tm}')"
    );
    if let Some(s) = parse_store_id(store_id)? {
        where_clause.push_str(&format!(" AND g.iPharma_Str_id = {s}"));
    }
    let lim = report_limit(Some(limit), 300, 100);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} \
           po.iPO_No AS po_no, CONVERT(varchar(10), po.dPO_Dt, 121) AS po_dt, \
           gt.iGRN_Temp_No AS temp_grn_no, gt.cGRN_GatPass_No AS gate_pass_no, \
           g.iGRN_No AS grn_no, CONVERT(varchar(10), g.dGRN_dt, 121) AS grn_dt, \
           g.cInvNo AS invoice_no, \
           ps.cPharma_Str_Name AS receiving_store, \
           sup.cSupplier_Name AS supplier, \
           db.cDrug_Brand AS drug_name, gd.cBatch AS batch_no, \
           CONVERT(varchar(10), gd.dExp_Dt, 121) AS expiry_dt, \
           gd.iBatch_Qty AS recv_qty, gd.iFree_Qty AS free_qty, \
           gd.iPO_Price AS po_rate, gd.iMRP AS mrp, \
           bs.iBatch_Qty AS current_qty_on_hand, \
           g.iGRN_Total AS grn_total, g.bSentToAC AS sent_to_accounts \
         FROM GRN_Hdr g \
         INNER JOIN GRN_Dtl gd ON gd.iGRN_id = g.iGRN_id \
         LEFT JOIN GRN_Temp_Hdr gt ON gt.iGRN_Id = g.iGRN_id AND gt.bActive = 1 \
         LEFT JOIN PO_Hdr po ON po.iPO_id = g.iPO_id \
         LEFT JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = gd.iBatch_Stk_Dtl_id \
         LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = COALESCE(bs.iDrug_Brand_id, gd.iDrug_Brand_id) \
         LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = g.iPharma_Str_id \
         LEFT JOIN Supplier sup ON sup.iSupplier_id = g.iSupplier_id \
         WHERE {where_clause} \
         ORDER BY g.dGRN_dt DESC, gd.iGRN_dtl_id"
    );
    client.run_query(&sql).await
}

/// 14. Purchase orders for a date range and optional issuing store.
pub async fn get_purchase_orders_by_store(
    client: &crate::his::client::HisClient,
    from_iso: &str,
    to_iso: &str,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let (f, t) = iso_range(Some(from_iso), Some(to_iso), MAX_DAYS)?;
    let fm = mdy(&f)?;
    let tm = mdy(&t)?;
    let mut where_clause = format!(
        "po.bActive = 1 AND ISNULL(po.iPO_Reject, 0) = 0 AND CONVERT(date, po.dPO_Dt) BETWEEN CONVERT(date, '{fm}') AND CONVERT(date, '{tm}')"
    );
    if let Some(s) = parse_store_id(store_id)? {
        where_clause.push_str(&format!(" AND po.iPharma_Str_id = {s}"));
    }
    let lim = report_limit(Some(limit), 200, 50);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} \
           po.iPO_id AS po_id, po.iPO_No AS po_no, CONVERT(varchar(10), po.dPO_Dt, 121) AS po_dt, \
           ps.cPharma_Str_Name AS issuing_store, sup.cSupplier_Name AS supplier, \
           po.iPO_Status AS po_status, po.iGRN_Raised AS grn_raised, po.iPO_Sign AS po_signed, \
           ROUND(ISNULL(po.iPO_TotPrice, 0), 2) AS net_price, \
           ROUND(ISNULL(po.iPO_TotVat, 0), 2) AS tax_amt, \
           ROUND(ISNULL(po.iPO_Cost, 0), 2) AS total_cost, \
           COUNT(d.iPO_Dtl_id) AS line_items, \
           SUM(CASE WHEN ISNULL(d.iPending_Qty, 0) > 0 THEN 1 ELSE 0 END) AS pending_lines \
         FROM PO_Hdr po \
         LEFT JOIN PO_Dtl d ON d.iPO_id = po.iPO_id \
         LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = po.iPharma_Str_id \
         LEFT JOIN Supplier sup ON sup.iSupplier_id = po.iSupplier_id \
         WHERE {where_clause} \
         GROUP BY po.iPO_id, po.iPO_No, po.dPO_Dt, ps.cPharma_Str_Name, sup.cSupplier_Name, \
           po.iPO_Status, po.iGRN_Raised, po.iPO_Sign, po.iPO_TotPrice, po.iPO_TotVat, po.iPO_Cost \
         ORDER BY po.dPO_Dt DESC, po.iPO_No"
    );
    client.run_query(&sql).await
}

/// 15. GRN header list for a date range and optional receiving store.
pub async fn get_grn_receipts_by_store(
    client: &crate::his::client::HisClient,
    from_iso: &str,
    to_iso: &str,
    store_id: Option<&str>,
    limit: i32,
) -> AppResult<Vec<Value>> {
    let (f, t) = iso_range(Some(from_iso), Some(to_iso), MAX_DAYS)?;
    let fm = mdy(&f)?;
    let tm = mdy(&t)?;
    let mut where_clause = format!(
        "g.bActive = 1 AND CONVERT(date, g.dGRN_dt) BETWEEN CONVERT(date, '{fm}') AND CONVERT(date, '{tm}')"
    );
    if let Some(s) = parse_store_id(store_id)? {
        where_clause.push_str(&format!(" AND g.iPharma_Str_id = {s}"));
    }
    let lim = report_limit(Some(limit), 200, 50);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT TOP {lim} \
           g.iGRN_id AS grn_id, g.iGRN_No AS grn_no, CONVERT(varchar(10), g.dGRN_dt, 121) AS grn_dt, \
           g.cInvNo AS invoice_no, g.cDcNo AS dc_no, \
           sup.cSupplier_Name AS supplier, \
           ps.cPharma_Str_Name AS receiving_store, \
           g.iGRN_Amount AS net_amt, g.iGRN_Vat AS tax_amt, g.iGRN_Total AS total_amt, \
           g.bSentToAC AS sent_to_accounts, \
           CASE WHEN po.iPO_id IS NULL THEN 'No PO link' ELSE 'PO linked' END AS po_link_status \
         FROM GRN_Hdr g \
         LEFT JOIN Supplier sup ON sup.iSupplier_id = g.iSupplier_id \
         LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = g.iPharma_Str_id \
         LEFT JOIN PO_Hdr po ON po.iPO_id = g.iPO_id \
         WHERE {where_clause} \
         ORDER BY g.dGRN_dt DESC, g.iGRN_id"
    );
    client.run_query(&sql).await
}

/// 16. Distinct movement types observed in the live stock ledger.
///
// Stock_Ctrl_Register holds about 2.53M rows. Keep the lookback at 90 days
// so every report stays bounded, the same rule the other reports use.
pub async fn get_movement_types(client: &crate::his::client::HisClient, days: i32) -> AppResult<Vec<Value>> {
    let d = days.clamp(1, 90);
    let sql = format!(
        "Use KMCH_Pharmacy; \
         SELECT r.iTrans_Type AS trans_type, COUNT(*) AS move_count, \
           ROUND(SUM(ISNULL(r.iTrans_qty, 0)), 2) AS total_qty \
         FROM Stock_Ctrl_Register r \
         WHERE r.bActive = 1 AND CONVERT(date, r.dTrans_dt) >= DATEADD(day, -{d}, CONVERT(date, GETDATE())) \
         GROUP BY r.iTrans_Type \
         ORDER BY move_count DESC"
    );
    client.run_query(&sql).await
}

/// 17. Store dashboard snapshot for summary cards.
pub async fn get_store_dashboard(
    client: &crate::his::client::HisClient,
) -> AppResult<Value> {
    let stores = client
        .run_query("Use KMCH_Pharmacy; SELECT COUNT(*) AS active_stores FROM Pharma_Store WHERE bActive = 1")
        .await
        .ok()
        .and_then(|r| r.into_iter().next())
.and_then(|v| Some(v.get("active_stores").cloned().unwrap_or(Value::Null)));

    let valuation = get_store_valuation(client, None).await.unwrap_or_default();

    let total_cost: f64 = valuation
        .iter()
        .filter_map(|v| v.get("cost_value").and_then(|c| c.as_f64()))
        .sum();
    let total_units: f64 = valuation
        .iter()
        .filter_map(|v| v.get("total_units").and_then(|c| c.as_f64()))
        .sum();
    let expired_batches: i64 = valuation
        .iter()
        .filter_map(|v| v.get("expired_batches").and_then(|c| c.as_i64()))
        .sum();
    let expiring_batches: i64 = valuation
        .iter()
        .filter_map(|v| v.get("expiring_90d_batches").and_then(|c| c.as_i64()))
        .sum();
    let reorder_batches: i64 = valuation
        .iter()
        .filter_map(|v| v.get("reorder_batches").and_then(|c| c.as_i64()))
        .sum();

    let top_store = valuation
        .first()
        .map(|v| json!({"store_id": v.get("store_id"), "store_name": v.get("store_name"), "cost_value": v.get("cost_value")}))
        .unwrap_or(Value::Null);

    Ok(json!({
        "as_of": default_today_iso(),
        "active_stores": stores,
        "totals": {
            "stores_valued": valuation.len(),
            "total_units": (total_units * 100.0).round() / 100.0,
            "cost_value": (total_cost * 100.0).round() / 100.0,
            "expired_batches": expired_batches,
            "expiring_90d_batches": expiring_batches,
            "reorder_batches": reorder_batches
        },
        "top_store_by_cost": top_store,
        "by_store": valuation.iter().take(12).collect::<Vec<_>>()
    }))
}
