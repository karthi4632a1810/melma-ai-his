# MAPIMS / BB15SE HIS — Hospital Overall Analytics AI Playbook (`KMCH_EMR` Excluded)

> **Purpose:** Plug-and-play **AI Knowledge / RAG / Tool-Calling Playbook** for answering hospital-wide analytics and ranking questions accurately, live, and fast — e.g.:
> - *"Which patient visited the most in our hospital? Give top 3."*
> - *"Top departments / doctors / surgeries / lab tests / medicines / suppliers."*
> - *"Today's overall hospital snapshot, peak hours, LOS, readmissions, OP→IP conversion, bed occupancy, revenue, outstanding, diet, and active user sessions."*
>
> **Critical AI Rules:**
> 1. **Always query LIVE — never answer from cached examples or stale docs.**
> 2. **Zero real patient/employee/supplier records & zero credentials** are stored in this file. All parameters use placeholders (`<N>`, `<FROM_ISO>`, `<TO_ISO>`, `<FROM_MDY>`, `<TO_MDY>`, `<ID_LIST>`).
> 3. **Never use `KMCH_EMR`.** (Note: `EMR_Rad_Orders*` and `EMR_Diet*` reside inside **`kmch_frontoffice`**, NOT `KMCH_EMR`.)
> 4. **Always exclude `ZPATIENT` (`62`)** for real/original hospital analytics (`<> 62`), and state clearly that `ZPATIENT = 62` was excluded.

---

## 1. AI Execution Protocol & Anti-Timeout Rules

### Endpoint & Response Parsing

- **Primary URL (HTTPS):** `https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`
- **LAN URL (HTTP):** `http://192.168.103.37/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`
- **Method / Header:** `POST` · `Content-Type: application/json; charset=UTF-8`
- **Body:** `{ "strCon": "BB_CONSTR", "strQuery": "<READ_ONLY_TSQL>" }`
- **Response:** Double-encoded JSON — parse `response.d` with `JSON.parse()` / `json.loads()`.
- **Server Clock:** IST (`+05:30`). Stored procedures use **`MM/DD/YYYY`** (or `MM/DD/YYYY HH:mm`); `WHERE` date clauses use **`YYYY-MM-DD`** / `DATEADD(day, -30, CAST(GETDATE() AS date))`.

### Mandatory Anti-Timeout Optimization Rules (5M+ Row Tables!)

`Mast_OP_Admission` has **`5.38M+`** rows, `Task_List_Dtl` has **`6.93M+`**, `Stock_Ctrl_Register` has **`2.53M+`**, and `PatMeds_Issue_Dtl` has **`2.06M+`**. QueryBuilder returns **`HTTP 500`** on queries taking `> ~30s`. Always:

1. **Aggregate by integer ID FIRST** inside a CTE (`SELECT TOP N iPat_id, COUNT(*) ... GROUP BY iPat_id ORDER BY ... DESC`).
2. **Join display tables (`Mast_Patient`, `Mast_Doctor`, `Mast_Dept`, `Drug_Brand`, `Mast_Proc`) ONLY on the outer `TOP N` rows.**
3. **Never call scalar UDFs** (like `dbo.AgeINT(dDob, GETDATE())`) inside a `GROUP BY` over millions of rows — compute approximate age in the outer `SELECT` via `DATEDIFF(year, mp.dDob, GETDATE())` (noting it may differ by ±1 year depending on birthday).
4. **Always avoid `CONVERT(date, indexed_col)`** in huge range filters when possible — prefer `col >= DATEADD(day, -30, CAST(GETDATE() AS date))` for index friendliness.
5. **Read-only guard:** Never execute `INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`, `TRUNCATE`, `CREATE`, `MERGE`, `GRANT`, `REVOKE`, or write ASMX methods.
6. **Privacy guard:** Never output `MOBILE`, `WhatsApp No`, `Address`, `EMAIL`, `ABHA ID`, `RELIGION`, `MLC`, passwords, `cSession_Id`, supplier bank/PAN/IFSC, or employee bank/PAN/Aadhaar/salary/medical columns.

### Live vs Stale/Empty Table Cheat Sheet (So AI Never Picks a Dead Table)

| Domain | **Use (Live)** | **Avoid (Stale / Empty / Batch)** |
| :--- | :--- | :--- |
| IP Census | `kmch_frontoffice..CensusRpt_KMCTC_new` (`@ReportType='1'` / `'2'`) | `Fo_Rpt_IPPatdetailsprint_QB @Status='0'` for total active (it returns admissions in range only) |
| OP Attendance | `kmch_frontoffice..Fo_Rpt_OPPatdetailsprint_QB`, `Mast_OP_Admission`, `OPStatisticsView` | — |
| Billing (Today) | `KMCH_Billing..Bill_Header`, `IP_Bill_Header`, `Bill_Rept`, `ASTIL_RevenueReport_QB_New` | `KMCH_Billing..Bill_Statement` (nightly EOD batch — 0 rows for today) |
| Stores / PO / GRN | `KMCH_Pharmacy..Pharma_Store`, `PO_Hdr`, `GRN_Temp_Hdr`, `GRN_Hdr`, `Item_Batchwise_Stk` | `Kmch_Inventory` (minimal shell), `KMCH_CSSD` (stale `2018`) |
| Historical Stock | `ASTIL_Stock..PH_Item_Batchwise_StkDailyBackup` (`dStk_dt`) | `ASTIL_Stock..Stk_Item_Close` (stale `2018`) |
| Radiology | `kmch_frontoffice..EMR_Rad_Orders` / `EMR_Rad_Order_Dtl` + `KMCH_Radiology..PACS_Denormalize_info_Log` | `KMCH_Radiology..PACS_Result_info` (`0` rows), `Task_List_Dtl` (stale `2026-05-18`) |
| OT Surgeries | `KMCH_OT..OT_Booking_Proc` → `Mast_Surgery` | `Pat_OT_Booking.iSurgery_id` (often blank), `CathLab_*` (`0` rows) |
| Diet | `kmch_frontoffice..EMR_Diet` / `EMR_Diet_Dtl` + `KMCH_Dietary` masters | — |
| HR / Attendance | `KMCH_HR..Mast_Employee`, `MIS_Category_Datewise_Entry`, `kmch_frontoffice..Mast_Users` / `Mast_Log_User` | `Emp_Attendance`, `A00061_Emp_Salary` (`0` rows), `Emp_Leave` (stale `2025-04`), `Emp_DutyRoster_Day` (stale `2025-04`) |

---

## 2. Hospital-Wide Analytics Playbooks (`Q1`–`Q20`)

### Q1. "Which patient visited the most in our hospital? (Top 3 / Top N)"

**Intent:** Return **3 tables**: **Combined (OP + IP)**, **OP Only**, and **IP Only** — excluding `ZPATIENT = 62`, active records, `iReg_No > 0`.

**Step 1 — OP Top 15 (aggregate `iPat_id` first — fast!):**
```sql
Use kmch_frontoffice;
;WITH TopOP AS (
  SELECT TOP 15 iPat_id, COUNT(*) AS op_visits,
    CONVERT(varchar(10), MIN(dOP_dt), 121) AS first_visit,
    CONVERT(varchar(10), MAX(dOP_dt), 121) AS last_visit
  FROM Mast_OP_Admission
  WHERE bActive = 1 AND iOP_Pat_Type_Id <> 62
  GROUP BY iPat_id
  ORDER BY op_visits DESC
)
SELECT t.iPat_id, mp.iReg_No AS reg_no, LTRIM(RTRIM(mp.cPat_Name)) AS pat_name,
  mp.cSex AS sex, DATEDIFF(year, mp.dDob, GETDATE()) AS approx_age,
  t.op_visits, t.first_visit, t.last_visit
FROM TopOP t
INNER JOIN Mast_Patient mp ON mp.iPat_id = t.iPat_id
WHERE mp.bActive = 1 AND mp.iReg_No > 0
ORDER BY t.op_visits DESC;
```

**Step 2 — IP Top 15:**
```sql
Use kmch_frontoffice;
;WITH TopIP AS (
  SELECT TOP 15 iPat_id, COUNT(*) AS ip_admissions,
    CONVERT(varchar(10), MIN(dIP_dt), 121) AS first_adm,
    CONVERT(varchar(10), MAX(dIP_dt), 121) AS last_adm
  FROM Mast_IP_Admission
  WHERE bActive = 1 AND iIP_Pat_Type_Id <> 62
  GROUP BY iPat_id
  ORDER BY ip_admissions DESC
)
SELECT t.iPat_id, mp.iReg_No AS reg_no, LTRIM(RTRIM(mp.cPat_Name)) AS pat_name,
  mp.cSex AS sex, DATEDIFF(year, mp.dDob, GETDATE()) AS approx_age,
  t.ip_admissions, t.first_adm, t.last_adm
FROM TopIP t
INNER JOIN Mast_Patient mp ON mp.iPat_id = t.iPat_id
WHERE mp.bActive = 1 AND mp.iReg_No > 0
ORDER BY t.ip_admissions DESC;
```

**Step 3 — Exact Combined (OP + IP) over the Union of Candidate `iPat_id`s (`<ID_LIST>`):**
```sql
Use kmch_frontoffice;
SELECT mp.iPat_id, mp.iReg_No AS reg_no, LTRIM(RTRIM(mp.cPat_Name)) AS pat_name,
  mp.cSex AS sex, DATEDIFF(year, mp.dDob, GETDATE()) AS approx_age,
  (SELECT COUNT(*) FROM Mast_OP_Admission oa WHERE oa.iPat_id = mp.iPat_id AND oa.bActive = 1 AND oa.iOP_Pat_Type_Id <> 62) AS op_visits,
  (SELECT COUNT(*) FROM Mast_IP_Admission ip WHERE ip.iPat_id = mp.iPat_id AND ip.bActive = 1 AND ip.iIP_Pat_Type_Id <> 62) AS ip_admissions
FROM Mast_Patient mp
WHERE mp.iPat_id IN (<ID_LIST>)
ORDER BY (
  (SELECT COUNT(*) FROM Mast_OP_Admission oa WHERE oa.iPat_id = mp.iPat_id AND oa.bActive = 1 AND oa.iOP_Pat_Type_Id <> 62) +
  (SELECT COUNT(*) FROM Mast_IP_Admission ip WHERE ip.iPat_id = mp.iPat_id AND ip.bActive = 1 AND ip.iIP_Pat_Type_Id <> 62)
) DESC;
```

> **Exactness Proof Rule for AI:** Let `rank_k_total` be the `#N` combined total. Check:
> - `min(TopOP.op_visits) + max(TopIP.ip_admissions) < rank_k_total`
> - `min(TopIP.ip_admissions) + max(TopOP.op_visits) < rank_k_total`
> If both hold, the Top N combined is **mathematically exact** across the entire database. If not, expand `TOP 15` to `TOP 100`.

**Step 4 — Main Departments for the Top `<TOP_ID_LIST>` (OP & IP):**
```sql
Use kmch_frontoffice;
SELECT oa.iPat_id, ISNULL(md.cDept_Name, 'NONE') AS dept, COUNT(*) AS cnt
FROM Mast_OP_Admission oa
LEFT JOIN Mast_Doctor doc ON doc.iDoc_id = oa.iDoc_id
LEFT JOIN Mast_Dept md ON md.iDept_id = doc.iDept_id
WHERE oa.bActive = 1 AND oa.iOP_Pat_Type_Id <> 62 AND oa.iPat_id IN (<TOP_ID_LIST>)
GROUP BY oa.iPat_id, md.cDept_Name
ORDER BY oa.iPat_id, cnt DESC;
```

**Output Format:** Three Markdown tables (Combined Top N, OP Top N, IP Top N) showing Rank, Patient Name, `REG NO`, Sex/Approx Age, OP, IP, Total, Date Range, Main Dept. **Omit** phone, address, ABHA, religion, MLC. Mention if top repeat patients are recurring Nephrology/Dialysis/Gen Med follow-ups.

---

### Q2. "Most visited patients this month / year / date range"

Same SQL as **Q1**, adding `AND dOP_dt >= '<FROM_ISO>' AND dOP_dt < DATEADD(day, 1, '<TO_ISO>')` (OP) and `AND dIP_dt >= '<FROM_ISO>' AND dIP_dt < DATEADD(day, 1, '<TO_ISO>')` (IP).

---

### Q3. "Today's overall hospital snapshot (OP, IP, Admissions, Discharges, Active)"

1. **IP Census (Original):** `Use kmch_frontoffice; EXEC CensusRpt_KMCTC_new @Fromdate='<MM/DD/YYYY> 00:00', @Todate='<MM/DD/YYYY> 23:59', @DeptId='0', @wardid='0', @ReportType='1', @PatientType='1,2,3,4,6,10,52';`
2. **IP Census (All incl. `ZPATIENT=62`):** same with `@PatientType=''`.
3. **OP Summary:**
   ```sql
   Use kmch_frontoffice;
   SELECT COUNT(*) AS total_visits, COUNT(DISTINCT iReg_No) AS unique_patients,
     SUM(CASE WHEN iOP_Pat_Type_Id <> 62 THEN 1 ELSE 0 END) AS orig_visits,
     SUM(CASE WHEN iOP_Pat_Type_Id = 62 THEN 1 ELSE 0 END) AS zpat_visits,
     SUM(CASE WHEN iOP_Pat_Type_Id <> 62 AND bNew = 1 THEN 1 ELSE 0 END) AS orig_new,
     SUM(CASE WHEN iOP_Pat_Type_Id <> 62 AND bNew = 0 THEN 1 ELSE 0 END) AS orig_review
   FROM OPStatisticsView
   WHERE CONVERT(date, dOP_dt) = CONVERT(date, GETDATE());
   ```

---

### Q4. "Top departments by OP visits" *(verified: 188 ms)*

```sql
Use kmch_frontoffice;
SELECT TOP 10 ISNULL(md.cDept_Name, 'NONE') AS dept, COUNT(*) AS op_visits
FROM Mast_OP_Admission oa
LEFT JOIN Mast_Doctor doc ON doc.iDoc_id = oa.iDoc_id
LEFT JOIN Mast_Dept md ON md.iDept_id = doc.iDept_id
WHERE oa.bActive = 1 AND oa.iOP_Pat_Type_Id <> 62
  AND oa.dOP_dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
GROUP BY md.cDept_Name
ORDER BY op_visits DESC;
```

---

### Q5. "Top doctors by OP consultations" *(verified: 101 ms)*

```sql
Use kmch_frontoffice;
;WITH TopDoc AS (
  SELECT TOP 10 iDoc_id, COUNT(*) AS op_visits
  FROM Mast_OP_Admission
  WHERE bActive = 1 AND iOP_Pat_Type_Id <> 62 AND iDoc_id > 0
    AND dOP_dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
  GROUP BY iDoc_id ORDER BY op_visits DESC
)
SELECT d.cDocName, md.cDept_Name, t.op_visits
FROM TopDoc t
LEFT JOIN Mast_Doctor d ON d.iDoc_id = t.iDoc_id
LEFT JOIN Mast_Dept md ON md.iDept_id = d.iDept_id
ORDER BY t.op_visits DESC;
```

---

### Q6. "Peak OP hours / busiest day of week" *(verified: 84 ms)*

```sql
Use kmch_frontoffice;
SELECT DATEPART(hour, dOP_dt) AS hour_24, COUNT(*) AS visits
FROM Mast_OP_Admission
WHERE bActive = 1 AND iOP_Pat_Type_Id <> 62
  AND dOP_dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
GROUP BY DATEPART(hour, dOP_dt)
ORDER BY hour_24;
-- For busiest day of week, replace DATEPART(hour, dOP_dt) with DATENAME(weekday, dOP_dt)
```

---

### Q7. "Average & max length of stay (LOS) by department" *(verified: 145 ms)*

```sql
Use kmch_frontoffice;
SELECT TOP 15 ISNULL(md.cDept_Name, 'NONE') AS dept, COUNT(*) AS discharges,
  CAST(AVG(CAST(DATEDIFF(hour, ip.dIP_dt, d.dDischarge_Dt) AS float)) / 24.0 AS decimal(6,2)) AS avg_los_days,
  MAX(DATEDIFF(day, ip.dIP_dt, d.dDischarge_Dt)) AS max_los_days
FROM Mast_Pat_Discharge d
INNER JOIN Mast_IP_Admission ip ON ip.iIP_id = d.iIP_id
LEFT JOIN Mast_Dept md ON md.iDept_id = ip.iDept_id
WHERE d.bActive = 1 AND ip.bActive = 1 AND ip.iIP_Pat_Type_Id <> 62
  AND d.dDischarge_Dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
  AND d.dDischarge_Dt >= ip.dIP_dt
GROUP BY md.cDept_Name
ORDER BY discharges DESC;
```

---

### Q8. "30-day IP readmissions count" *(verified: 375 ms)*

```sql
Use kmch_frontoffice;
;WITH IPSeq AS (
  SELECT ip.iPat_id, ip.iIP_id, ip.dIP_dt, d.dDischarge_Dt,
    LAG(d.dDischarge_Dt) OVER (PARTITION BY ip.iPat_id ORDER BY ip.dIP_dt) AS prev_dis
  FROM Mast_IP_Admission ip
  LEFT JOIN Mast_Pat_Discharge d ON d.iIP_id = ip.iIP_id AND d.bActive = 1
  WHERE ip.bActive = 1 AND ip.iIP_Pat_Type_Id <> 62
)
SELECT COUNT(*) AS readmissions_30d
FROM IPSeq
WHERE prev_dis IS NOT NULL
  AND dIP_dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
  AND DATEDIFF(day, prev_dis, dIP_dt) BETWEEN 0 AND 30;
```

---

### Q9. "OP-to-IP direct conversion rate" *(verified)*

```sql
Use kmch_frontoffice;
SELECT COUNT(*) AS total_op_30d,
  SUM(CASE WHEN iAdmission_Cat = 1 THEN 1 ELSE 0 END) AS direct_ip_count,
  CAST(100.0 * SUM(CASE WHEN iAdmission_Cat = 1 THEN 1 ELSE 0 END) / NULLIF(COUNT(*), 0) AS decimal(5,2)) AS conversion_pct
FROM Mast_OP_Admission
WHERE bActive = 1 AND iOP_Pat_Type_Id <> 62
  AND dOP_dt >= DATEADD(day, -30, CAST(GETDATE() AS date));
```

---

### Q10. "New vs Review OP ratio & unique patients"

```sql
Use kmch_frontoffice;
SELECT COUNT(*) AS total_visits, COUNT(DISTINCT iPat_id) AS unique_patients,
  SUM(CASE WHEN bNew = 1 THEN 1 ELSE 0 END) AS new_visits,
  SUM(CASE WHEN bNew = 0 THEN 1 ELSE 0 END) AS review_visits
FROM Mast_OP_Admission
WHERE bActive = 1 AND iOP_Pat_Type_Id <> 62
  AND dOP_dt >= DATEADD(day, -30, CAST(GETDATE() AS date));
```

---

### Q11. "Live ward bed occupancy % (most / least occupied wards)"

```sql
Use kmch_frontoffice;
SELECT mw.cWard_Desc AS ward_name, COUNT(mb.iBed_id) AS total_beds,
  SUM(CASE WHEN mb.bOccStatus = 2 THEN 1 ELSE 0 END) AS occupied_beds,
  SUM(CASE WHEN mb.bOccStatus = 1 THEN 1 ELSE 0 END) AS vacant_beds,
  CAST(ROUND(100.0 * SUM(CASE WHEN mb.bOccStatus = 2 THEN 1 ELSE 0 END) / NULLIF(COUNT(mb.iBed_id), 0), 1) AS decimal(5,1)) AS occ_pct
FROM Mast_Ward mw
INNER JOIN Mast_BedMaster mb ON mb.iWard_id = mw.iWard_id AND mb.bActive = 1 AND ISNULL(mb.iTempBed, 0) = 0
WHERE mw.bActive = 1
GROUP BY mw.cWard_Desc
ORDER BY occ_pct DESC, occupied_beds DESC;
```

---

### Q12. "Most ordered lab tests" *(verified: 373 ms)*

```sql
Use KMCH_Lab;
;WITH TopProc AS (
  SELECT TOP 10 iProc_id, COUNT(*) AS order_count
  FROM Task_List_Dtl
  WHERE dCreate_dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
  GROUP BY iProc_id ORDER BY order_count DESC
)
SELECT mp.cProc_Name AS test_name, t.order_count
FROM TopProc t
LEFT JOIN Mast_Proc mp ON mp.iProc_id = t.iProc_id
ORDER BY t.order_count DESC;
```

---

### Q13. "Top radiology modalities (live)"

```sql
Use kmch_frontoffice;
SELECT pg.cGroup_Name AS modality, COUNT(*) AS total_items,
  SUM(CASE WHEN ISNULL(o.iIP_id, 0) > 0 THEN 1 ELSE 0 END) AS ip_items,
  SUM(CASE WHEN ISNULL(o.iIP_id, 0) = 0 THEN 1 ELSE 0 END) AS op_items,
  SUM(CASE WHEN d.bUrgent = 1 THEN 1 ELSE 0 END) AS urgent_items
FROM EMR_Rad_Orders o
INNER JOIN EMR_Rad_Order_Dtl d ON d.iEMR_Rad_Order_id = o.iEMR_Rad_Order_id
LEFT JOIN KMCH_Radiology.dbo.Mast_Proc mp ON mp.iProc_id = d.iProc_id
LEFT JOIN KMCH_Radiology.dbo.Proc_Group pg ON pg.iProc_Group_id = mp.iProc_Group_id
WHERE o.bActive = 1 AND o.dEMR_Rad_Order_Dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
GROUP BY pg.cGroup_Name
ORDER BY total_items DESC;
```

---

### Q14. "Top booked surgeries & busiest OTs" *(verified)*

> **Important:** Use **`OT_Booking_Proc.iProc_id` → `Mast_Surgery.iSurgery_id`**, NOT `Pat_OT_Booking.iSurgery_id` (which is often blank).

```sql
Use KMCH_OT;
SELECT TOP 10 ISNULL(ms.cSurgery_Name, 'NONE') AS surgery_name, COUNT(*) AS bookings
FROM Pat_OT_Booking b
INNER JOIN OT_Booking_Proc bp ON bp.iPat_OT_Booking_id = b.iPat_OT_Booking_id
LEFT JOIN Mast_Surgery ms ON ms.iSurgery_id = bp.iProc_id
WHERE b.bActive = 1 AND b.dReq_Frm_Dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
GROUP BY ms.cSurgery_Name
ORDER BY bookings DESC;
```

---

### Q15. "Most dispensed medicines (last 30d)" *(verified: 648 ms)*

```sql
Use KMCH_Pharmacy;
;WITH TopDrug AS (
  SELECT TOP 10 bs.iDrug_Brand_id, SUM(ISNULL(d.iTransfer_Qty, 0)) AS total_qty
  FROM PatMeds_Issue pm
  INNER JOIN PatMeds_Issue_Dtl d ON d.iPatMeds_Issue_id = pm.iPatMeds_Issue_id
  INNER JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = d.iBatch_Stk_Dtl_id
  WHERE pm.bActive = 1 AND ISNULL(pm.iPat_type_id, 0) <> 62
    AND pm.dPatMeds_Issue_dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
  GROUP BY bs.iDrug_Brand_id ORDER BY total_qty DESC
)
SELECT db.cDrug_Brand AS drug_name, t.total_qty
FROM TopDrug t
LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = t.iDrug_Brand_id
ORDER BY t.total_qty DESC;
```

---

### Q16. "Highest-value stores & near-expiry / expired stock"

```sql
Use KMCH_Pharmacy;
SELECT ps.cPharma_Str_Name AS store_name, ps.iStr_Type,
  COUNT(*) AS active_batches,
  ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iPO_Price, 0)), 2) AS cost_value,
  SUM(CASE WHEN bs.dExp_dt < GETDATE() THEN 1 ELSE 0 END) AS expired_batches,
  SUM(CASE WHEN bs.dExp_dt BETWEEN GETDATE() AND DATEADD(day, 90, GETDATE()) THEN 1 ELSE 0 END) AS exp_90d_batches
FROM Item_Batchwise_Stk bs
INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id
WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0
GROUP BY ps.cPharma_Str_Name, ps.iStr_Type
ORDER BY cost_value DESC;
```

---

### Q17. "Top suppliers by GRN spend (last 30d)" *(verified: 69 ms)*

```sql
Use KMCH_Pharmacy;
SELECT TOP 10 sup.iSupplier_id, sup.cSupplier_Name AS supplier_name,
  COUNT(*) AS grn_count, ROUND(SUM(ISNULL(g.iGRN_Total, 0)), 2) AS total_spend
FROM GRN_Hdr g
LEFT JOIN Supplier sup ON sup.iSupplier_id = g.iSupplier_id
WHERE g.bActive = 1 AND g.dGRN_dt >= DATEADD(day, -30, CAST(GETDATE() AS date))
GROUP BY sup.iSupplier_id, sup.cSupplier_Name
ORDER BY total_spend DESC;
```
*(Never return `cBankAcNo`, `cBankIFSC`, `cBankName`, or `Cpan`.)*

---

### Q18. "Today's hospital revenue, collections & unpaid outstanding"

```sql
-- Revenue Matrix (strip '&nbsp;' from day headers!)
Use KMCH_Billing;
EXEC ASTIL_RevenueReport_QB_New
  @Fromdate = '<MM/DD/YYYY>', @Todate = '<MM/DD/YYYY>',
  @SessionCompanyId = '1', @ReportType = '1', @BillType = '', @Matrix = '1',
  @RevenueType = '3', @Headerid = '', @Serviceid = '', @CompanyId = '',
  @OrderingDocid = '0', @HeaderGroupid = '', @PaidFlag = '2', @UserDeptId = '0', @GroupBy = '0';

-- Total unpaid receivables
Use KMCH_Billing;
SELECT COUNT(*) AS unpaid_bills, ROUND(SUM(ISNULL(iBal_Amt, 0)), 2) AS total_balance_due
FROM Bill_Outstanding
WHERE bPaid = 0 AND ISNULL(iBal_Amt, 0) > 0;
```

---

### Q19. "Daily diet orders & delivery rate"

```sql
Use kmch_frontoffice;
SELECT ds.cSessionName AS meal_session, COUNT(*) AS orders_today,
  SUM(CASE WHEN d.dDeliver_dt IS NOT NULL THEN 1 ELSE 0 END) AS delivered
FROM EMR_Diet_Dtl d
INNER JOIN EMR_Diet h ON h.iEMR_Diet_id = d.iEMR_Diet_id
LEFT JOIN KMCH_Dietary.dbo.Mast_DietSession ds ON ds.iSession_ID = d.iSession
WHERE h.bActive = 1 AND ISNULL(h.bDiet_Cancel, 0) = 0
  AND CONVERT(date, d.dReqd_Dt) = CONVERT(date, GETDATE())
GROUP BY ds.cSessionName
ORDER BY orders_today DESC;
```

---

### Q20. "Active users by role & currently logged-in users today (no secrets!)"

```sql
-- Top active roles
Use kmch_frontoffice;
SELECT TOP 15 r.cRole_Name, COUNT(*) AS active_users
FROM Mast_Users u
LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
WHERE u.bActive = 1
GROUP BY r.cRole_Name
ORDER BY active_users DESC;

-- Today's logged-in count (no cSession_Id!)
Use kmch_frontoffice;
SELECT COUNT(*) AS sessions_today, COUNT(DISTINCT iUser_id) AS unique_users,
  COUNT(DISTINCT cIPaddress) AS unique_ips
FROM Mast_Log_User
WHERE CONVERT(date, dLogin_Time) = CONVERT(date, GETDATE());
```

---

## 3. Complete Documentation Suite Index

| File | Coverage |
| :--- | :--- |
| [OP_IP_FULL_DATA_GUIDE.md](OP_IP_FULL_DATA_GUIDE.md) | OP, IP, Lab Report PDF & Discharge Summary PDF |
| [PHARMACY_BILLING_FULL_DATA_GUIDE.md](PHARMACY_BILLING_FULL_DATA_GUIDE.md) | Pharmacy & Billing |
| [WARD_LAB_OT_RADIOLOGY_DIET_FULL_DATA_GUIDE.md](WARD_LAB_OT_RADIOLOGY_DIET_FULL_DATA_GUIDE.md) | Ward, Lab, OT, Radiology & Diet |
| [IP_OP_PATIENT_FULL_FLOW.md](IP_OP_PATIENT_FULL_FLOW.md) | End-to-End IP & OP Patient Flow (`KMCH_EMR` excluded) |
| [HRMS_USER_FULL_DATA_GUIDE.md](HRMS_USER_FULL_DATA_GUIDE.md) | HRMS, Employees, Doctors, Users, Roles & Live Sessions |
| [STORES_INVENTORY_GRN_PHARMACY_FULL_GUIDE.md](STORES_INVENTORY_GRN_PHARMACY_FULL_GUIDE.md) | Stores, Inventory, GRN, Pharmacy & Linked Modules |
| **`HOSPITAL_OVERALL_ANALYTICS_AI_GUIDE.md`** | *(This file)* AI Playbook for Hospital-Wide Rankings & KPIs (`Q1`–`Q20`) |
