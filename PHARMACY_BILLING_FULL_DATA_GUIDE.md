# MAPIMS / BB15SE HIS — Complete Pharmacy & Billing Integration Guide

> **Purpose:** Self-contained technical specification for building another website or backend service that fetches **live Pharmacy (`KMCH_Pharmacy`) and Billing (`KMCH_Billing`) data** from the MAPIMS / BackBone HIS (`BB15SE`):
> - **Pharmacy:** OP/IP dispensing sales & counts, patient-level medicine bills & line items, sales returns, drug/generic master, multi-store batch stock, near-expiry/expired alerts, Purchase Orders (PO), GRN receipts, stock indents, suppliers, GST/audit reports
> - **Billing:** OP bills & line items, IP bills & unbilled `IP_Service_Log` charges, department/header-group revenue matrix, receipts & payment modes, advances & deposit usage, concessions, refunds, outstanding receivables (credit/corporate/insurance), service & tariff masters
>
> **Important:**
> - Contains **zero real patient records, zero real supplier bank details, and zero credentials**. All examples use synthetic placeholders (`<UHID>`, `<IP_NO>`, `<BILL_NO>`, `<IP_ID>`, `<STORE_ID>`, `<DRUG_ID>`).
> - Always call the BB15SE HIS from a **server-side backend** (never directly from browser JavaScript).
> - Never use the `KMCH_EMR` module (per repository rule).

---

## Table of Contents

1. [Connection, Base URLs & Envelope Format](#1-connection-base-urls--envelope-format)
2. [Database Overview & Cross-Database Join Map](#2-database-overview--cross-database-join-map)
3. [Mandatory Business Rules (ZPATIENT, Dates, Intraday vs EOD)](#3-mandatory-business-rules-zpatient-dates-intraday-vs-eod)
4. [Pharmacy Module (`KMCH_Pharmacy`) — Master Lookups & Stores](#4-pharmacy-module-kmch_pharmacy--master-lookups--stores)
5. [Pharmacy — OP/IP Dispensing, Sales, Returns & Receipts](#5-pharmacy--opip-dispensing-sales-returns--receipts)
6. [Pharmacy — Stock, Batch Inventory, Expiry, PO, GRN & Indents](#6-pharmacy--stock-batch-inventory-expiry-po-grn--indents)
7. [Pharmacy — Verified Views & Reporting Stored Procedures](#7-pharmacy--verified-views--reporting-stored-procedures)
8. [Billing Module (`KMCH_Billing`) — Master Lookups & Header Groups](#8-billing-module-kmch_billing--master-lookups--header-groups)
9. [Billing — OP Bills, Line Items, Packages & Receipts](#9-billing--op-bills-line-items-packages--receipts)
10. [Billing — IP Bills, Unbilled Services (`IP_Service_Log`) & Advances](#10-billing--ip-bills-unbilled-services-ip_service_log--advances)
11. [Billing — Concessions, Refunds & Outstanding Receivables](#11-billing--concessions-refunds--outstanding-receivables)
12. [Billing — Department Revenue & Reporting Stored Procedures](#12-billing--department-revenue--reporting-stored-procedures)
13. [Ready-to-Use Backend Code (Node.js, Python, cURL)](#13-ready-to-use-backend-code-nodejs-python-curl)
14. [Recommended Website REST API & `.env.example`](#14-recommended-website-rest-api--envexample)
15. [Security, Privacy & Read-Only Guardrails](#15-security-privacy--read-only-guardrails)
16. [Live Verification Snapshot & Troubleshooting](#16-live-verification-snapshot--troubleshooting)

---

## 1. Connection, Base URLs & Envelope Format

Direct SQL Server port `1433` is firewalled. All reads use the IIS/ASP.NET QueryBuilder web service:

| Environment | QueryBuilder POST Endpoint | Auth | Status (2026-12-26) |
| :--- | :--- | :---: | :--- |
| **Preferred (HTTPS Domain)** | `https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | None | Live & Working |
| **Internal Hospital LAN** | `http://192.168.103.37/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | None | Live & Working |
| **Alternate Wrapper** | `.../QueryBuilder/wsQueryBuilder.asmx/GetdatasetAll` | None | Live & Working |

- **HTTP Method:** `POST`
- **Header:** `Content-Type: application/json; charset=UTF-8`
- **Request Body:**
  ```json
  {
    "strCon": "BB_CONSTR",
    "strQuery": "Use KMCH_Billing; SELECT CONVERT(varchar(19), GETDATE(), 120) AS server_dt"
  }
  ```
- **Response Body (double-encoded JSON):**
  ```json
  { "d": "[{\"server_dt\":\"2026-12-26 15:22:42\"}]" }
  ```
  Parse `response.d` with `JSON.parse()` (JS) / `json.loads()` (Python) when `typeof d === 'string'`.

> **Blocked Write / DML Endpoints (NEVER USE):** `wsQueryBuilder.asmx/fnsave`, `fnUpdate`, `fnDelete`, and any `INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`, `TRUNCATE`, `CREATE`, `MERGE` SQL.

---

## 2. Database Overview & Cross-Database Join Map

Verified live object counts on 2026-12-26:

| Database | Tables | Views | Stored Procedures | Primary Domain |
| :--- | :---: | :---: | :---: | :--- |
| **`KMCH_Pharmacy`** | `457` | `78` | `1,327` | Drug catalog, multi-store batch stock, OP/IP dispensing, sales returns, PO, GRN, indents, GST |
| **`KMCH_Billing`** | `635` | `163` | `2,082` | OP bills, IP bills, IP service logs, receipts, advances, deposits, concessions, refunds, outstanding, revenue |
| **`kmch_frontoffice`** | — | — | — | Shared master joins: `Mast_Patient`, `Mast_OP_Admission`, `Mast_IP_Admission`, `Mast_Dept`, `Mast_Doctor`, `Mast_Ward` |

*(Other related finance/inventory DBs present on the same SQL instance: `ASTIL_Finance`, `Kmch_Inventory`, `MMH_Billing` — separate instance.)*

```mermaid
flowchart LR
  MP["kmch_frontoffice.Mast_Patient<br/>iPat_id | iReg_No (UHID)"]
  MOP["Mast_OP_Admission<br/>iOP_id | iPat_id"]
  MIP["Mast_IP_Admission<br/>iIP_id | iIP_Reg_No (IP NO)"]

  subgraph PHARM["KMCH_Pharmacy"]
    PI["PatMeds_Issue<br/>iPatMeds_Issue_id | iIssue_no"]
    PID["PatMeds_Issue_Dtl<br/>iBatch_Stk_Dtl_id"]
    PR["Bill_Rept (Pharmacy)<br/>iBill_Rept_No | iPatMeds_Issue_id"]
    SR["Sales_Return / Dtl<br/>iPatMeds_Issue_id"]
    BSTK["Item_Batchwise_Stk<br/>iBatch_Stk_Dtl_id | iDrug_Brand_id"]
    DB["Drug_Brand / Drug_Generic"]
    PO["PO_Hdr / PO_Dtl -> GRN_Hdr / GRN_Dtl"]
  end

  subgraph BILL["KMCH_Billing"]
    BH["Bill_Header (OP)<br/>iBill_Hdr_id | iBill_No"]
    BD["Bill_Dtl (Line Items)<br/>iService_id | bPackage"]
    IBH["IP_Bill_Header (IP)<br/>iBill_Hdr_id | iBill_No"]
    IBD["IP_Bill_Dtl / IP_Service_Log<br/>iIP_id | iBill_Hdr_id"]
    BR["Bill_Rept (Billing)<br/>iRept_id | ipay_mode_id | bAdv"]
    ADV["Advance_Payment -> Bill_Deposit_Usage"]
    OS["Bill_Outstanding -> Payment"]
    CONC["Bill_Concession / IP_Bill_Concession"]
  end

  MP --> PI
  MOP --> PI
  MIP --> PI
  PI --> PID
  PI --> PR
  PI --> SR
  PID --> BSTK
  BSTK --> DB
  PO --> BSTK

  MP --> BH
  MOP --> BH
  BH --> BD
  MIP --> IBH
  MIP --> IBD
  IBH --> IBD
  BH --> BR
  IBH --> BR
  MP --> ADV
  ADV --> BR
  BH --> OS
  BH --> CONC
  IBH --> CONC
```

### Core Cross-Database Join Keys

- `iPat_id` → joins `kmch_frontoffice.dbo.Mast_Patient` (`iReg_No` = UHID, `cPat_Name`, `cSex`)
- `iOP_id` → joins `kmch_frontoffice.dbo.Mast_OP_Admission`
- `iIP_id` → joins `kmch_frontoffice.dbo.Mast_IP_Admission` (`iIP_Reg_No` = IP NO)
- `iDept_id` / `iDepartment_id` → `kmch_frontoffice.dbo.Mast_Dept`
- `iDoc_id` / `iPerformed_Doc_Id` → `kmch_frontoffice.dbo.Mast_Doctor`
- `iPat_type_id` / `iConcession_Source_Id` → `KMCH_Billing.dbo.Mast_ConcessionSource`

---

## 3. Mandatory Business Rules (ZPATIENT, Dates, Intraday vs EOD)

1. **`ZPATIENT` ID is ALWAYS `62`** (`KMCH_Billing..Mast_ConcessionSource.iConcession_Source_Id = 62`).
   - Verified IDs: `1` General, `2` Employee, `3` Doctor, `4` Corporate, `6` Camp, `10` Employee Relative, `52` LOYALTY PROGRAM, **`62` ZPATIENT**.
   - **Original patients only:** exclude `62` (`ISNULL(iPat_type_id, 0) <> 62` in Pharmacy; join `Mast_IP_Admission` / `Mast_OP_Admission` to exclude `62` in Billing).
2. **Real-Time Intraday vs Nightly Batch Tables:**
   - **`KMCH_Billing..Bill_Statement`** is populated nightly/EOD (verified live on 2026-12-26 15:22 IST: max `dBill_dt` was `2026-12-25 23:58:33`, `0` rows for today). **Do NOT use `Bill_Statement` for today's live dashboard** — use `Bill_Header`, `IP_Bill_Header`, `Bill_Rept`, `Advance_Payment`, `Bill_Concession`, `IP_Bill_Concession`, `Bill_Refund_Dtl`, and `ASTIL_RevenueReport_QB_New`!
   - Use `Bill_Statement` / `Bill_DeNormalize` only for **completed prior days** and fast historical reports.
3. **Pharmacy Paying vs Credit Dispensing Behavior (Critical Live Finding):**
   - On 2026-12-26, **`PatMeds_Issue.iOP_id`** was `0` on OP pharmacy bills (`331` bills with `iIssue_Type_id = 1`, `bIssue_Type = 3`), whereas **`iIP_id > 0`** identified `177` IP credit bills (`iIssue_Type_id = 5`, `bIssue_Type = 2/4`).
   - **Do NOT identify OP pharmacy bills using `WHERE iOP_id > 0`!** Filter OP vs IP pharmacy using **`iPharma_Str_id`** (`6` = MAPIMS OP PHARMACY, `5` = MAPIMS IP PHARMACY, `3194` = UTHIRAMERUR STORES) and/or **`iIP_id > 0` vs `ISNULL(iIP_id, 0) = 0`**.
   - For subsidized/free Paying issues, `iBilled_Amt = 0` and `iDis_Amt` equals the full discounted sale value (`Bill_Rept.iRept_Amt = 0`). Report **Gross (`iIssue_Amt` / `iSel_Amt`), Discount (`iDis_Amt`), Tax (`iVat_Amt`), and Net Billed (`iBilled_Amt`)** separately!
4. **Always filter active / non-cancelled bills:**
   - `KMCH_Billing..Bill_Header`: `bActive = 1 AND ISNULL(bBill_Cancel, 0) = 0`
   - `KMCH_Pharmacy..PatMeds_Issue`: `bActive = 1`
   - `KMCH_Pharmacy..Sales_Return`: `bActive = 1`
   - `KMCH_Billing..Advance_Payment`, `Bill_Concession`, `IP_Bill_Concession`: `bActive = 1`
5. **Date Formats:**
   - Stored procedures (`EXEC ...`) expect **`MM/DD/YYYY`** (or **`MM/DD/YYYY HH:mm`** for datetime filters).
   - SQL Server clock is **IST (`+05:30`)**.
6. **Avoid unbounded scans on multi-million-row tables:** Always include a date filter or `TOP N` on `PatMeds_Issue_Dtl` (2.06M rows), `Item_Batchwise_Trans_Log` (2.01M), `Stock_Ctrl_Register` (2.52M), `RevenueReport_View_tbl` (5.47M), `IP_Bill_Dtl` (2.69M), `IP_Service_Log` (2.41M), and `Bill_Dtl` (1.68M).

---

## 4. Pharmacy Module (`KMCH_Pharmacy`) — Master Lookups & Stores

### 4.1 Stores (`Pharma_Store` — 175 Active Stores Verified 2026-12-26)

Key columns (38 total): `iPharma_Str_id`, `cPharma_Str_Name`, `cPharma_Str_Short_Name`, `iDept_id`, `iCompany_id`, `iStr_Reports_To`, `iStr_Type`, `iBilling`, `iRaise_PO`, `cDL_No`, `bActive`

| `iPharma_Str_id` | Store Name | Short Name | `iStr_Type` | Role |
| :---: | :--- | :---: | :---: | :--- |
| **`1`** | `CENTRAL DRUG STORE` | `CENDS` | `3` | Main warehouse / procurement |
| **`5`** | `MAPIMS IP PHARMACY` | `IP PHARM` | `3` | Inpatient dispensing |
| **`6`** | `MAPIMS OP PHARMACY` | `OP PHARM` | `3` | Outpatient dispensing |
| **`7`** | `OT STORE` | `OT Store` | `5` | Operation Theatre store |
| **`1005`** | `CSSD STORE` | `CSSD STORE` | `5` | CSSD consumables |
| **`2006`** | `INVENTORY STORE` | `INVEN` | `5` | General inventory |
| **`3194`** | `UTHIRAMERUR STORES` | `UTS` | `3` | Satellite clinic pharmacy |

```sql
Use KMCH_Pharmacy;
SELECT iPharma_Str_id, cPharma_Str_Name, cPharma_Str_Short_Name, iStr_Type, iBilling, iRaise_PO
FROM Pharma_Store
WHERE bActive = 1
ORDER BY iPharma_Str_id;
```

### 4.2 Issue Types (`Issue_Type` — Verified Live)

| `iIssue_Type_id` | `cIssue_Type` | `bActive` |
| :---: | :--- | :---: |
| `1` | `Paying` | `1` |
| `2` | `Deposits` | `1` |
| `3` | `Outstanding` | `1` |
| `4` | `Wholesale` | `1` |
| `5` | `Credit` | `1` |
| `6` | `Concession` | `1` |
| `7` | `Transfer` | `0` |

### 4.3 Drug Brand, Generic & Supplier Masters

- **`Drug_Brand`** (62 cols; `22,558` total / `22,322` active): `iDrug_Brand_id`, `cDrug_Brand`, `cDrug_Shrt_Name`, `cStrength`, `iUOM`, `cDrug_Pack_Qty`, `iManf_id`, `iDrug_Type`, `iFormulary`, `iOTC`, `iIsDrug`, `iSchedule_Type`, `iHigh_Risk`, `cHSNCode`, `bActive`
- **`Drug_Generic`** (8 cols; `2,421` rows): `iDrug_Generic_id`, `cDrug_Generic`, `cDrug_Generic_ShrtName`, `iDrug_Grp_id`, `bActive`
- **`Drug_Brand_Generic`** (4 cols; `19,794` rows): `iDrug_Brand_id`, `iDrug_Generic_id`, `bActive`
- **`Supplier`** (38 cols; `975` total / `940` active): `iSupplier_id`, `cSupplier_Name`, `cSupp_Short_Name`, `cContact_Person`, `cPhone`, `cMobile`, `cEmail`, `cTIN_No`, `iGST_NO`, `cDL_No1`, `cDl_No2`, `iCredit_Days`, `bActive` *(mask `cBankAcNo`, `cBankIFSC`, `Cpan` in web UIs!)*

```sql
-- Active drug catalog with generic molecule mapping
Use KMCH_Pharmacy;
SELECT TOP 200
  db.iDrug_Brand_id,
  db.cDrug_Brand AS brand_name,
  db.cStrength AS strength,
  dg.cDrug_Generic AS generic_name,
  db.cHSNCode AS hsn_code,
  db.iSchedule_Type,
  db.iHigh_Risk
FROM Drug_Brand db
LEFT JOIN Drug_Brand_Generic dbg ON dbg.iDrug_Brand_id = db.iDrug_Brand_id AND dbg.bActive = 1
LEFT JOIN Drug_Generic dg ON dg.iDrug_Generic_id = dbg.iDrug_Generic_id AND dg.bActive = 1
WHERE db.bActive = 1
ORDER BY db.cDrug_Brand;
```

---

## 5. Pharmacy — OP/IP Dispensing, Sales, Returns & Receipts

### 5.1 Core Table Schemas

- **`PatMeds_Issue`** (46 cols; `586,032` rows):
  `iPatMeds_Issue_id`, `iIssue_no`, `cPreFix`, `iPharma_Str_id`, `dPatMeds_Issue_dt`, `dBill_Dt`, `iIssue_Type_id`, `bIssue_Type`, `iPat_id`, `iIP_id`, `iOP_id`, `iEMR_Pres_id`, `iPatMeds_Req_id`, `iDoc_id`, `cPatient_Name`, `iSel_Amt`, `iVat_Amt`, `iIssue_Amt`, `iDis_Percent`, `iDis_Amt`, `iBilled_Amt`, `iRndOff_Flag`, `iRndOff_Amt`, `iAmt_Paid`, `iDispatch`, `iPat_type_id`, `cToken_No`, `iService_Charge`, `cRemarks`, `iUser_id`, `bActive`, `dCreate_dt`
- **`PatMeds_Issue_Addr`** (10 cols; `585,666` rows):
  `iPatMeds_Issue_Addr_id`, `iPatMeds_Issue_id`, `cPat_Name`, `cAddress1`, `cAddress2`, `cCity`, `cPhoneno`, `iDoc_id`, `dCreate_dt`, `bactive`
- **`PatMeds_Issue_Dtl`** (30 cols; `2,059,445` rows):
  `iPatMeds_Issue_dtl_id`, `iPatMeds_Issue_id`, `iBatch_Stk_Dtl_id`, `iTransfer_Qty` *(dispensed qty)*, `dExp_dt`, `iSel_Price`, `iTax1`, `iMRP`, `iActual_MRP`, `iItemDisc_Per`, `iItemSrc_Disc`, `iTaxPer1`, `iTaxPer2`, `iTaxVal1`, `iTaxVal2`, `iTotTaxVal`, `isLook_Sound`
- **`Bill_Rept` (Pharmacy)** (10 cols; `335,257` rows):
  `iRept_id`, `iBill_Rept_No`, `dRept_dt`, `iPatMeds_Issue_id`, `ipay_mode_id`, `iPay_Type_Id`, `iPay_source_Id`, `iRept_Amt`, `iUser_Id`, `iRept_Flag`
- **`Sales_Return`** (26 cols; `13,645` rows):
  `iSales_Return_id`, `iSales_Rtn_No`, `cPreFix`, `iPharma_Str_id`, `dSales_Return_Dt`, `dSales_Return_BillDt`, `iPatMeds_Issue_id`, `iRtn_Amt`, `iVat_Amt`, `iRefund_Amt`, `iBilled_Amt`, `iDis_Percent`, `iDis_Amt`, `iApproved`, `iIssue_Type_id`, `cRemarks`, `iUser_id`, `bActive`
- **`Sales_Return_Dtl`** (16 cols; `45,184` rows):
  `iSales_Return_Dtl_id`, `iSales_Return_id`, `iBatch_Stk_Dtl_id`, etc.

### 5.2 Daily Pharmacy Sales Summary (By Store & Issue Type)

```sql
Use KMCH_Pharmacy;
SELECT
  ps.iPharma_Str_id AS store_id,
  ps.cPharma_Str_Name AS store_name,
  it.cIssue_Type AS issue_type,
  COUNT(*) AS bill_count,
  SUM(CASE WHEN ISNULL(pm.iIP_id, 0) > 0 THEN 1 ELSE 0 END) AS ip_linked_bills,
  SUM(CASE WHEN ISNULL(pm.iIP_id, 0) = 0 THEN 1 ELSE 0 END) AS op_or_walkin_bills,
  ROUND(SUM(ISNULL(pm.iSel_Amt, 0)), 2) AS gross_sel_amt,
  ROUND(SUM(ISNULL(pm.iDis_Amt, 0)), 2) AS discount_amt,
  ROUND(SUM(ISNULL(pm.iVat_Amt, 0)), 2) AS tax_amt,
  ROUND(SUM(ISNULL(pm.iBilled_Amt, 0)), 2) AS net_billed_amt
FROM PatMeds_Issue pm
LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = pm.iPharma_Str_id
LEFT JOIN Issue_Type it ON it.iIssue_Type_id = pm.iIssue_Type_id
WHERE pm.bActive = 1
  AND ISNULL(pm.iPat_type_id, 0) <> 62 -- remove to include ZPATIENT (62)
  AND CONVERT(date, pm.dPatMeds_Issue_dt) BETWEEN CONVERT(date, '2026-12-26') AND CONVERT(date, '2026-12-26')
GROUP BY ps.iPharma_Str_id, ps.cPharma_Str_Name, it.cIssue_Type
ORDER BY bill_count DESC;
```

### 5.3 Patient-Level Pharmacy Bills (With Line Items)

```sql
Use KMCH_Pharmacy;
SELECT TOP 200
  pm.iPatMeds_Issue_id,
  CONCAT(ISNULL(pm.cPreFix, ''), pm.iIssue_no) AS bill_no,
  CONVERT(varchar(19), pm.dPatMeds_Issue_dt, 120) AS bill_dt,
  ps.cPharma_Str_Name AS store_name,
  it.cIssue_Type AS issue_type,
  mp.iReg_No AS reg_no,
  ISNULL(mip.iIP_Reg_No, '') AS ip_no,
  COALESCE(NULLIF(pa.cPat_Name, ''), pm.cPatient_Name, mp.cPat_Name) AS patient_name,
  doc.cDocName AS doctor_name,
  db.cDrug_Brand AS drug_name,
  bs.cBatch AS batch_no,
  CONVERT(varchar(10), d.dExp_dt, 121) AS expiry_dt,
  d.iTransfer_Qty AS qty,
  d.iMRP AS mrp,
  d.iSel_Price AS sel_price,
  d.iTotTaxVal AS tax_amt,
  pm.iDis_Amt AS bill_disc_amt,
  pm.iBilled_Amt AS bill_net_amt
FROM PatMeds_Issue pm
INNER JOIN PatMeds_Issue_Dtl d ON d.iPatMeds_Issue_id = pm.iPatMeds_Issue_id
LEFT JOIN PatMeds_Issue_Addr pa ON pa.iPatMeds_Issue_id = pm.iPatMeds_Issue_id
LEFT JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = d.iBatch_Stk_Dtl_id
LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id
LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = pm.iPharma_Str_id
LEFT JOIN Issue_Type it ON it.iIssue_Type_id = pm.iIssue_Type_id
LEFT JOIN kmch_frontoffice.dbo.Mast_Patient mp ON mp.iPat_id = pm.iPat_id
LEFT JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = pm.iIP_id
LEFT JOIN kmch_frontoffice.dbo.Mast_Doctor doc ON doc.iDoc_id = pm.iDoc_id
WHERE pm.bActive = 1
  AND ISNULL(pm.iPat_type_id, 0) <> 62
  AND CONVERT(date, pm.dPatMeds_Issue_dt) = CONVERT(date, '2026-12-26')
ORDER BY pm.iPatMeds_Issue_id DESC;
```

*(For a single patient's pharmacy bills, replace the date filter with `mp.iReg_No = '<UHID>'` or `mip.iIP_Reg_No = '<IP_NO>'`.)*

### 5.4 Daily Sales Returns

```sql
Use KMCH_Pharmacy;
SELECT
  sr.iSales_Return_id,
  CONCAT(ISNULL(sr.cPreFix, ''), sr.iSales_Rtn_No) AS return_no,
  CONVERT(varchar(19), sr.dSales_Return_Dt, 120) AS return_dt,
  ps.cPharma_Str_Name AS store_name,
  sr.iPatMeds_Issue_id AS orig_issue_id,
  sr.iRtn_Amt AS rtn_amt,
  sr.iVat_Amt AS vat_amt,
  sr.iDis_Amt AS disc_amt,
  sr.iRefund_Amt AS refund_amt,
  sr.iApproved AS is_approved,
  sr.cRemarks AS remarks
FROM Sales_Return sr
LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = sr.iPharma_Str_id
WHERE sr.bActive = 1
  AND CONVERT(date, sr.dSales_Return_Dt) BETWEEN CONVERT(date, '2026-12-26') AND CONVERT(date, '2026-12-26')
ORDER BY sr.dSales_Return_Dt DESC;
```

---

## 6. Pharmacy — Stock, Batch Inventory, Expiry, PO, GRN & Indents

### 6.1 Core Inventory & Procurement Tables

- **`Item_Batchwise_Stk`** (37 cols; `83,278` rows): `iBatch_Stk_Dtl_id`, `cBatch`, `iPharma_Str_id`, `iDrug_Brand_id`, `iBatch_Qty`, `dExp_dt`, `iPO_Price`, `iPO_Cost`, `iTax1`, `iSel_Price`, `iSales_Tax`, `iMRP`, `iActual_MRP`, `iBlock`, `cBatch_BarCode`, `iGRN_Dtl_id`, `dLast_Issue_Dt`, `dLast_Rcpt_Dt`, `bActive`
- **`Item_Stk_Detail`** (15 cols; `63,319` rows): `iDrug_Brand_id`, `iPharma_Str_id`, `iStk_On_Hand`, `iLedger_Bal`, `iMin_Stk_Level`, `iMax_Stk_Level`, `iReorder_Level`, `iReorder_Qty`, `dLast_Issue_Dt`, `dLast_GRN_Dt`
- **`Batch_Stk_Entry`** (17 cols; `39,095` rows): manual batch stock opening/entries
- **`PO_Hdr`** (53 cols; `6,343` rows) & **`PO_Dtl`** (42 cols; `162,735` rows): Purchase Orders (`iPO_id`, `iPO_No`, `dPO_Dt`, `iSupplier_id`, `iPharma_Str_id`, `iPO_Status`, `iGRN_Raised`, `iPO_TotPrice`, `iPO_TotVat`, `iPO_TotDis`, `iPO_Cost`, `bActive`)
- **`GRN_Hdr`** (55 cols; `9,940` rows) & **`GRN_Dtl`** (32 cols; `53,277` rows): Goods Receipt Notes (`iGRN_id`, `iGRN_No`, `dGRN_dt`, `iSupplier_id`, `iPO_id`, `iPharma_Str_id`, `cInvNo`, `dInvDt`, `iGRN_Amount`, `iGRN_Vat`, `iGRN_Total`, `bSentToAC`, `bActive`)
- **`Stk_Request`** (19 cols; `19,206` rows) & **`Stk_Request_Dtl`** (11 cols; `190,491` rows): inter-store stock indents (`iReq_no`, `dStk_Req_dt`, `iPharma_Str_id`, `iPharma_Str_id_To`, `iReq_Status`, `bUrgent`, `bStk_Transfer_Raised`)

### 6.2 Live Batch Stock, Low-Stock Reorder & Expiry Alerts

```sql
-- 1. Live batch stock by store & drug
Use KMCH_Pharmacy;
SELECT TOP 200
  ps.cPharma_Str_Name AS store_name,
  db.iDrug_Brand_id,
  db.cDrug_Brand AS drug_name,
  bs.cBatch AS batch_no,
  CONVERT(varchar(10), bs.dExp_dt, 121) AS expiry_dt,
  bs.iBatch_Qty AS qty_on_hand,
  bs.iPO_Price AS purchase_rate,
  bs.iMRP AS mrp,
  ROUND(bs.iBatch_Qty * ISNULL(bs.iPO_Price, 0), 2) AS stock_cost_value,
  bs.iBlock AS is_blocked
FROM Item_Batchwise_Stk bs
INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id
INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id
WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0
  AND bs.iPharma_Str_id = 5 -- 1=Central, 5=IP, 6=OP, 3194=Uthiramerur (remove for all)
ORDER BY bs.dExp_dt ASC;

-- 2. Near-expiry batches (next 90 days)
Use KMCH_Pharmacy;
SELECT
  ps.cPharma_Str_Name AS store_name,
  db.cDrug_Brand AS drug_name,
  bs.cBatch AS batch_no,
  CONVERT(varchar(10), bs.dExp_dt, 121) AS expiry_dt,
  DATEDIFF(day, GETDATE(), bs.dExp_dt) AS days_to_expiry,
  bs.iBatch_Qty AS qty_on_hand,
  ROUND(bs.iBatch_Qty * ISNULL(bs.iMRP, 0), 2) AS mrp_value
FROM Item_Batchwise_Stk bs
INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id
INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id
WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0
  AND bs.dExp_dt BETWEEN GETDATE() AND DATEADD(day, 90, GETDATE())
ORDER BY bs.dExp_dt ASC;

-- 3. Low-stock items below Reorder Level
Use KMCH_Pharmacy;
SELECT TOP 200
  ps.cPharma_Str_Name AS store_name,
  db.cDrug_Brand AS drug_name,
  s.iStk_On_Hand AS stock_on_hand,
  s.iReorder_Level AS reorder_level,
  s.iMin_Stk_Level AS min_level,
  s.iReorder_Qty AS reorder_qty
FROM Item_Stk_Detail s
INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = s.iDrug_Brand_id
INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = s.iPharma_Str_id
WHERE db.bActive = 1 AND ps.bActive = 1
  AND s.iReorder_Level > 0 AND s.iStk_On_Hand <= s.iReorder_Level
ORDER BY (s.iReorder_Level - s.iStk_On_Hand) DESC;
```

### 6.3 Purchase Orders (PO) & GRN Receipts

```sql
-- Recent Purchase Orders
Use KMCH_Pharmacy;
SELECT TOP 100
  po.iPO_id, po.iPO_No, CONVERT(varchar(10), po.dPO_Dt, 121) AS po_dt,
  sup.cSupplier_Name AS supplier,
  ps.cPharma_Str_Name AS store_name,
  po.iPO_TotPrice AS net_price, po.iPO_TotVat AS tax_amt, po.iPO_TotDis AS disc_amt,
  po.iPO_Cost AS total_cost, po.iGRN_Raised AS grn_raised, po.iPO_Status AS status
FROM PO_Hdr po
LEFT JOIN Supplier sup ON sup.iSupplier_id = po.iSupplier_id
LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = po.iPharma_Str_id
WHERE po.bActive = 1
  AND CONVERT(date, po.dPO_Dt) >= DATEADD(day, -30, CONVERT(date, GETDATE()))
ORDER BY po.dPO_Dt DESC;

-- Recent GRN Receipts
Use KMCH_Pharmacy;
SELECT TOP 100
  g.iGRN_id, g.iGRN_No, CONVERT(varchar(10), g.dGRN_dt, 121) AS grn_dt,
  g.cInvNo AS invoice_no, CONVERT(varchar(10), g.dInvDt, 121) AS invoice_dt,
  sup.cSupplier_Name AS supplier,
  ps.cPharma_Str_Name AS store_name,
  g.iGRN_Amount AS amount, g.iGRN_Vat AS tax_amt, g.iGRN_Total AS total_amt,
  g.bSentToAC AS sent_to_accounts
FROM GRN_Hdr g
LEFT JOIN Supplier sup ON sup.iSupplier_id = g.iSupplier_id
LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = g.iPharma_Str_id
WHERE g.bActive = 1
  AND CONVERT(date, g.dGRN_dt) >= DATEADD(day, -30, CONVERT(date, GETDATE()))
ORDER BY g.dGRN_dt DESC;
```

---

## 7. Pharmacy — Verified Views & Reporting Stored Procedures

### 7.1 Useful Views

- `PatientIssueHdr` (12 cols): `ID`, `IssueNo`, `IssDt`, `PatientName`, `RegNo`, `IPNo`, `BillAmount`, `RcptNo`, `Active`, `PayType`, `IssType`, `StrId` *(note: inner-joins `Bill_Rept`, so use a date filter or direct `PatMeds_Issue` to avoid slow full scans!)*
- `vPhar_Item_Batchwise_Stk` (34 cols): pre-calculated OP / IP / CorpIP selling price, VAT, and MRP per batch
- `vPhar_IPOPBillSearch` (36 cols): pending prescription/indent queue (`ReqNO`, `iIP_id`, `IPNO`, `iReg_No`, `PatientName`, `Doctor`, `Ward`, `BedNo`, `bUrgency`, `bPending`)
- `vDrugStkAll` (5 cols): `DrugId`, `ManfName`, `Drug`, `PkType`, `ItemType`

### 7.2 Stored Procedure Signatures (Verified from `sys.parameters`)

| Stored Procedure | Verified Parameters |
| :--- | :--- |
| `Pharm_ConsolidateRpt_SalesSummary` | `@Opt(int), @StrId(int), @FrmDt(datetime), @ToDt(datetime), @UserId(int)` |
| `Pharm_ConsRpt_SalesRtnSummary_QB` | `@Opt(int), @StrId(int), @FrmDt(datetime), @ToDt(datetime)` |
| `Pharm_Rpt_CollectionReport` | `@Date(date), @StrId(int)` |
| `Pharm_ItemWise_Collection_Analysis_QB` | `@Opt(int), @FrmDt(datetime), @ToDt(datetime), @StrId(varchar), @DrugId(int), @DocId(int), @SalTyp(varchar), @IsPaid(int)` |
| `Pharm_ItemWise_SalesSummary_QB` / `Pharm_Rpt_ItemWise_SalesSummary_QB` | `@Opt(varchar), @FrmDt(datetime), @ToDt(datetime), @StrId(varchar), @DrugId(varchar)` |
| `Pharm_Rpt_NetSales_StoreUserWise_QB` | `@Opt(int), @FrmDt(datetime), @ToDt(datetime), @UserId(int)` |
| `Pharm_Rpt_OutstandingBillDtls_QB` | `@StoreId(int), @FrmDt(date), @ToDt(date), @Opt(int), @Paid(int), @IssueNo(int), @BillAmt(int), @OSAmt(int), @PatientId(int), @SourceType(int), @SourceName(int), @RegNo(varchar)` |
| `Pharm_Rpt_DiscountDetails_OPIP` | `@Opt(int), @FromDt(datetime), @ToDt(datetime), @StrId(int), @RegNo(varchar), @PayTerms(varchar)` |
| `Pharm_Rpt_ExpiryItemList_QB` | `@StrId(int), @DrugId(int), @SuppId(int), @SrtBy(int), @GenericId(varchar), @FrmDt(datetime), @ToDt(datetime)` |
| `A00061_Rpt_ExpiryItemList` | `@StoreId(int), @frmDate(datetime), @toDate(datetime), @Opt(int), @SuppId(int), @DrugId(int), @OrdBy(varchar), @GenericId(int)` |
| `JKYT_Rpt_Pharm_StockList_QB` | `@StoreID(int), @StockType(varchar), @DrugBrand_ID(varchar), @Supplier_ID(varchar), @Manf_ID(varchar), @MedType(varchar), @ROL(varchar), @StkLvl(varchar), @ZeroStk(varchar), ... (+13 more)` |
| `Pharm_PO_Rpt_QB` | `@Opt(int), @FromDt(datetime), @ToDate(datetime), @SuppId(int), @DrugId(int), @StrId(int), @Status(varchar)` |
| `Pharm_Rpt_GRN_Details_QB` | `@StrId(int), @DrugId(int), @SupId(int), @MfrId(int), @MedType(int), @DrugTax(int), @SrtBy(int), @FrmDt(date), @ToDt(date)` |
| `Pharm_AllTransPrint_QB` | `@Opt(int), @StrID(int), @ReqNo(int), @FrmDt(datetime), @ToDt(datetime), @BBVer(int)` |

> Additional audit/GST procedures available in `KMCH_Pharmacy`: `Pharm_Rpt_GSTR1_QB`, `Pharm_Rpt_GSTR3_QB`, `Pharm_Rpt_GSTDtl_Summary_QB`, `Pharm_RPT_GSTWise_Summary_QB`, `Pharm_Rpt_ProfitAnalaysis_QB`, `Pharm_Rpt_AgeingReport_QB`, `Pharm_ABC_AMR_Report_QB`, `Pharm_QB_GRN_Audit_KMCH`, `Pharm_QB_PurchaseRpt_Audit_KMCH`.

---

## 8. Billing Module (`KMCH_Billing`) — Master Lookups & Header Groups

### 8.1 Payment Modes (`Mast_PaymentMode` — Verified Live)

| `iPay_Mode_Id` | `cPay_Mode` | `bIPRef` | `bActive` |
| :---: | :--- | :---: | :---: |
| `1` | `Cash` | `1` | `1` |
| `2` | `Cheque` | `1` | `1` |
| `3` | `Credit Card` | `0` | `1` |
| `4` | `Demand Draft` | `1` | `1` |
| `5` | `EFT` | `1` | `1` |
| `7` | `REFERRAL REWARD` | `1` | `1` |
| `8` | `UPI` | `1` | `1` |

*(Note: `Bill_Rept.ipay_mode_id = 0` is used for default cash-counter receipts in live data; verify with `Bill_Cash` when reconciling physical cash.)*

### 8.2 Revenue Header Groups (`Mast_Header_Group` — Verified Live)

| `iGroup_id` | `cGroup_Name` | `iGroup_id` | `cGroup_Name` |
| :---: | :--- | :---: | :--- |
| `0` | `HOSPITAL` | `11` | `ROOM CHARGE` |
| `1` | `DOCTOR FEES` | `12` | `NURSING CHARGE` |
| `2` | `LAB` | `14` | `BLOOD SCREEN` |
| `3` | `IP PACKAGE` | `15` | `REGISTRATION CHARGE` |
| `4` | `MATERIAL` | `16` | `CSSD` |
| `5` | `MHC PACKAGE` | `17` | `PHYSIOTHERAPY CHARGE` |
| `6` | `RADIOLOGY` | `20` | `OP PACKAGE` |
| `7` | `CARDIOLOGY` | `21` | `PROCEDURES` |
| `8` | `DIETARY` | `22` | `OPERATION THEATER CHARGES` |
| `9` | `MEDICINE` | `10` | `SERVICE CHARGE` |

### 8.3 Service & Tariff Master

- **`Mast_Service`** (34 cols; `10,597` total / `5,774` active): `iService_id`, `cService_Name`, `iServ_Code`, `bDoc_Fees`, `iHeader_id`, `iDepartment_id`, `iCost_price`, `btax`, `bserv_blocked`, `bActive`
- **`Mast_Header`** (30 cols; `216` rows): `iHeader_id`, `cHeader_Name`, `iGroup_id`, `iDepartment_id`, `cCode_Prefix`, `bActive`
- **`Mast_Service_Rate`** (12 cols; `127,968` rows): `iService_id`, `iPriceList_id`, `iBed_Type_id`, `iOPRate`, `iIPRate`, `iCost_price`, `bActive`

```sql
-- Active service rate card lookup
Use KMCH_Billing;
SELECT TOP 200
  ms.iService_id, ms.cService_Name, mh.cHeader_Name, mg.cGroup_Name,
  r.iPriceList_id, r.iBed_Type_id, r.iOPRate, r.iIPRate
FROM Mast_Service ms
LEFT JOIN Mast_Header mh ON mh.iHeader_id = ms.iHeader_id
LEFT JOIN Mast_Header_Group mg ON mg.iGroup_id = mh.iGroup_id
LEFT JOIN Mast_Service_Rate r ON r.iService_id = ms.iService_id AND r.bActive = 1
WHERE ms.bActive = 1 AND ISNULL(ms.bserv_blocked, 0) = 0
ORDER BY mg.cGroup_Name, ms.cService_Name;
```

---

## 9. Billing — OP Bills, Line Items, Packages & Receipts

### 9.1 Core OP Billing Schemas

- **`Bill_Header`** (39 cols; `1,079,603` rows):
  `iBill_Hdr_id`, `iBill_No`, `dBill_dt`, `iPat_Id`, `iIP_Id`, `iOP_Id`, `iDoc_id`, `iBill_Tot_Amt`, `iBal_Amt`, `iBill_RoundedAmt`, `iOutStanding_Amt`, `iTax_Amt`, `bBill_Status`, `bBill_Cancel`, `bInsurance`, `bRCM`, `bCorp_Patient`, `iCorp_App_Amount`, `iCompany_id`, `iPriceList_Id`, `iUser_Id`, `bActive`, `cRemarks`
- **`Bill_Dtl`** (33 cols; `1,680,106` rows):
  `iBill_Dtl_id`, `iBill_Hdr_id`, `iDept_id`, `iService_id`, `iQty`, `iRate`, `iVoucher_Amt`, `iTax_Amt`, `cTax_Per`, `bPackage`, `iPerformed_Doc_Id`, `bInsurance_Status`, `iInsurance_Amount`, `iCopayment_Amount`
- **`Bill_Package_Dtl`** (7 cols; `310,736` rows): `iBill_Hdr_Id`, `iPackage_Id`, `iService_Id`, `iService_Amt`, `iApportioned_Service_Amount`
- **`Bill_Rept` (Billing)** (19 cols; `1,287,268` rows):
  `iRept_id`, `iBill_Rept_No`, `dRept_dt`, `bAdv` (`0` = bill receipt, `1` = advance, `2` = secondary/split), `iAdv_Receipt_Id`, `iBill_Hdr_id`, `iIP_Rept_id`, `bBill_Type` (`1` = OP, `0` = IP), `ipay_mode_id`, `iPay_Type_Id`, `iRept_Amt`, `iBill_Amt`, `iUser_Id`, `cRemarks`
- **`Bill_Cash`** (6 cols; `164,444` rows): `iBill_Cash_id`, `dBill_Cash_Dt`, `iRept_id`, `iCash_Amt`, `bActive`

### 9.2 Daily OP Billing Summary & Patient-Level OP Bills

```sql
-- Daily OP billing summary (excludes cancelled & ZPATIENT=62)
Use KMCH_Billing;
SELECT
  COUNT(*) AS op_bills,
  COUNT(DISTINCT bh.iPat_Id) AS unique_patients,
  ROUND(SUM(ISNULL(bh.iBill_Tot_Amt, 0)), 2) AS gross_bill_amt,
  ROUND(SUM(ISNULL(bh.iTax_Amt, 0)), 2) AS tax_amt,
  ROUND(SUM(ISNULL(bh.iOutStanding_Amt, 0)), 2) AS outstanding_amt
FROM Bill_Header bh
LEFT JOIN kmch_frontoffice.dbo.Mast_OP_Admission oa ON oa.iOP_id = bh.iOP_Id
WHERE bh.bActive = 1 AND ISNULL(bh.bBill_Cancel, 0) = 0
  AND ISNULL(oa.iOP_Pat_Type_Id, 0) <> 62
  AND CONVERT(date, bh.dBill_dt) = CONVERT(date, '2026-12-26');

-- Patient-level OP bills with line items
Use KMCH_Billing;
SELECT TOP 200
  bh.iBill_Hdr_id, bh.iBill_No, CONVERT(varchar(19), bh.dBill_dt, 120) AS bill_dt,
  mp.iReg_No AS reg_no, mp.cPat_Name AS patient_name,
  md.cDept_Name AS department, doc.cDocName AS doctor,
  ms.cService_Name AS service_name,
  bd.iQty AS qty, bd.iRate AS rate, bd.iVoucher_Amt AS line_amt, bd.iTax_Amt AS line_tax,
  bh.iBill_Tot_Amt AS bill_total, bh.iOutStanding_Amt AS outstanding,
  bh.bInsurance, bh.bCorp_Patient
FROM Bill_Header bh
INNER JOIN Bill_Dtl bd ON bd.iBill_Hdr_id = bh.iBill_Hdr_id
LEFT JOIN Mast_Service ms ON ms.iService_id = bd.iService_id
LEFT JOIN kmch_frontoffice.dbo.Mast_Patient mp ON mp.iPat_id = bh.iPat_Id
LEFT JOIN kmch_frontoffice.dbo.Mast_OP_Admission oa ON oa.iOP_id = bh.iOP_Id
LEFT JOIN kmch_frontoffice.dbo.Mast_Dept md ON md.iDept_id = bd.iDept_id
LEFT JOIN kmch_frontoffice.dbo.Mast_Doctor doc ON doc.iDoc_id = bh.iDoc_id
WHERE bh.bActive = 1 AND ISNULL(bh.bBill_Cancel, 0) = 0
  AND ISNULL(oa.iOP_Pat_Type_Id, 0) <> 62
  AND CONVERT(date, bh.dBill_dt) = CONVERT(date, '2026-12-26')
ORDER BY bh.iBill_Hdr_id DESC;
```

### 9.3 Live Collection Receipts by Payment Mode (Intraday)

```sql
Use KMCH_Billing;
SELECT
  CASE WHEN br.bBill_Type = 1 THEN 'OP' ELSE 'IP' END AS scope,
  CASE br.bAdv WHEN 1 THEN 'Advance' WHEN 2 THEN 'Split/Adjustment' ELSE 'Bill Receipt' END AS receipt_kind,
  ISNULL(pm.cPay_Mode, 'Counter Cash / Default') AS pay_mode,
  COUNT(*) AS receipt_count,
  ROUND(SUM(ISNULL(br.iRept_Amt, 0)), 2) AS total_collected
FROM Bill_Rept br
LEFT JOIN Mast_PaymentMode pm ON pm.iPay_Mode_Id = br.ipay_mode_id
WHERE CONVERT(date, br.dRept_dt) = CONVERT(date, '2026-12-26')
GROUP BY br.bBill_Type, br.bAdv, pm.cPay_Mode
ORDER BY scope, receipt_kind, total_collected DESC;
```

---

## 10. Billing — IP Bills, Unbilled Services (`IP_Service_Log`) & Advances

### 10.1 Core IP Billing Schemas

- **`IP_Bill_Header`** (32 cols; `132,507` rows):
  `iBill_Hdr_id`, `iBill_No`, `dBill_dt`, `iPat_Id`, `iIP_Id`, `iBill_Tot_Amt`, `iPayable_Amt`, `iBill_RoundedAmt`, `iTot_CGST`, `iTot_SGST`, `bConc`, `bRept`, `bOS`, `bPackage`, `iDisch_Bed_ID`, `iDisch_Ward_ID`, `iDisch_Bed_Type_id`, `iCorp_App_Amount`, `iCorp_App_PostBill_Balance`, `iUser_Id`, `bActive`
- **`IP_Bill_Dtl`** (59 cols; `2,688,083` rows): finalized bill line items (`iBill_Hdr_id`, `iService_id`, `iQty`, `iRate`, `iVoucher_Amt`, `iTax_Value`, `iConc_Amt`, `iBIlled_Amt`, `iDoc_id`, `iDept_id`)
- **`IP_Service_Log`** (76 cols; `2,414,563` rows): **live running charges** posted during admission (`iIP_id`, `dService_dt`, `iHeader_id`, `cHeader_Name`, `iService_id`, `cService_Name`, `iQty`, `iService_Rate`, `iTot_Service_Rate`, `iTax_Value`, `iBill_Hdr_id` (`0`/null = unbilled running charge), `iDoc_id`, `bActive`)
- **`Advance_Payment`** (37 cols; `83,349` rows): `iAdv_Receipt_Id`, `iBill_No`, `dAdv_Rec_Date`, `iPat_Id`, `iIP_Id`, `iOP_Id`, `iAdv_Amt`, `iBal_Amt`, `iCash_Bal_Amt`, `iOtherMode_Bal_Amt`, `bPharmacy`, `bBill_Type`, `bOutStanding`, `bActive`
- **`Bill_Deposit_Usage`** (16 cols; `82,052` rows): maps advances to bills/pharmacy (`iBill_Hdr_id`, `iAdv_Receipt_Id`, `iPatMeds_Issue_id`, `iAmt`, `dCreate_Dt`)

### 10.2 Finalized IP Bills, Running Unbilled Charges & Advances

```sql
-- 1. Finalized IP bills for a date (excludes ZPATIENT=62)
Use KMCH_Billing;
SELECT
  ib.iBill_Hdr_id, ib.iBill_No, CONVERT(varchar(19), ib.dBill_dt, 120) AS bill_dt,
  mp.iReg_No AS reg_no, mip.iIP_Reg_No AS ip_no, mp.cPat_Name AS patient_name,
  md.cDept_Name AS department, mw.cWard_Desc AS discharge_ward,
  ib.iBill_Tot_Amt AS gross_amt, ib.iPayable_Amt AS payable_amt,
  ib.iTot_CGST AS cgst, ib.iTot_SGST AS sgst, ib.bPackage, ib.bOS
FROM IP_Bill_Header ib
INNER JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = ib.iIP_Id
LEFT JOIN kmch_frontoffice.dbo.Mast_Patient mp ON mp.iPat_id = ib.iPat_Id
LEFT JOIN kmch_frontoffice.dbo.Mast_Dept md ON md.iDept_id = mip.iDept_id
LEFT JOIN kmch_frontoffice.dbo.Mast_Ward mw ON mw.iWard_id = ib.iDisch_Ward_ID
WHERE ib.bActive = 1 AND mip.iIP_Pat_Type_Id <> 62
  AND CONVERT(date, ib.dBill_dt) = CONVERT(date, '2026-12-26')
ORDER BY ib.iBill_Hdr_id DESC;

-- 2. Running / unbilled charges for a single IP episode (live interim bill)
Use KMCH_Billing;
SELECT
  sl.cHeader_Name AS header_name,
  sl.cService_Name AS service_name,
  CONVERT(varchar(19), sl.dService_dt, 120) AS service_dt,
  sl.iQty AS qty, sl.iService_Rate AS rate,
  sl.iTot_Service_Rate AS total_amt, sl.iTax_Value AS tax_amt,
  sl.iBill_Hdr_id AS linked_bill_hdr_id
FROM IP_Service_Log sl
INNER JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = sl.iIP_id
WHERE sl.bActive = 1 AND mip.iIP_Reg_No = '<IP_NO>'
ORDER BY sl.dService_dt ASC;

-- 3. Advance deposits collected today
Use KMCH_Billing;
SELECT
  a.iAdv_Receipt_Id, a.iBill_No, CONVERT(varchar(19), a.dAdv_Rec_Date, 120) AS rec_dt,
  mp.iReg_No AS reg_no, ISNULL(mip.iIP_Reg_No, '') AS ip_no, mp.cPat_Name AS patient_name,
  a.iAdv_Amt AS advance_amt, a.iBal_Amt AS unadjusted_bal,
  a.bPharmacy AS for_pharmacy, a.cRemarks
FROM Advance_Payment a
LEFT JOIN kmch_frontoffice.dbo.Mast_Patient mp ON mp.iPat_id = a.iPat_Id
LEFT JOIN kmch_frontoffice.dbo.Mast_IP_Admission mip ON mip.iIP_id = a.iIP_Id
WHERE a.bActive = 1 AND ISNULL(mip.iIP_Pat_Type_Id, 0) <> 62
  AND CONVERT(date, a.dAdv_Rec_Date) = CONVERT(date, '2026-12-26')
ORDER BY a.dAdv_Rec_Date DESC;
```

---

## 11. Billing — Concessions, Refunds & Outstanding Receivables

### 11.1 Core Tables

- **`Bill_Concession`** (21 cols; `269,109` rows): OP concessions (`iCon_Voucher_Id`, `iBill_No`, `dCon_Voucher_Dt`, `iBill_Hdr_id`, `iConcession_Source_Id`, `cConcession_src_name`, `iConc_Amt`, `iAuthorized_Emp_id`, `bFree`, `bActive`)
- **`IP_Bill_Concession`** (21 cols; `88,292` rows): IP concessions (`iCon_Voucher_Id`, `iBill_No`, `dCon_Voucher_Dt`, `iBill_Hdr_id`, `iConcession_Source_Id`, `iConc_Tot_Amt`, `iConc_RoundedAmt`, `iAuthorized_Emp_id`, `bFree`, `bActive`)
- **`Bill_Refund_Dtl`** (13 cols; `6,004` rows): OP refunds (`iRefund_Dtl_id`, `dRefund_Dtl_Dt`, `iBill_Dtl_id`, `iRefund_Amt`, `iRefund_Qty`, `iAuthorized_Emp_id`, `cRemarks`)
- **`Bill_Outstanding`** (34 cols; `49,176` rows): Credit / corporate / insurance unpaid balances (`iBill_OutStanding_id`, `dBill_Outstanding_Dt`, `iBill_Hdr_id`, `iBill_No`, `iOutStanding_Amt`, `iBal_Amt`, `cos_source`, `cos_source_name`, `bPaid`, `bBill_Type`, `cRCM_Claim_ID`, `iPat_id`, `iPharma_Str_id`)
- **`Bill_Outstanding_Payment`** (19 cols; `53,501` rows): settlement receipts (`iBill_outstanding_id`, `dPayment_dt`, `iPaid_amt`, `iBal_Amt`, `bTDS`, `iRept_id`)
- **`IP_Bill_Cancel`** (`5,345` rows), **`Deposit_Refund_Dtl`** (`3,105` rows)

```sql
-- Unpaid Outstanding Receivables summary by source
Use KMCH_Billing;
SELECT
  ISNULL(NULLIF(cos_source, ''), 'UNKNOWN') AS source_type,
  ISNULL(NULLIF(cos_source_name, ''), 'UNKNOWN') AS source_name,
  COUNT(*) AS unpaid_bills,
  ROUND(SUM(ISNULL(iOutStanding_Amt, 0)), 2) AS orig_os_amt,
  ROUND(SUM(ISNULL(iBal_Amt, 0)), 2) AS balance_due
FROM Bill_Outstanding
WHERE bPaid = 0 AND ISNULL(iBal_Amt, 0) > 0
GROUP BY cos_source, cos_source_name
ORDER BY balance_due DESC;
```

---

## 12. Billing — Department Revenue & Reporting Stored Procedures

### 12.1 Primary Live Revenue Matrix (`ASTIL_RevenueReport_QB_New`)

Verified live on 2026-12-26 (returned **10** header groups in `<1s`):

```sql
Use KMCH_Billing;
EXEC ASTIL_RevenueReport_QB_New
  @Fromdate = '12/26/2026',
  @Todate = '12/26/2026',
  @SessionCompanyId = '1',
  @ReportType = '1',
  @BillType = '',
  @Matrix = '1',
  @RevenueType = '3',
  @Headerid = '',
  @Serviceid = '',
  @CompanyId = '',
  @OrderingDocid = '0',
  @HeaderGroupid = '',
  @PaidFlag = '2',
  @UserDeptId = '0',
  @GroupBy = '0';
```

*(With `@Matrix = '1'`, columns are `['Header Group', '<DD>&nbsp;', 'Total']` — strip `&nbsp;` from day column headers when rendering JSON/UI! With `@Matrix = '0'`, `@RevenueType = '0'`, `@PaidFlag = '0'`, it returns department-level `ADMITTING DEPARTMENT`, `QTY`, `BILL AMOUNT`, `Tax AMOUNT`, `BILL TOTAL`, `CONCESSION AMOUNT`, `NET AMOUNT`.)*

### 12.2 Additional Verified Billing Stored Procedure Signatures

| Stored Procedure | Verified Parameters (`sys.parameters`) |
| :--- | :--- |
| `ASTIL_COLLECTION_REPORT_QB_MAPIMS` | `@frmdate(datetime), @Todate(datetime), @ReportType(int), @BillType(varchar), @ReportOption(varchar), @CollectionType(varchar), @GroupBy(int), @Matrix(int), @regNo(varchar), @Userid(int), @MRD(int), @IPAddress(varchar), @UserWise(int), @MultiUserId(varchar), @DepatId(varchar), @UserDeptId(varchar), @CompanyId2(int), @CompanyId(varchar), @pharmastrid(varchar), @LocationID(varchar), @Daywise(int)` *(note: returns `[]` if `@ReportOption`/`@CollectionType` are blank — pass exact BackBone UI codes, or query `Bill_Rept` directly for intraday receipts!)* |
| `Astil_BillDetailReportOP_QB` | `@FromDt(datetime), @ToDt(datetime), @BillNo(varchar), @RegNo(varchar), @opt(int), @PatName(varchar), @Userid(int), @CompanyId(varchar), @SessionCompanyId(int)` |
| `Astil_IPBillGeneratedReport_QB` | `@Fromdt(datetime), @Todt(datetime), @RegNo(varchar), @IPNo(varchar), @PatName(varchar), @AdmitDr(int), @AdmitDept(int), @Companyid(int)` |
| `ASTIL_ADVANCE_REPORT_QB` | `@frmdate(datetime), @Todate(datetime), @ReportType(int), @BillType(varchar), @ReportOption(varchar), @AdvanceCollectionType(int), @GroupBy(int), @Matrix(int), @regNo(varchar), @Userid(int), @IndividualOptions(int), @ADVANCETYPE(varchar), @MultiUserId(varchar), @CompanyId(varchar), @CompanyId2(int)` |
| `Astil_Headerwise_Collection_Report_QB` | `@Fromdt(datetime), @Todt(datetime), @Userid(varchar), @OPt(int), @BillType(varchar), @DOCDEPTID(varchar), @RegNo(varchar)` |
| `Astil_IP_WardWise_OS_Report_QB` | `@FromDt(datetime), @Todt(datetime), @Opt(int), @wardID(int), @DeptID(int), @Corp(int), @ipno(varchar), @PType(varchar), @CrDr(varchar)` |
| `ASTIL_BillStatementReport_QB` | `@Fromdt(datetime), @Todt(datetime), @AdmitDocID(int), @AdmitDocDeptID(int), @BilledUserID(int), @BillType(varchar), @PharmaStrID(int), @RegNo(varchar), @Type(int), @IncludeZeroOS(int)` |
| `ASTIL_AllConcession_Rpt` | `@FromDt(datetime), @ToDt(datetime), @opt(int), @BillType(int), @Auth(int), @DeptId(int), @MRDCharg(int), @EmpID(int)` |

---

## 13. Ready-to-Use Backend Code (Node.js, Python, cURL)

### 13.1 Node.js (`pharmacyBillingClient.js` — ESM, Node 20+)

```javascript
import axios from 'axios';

const BASE_URL = (process.env.EMR_BASE_URL || 'https://emr.mapims.edu.in/BB15SE').replace(/\/+$/, '');
const QB_URL = `${BASE_URL}/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`;
const TIMEOUT_MS = Number(process.env.HIS_TIMEOUT_MS || 60_000);

const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const INT_RE = /^\d{1,10}$/;

function assertIsoDate(iso) {
  if (!DATE_RE.test(iso)) throw new Error('Date must be YYYY-MM-DD');
  return iso;
}
function toMdy(iso) {
  assertIsoDate(iso);
  return `${iso.slice(5, 7)}/${iso.slice(8, 10)}/${iso.slice(0, 4)}`;
}
function assertInt(v, name = 'id') {
  const s = String(v ?? '0').trim();
  if (!INT_RE.test(s)) throw new Error(`Invalid integer for ${name}`);
  return s;
}

export async function runQuery(strQuery) {
  const { data } = await axios.post(
    QB_URL,
    { strCon: 'BB_CONSTR', strQuery },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: TIMEOUT_MS },
  );
  const raw = data?.d;
  const parsed = typeof raw === 'string' && raw.trim() ? JSON.parse(raw) : raw;
  return Array.isArray(parsed) ? parsed : [];
}

// Pharmacy sales summary by store & issue type
export async function getPharmacySalesSummary(fromIso, toIso = fromIso, { includeZpatient = false } = {}) {
  const f = assertIsoDate(fromIso);
  const t = assertIsoDate(toIso);
  const zFilter = includeZpatient ? '' : 'AND ISNULL(pm.iPat_type_id, 0) <> 62';
  return runQuery(`
    Use KMCH_Pharmacy;
    SELECT ps.iPharma_Str_id AS store_id, ps.cPharma_Str_Name AS store_name, it.cIssue_Type AS issue_type,
      COUNT(*) AS bill_count,
      ROUND(SUM(ISNULL(pm.iSel_Amt,0)),2) AS gross_amt,
      ROUND(SUM(ISNULL(pm.iDis_Amt,0)),2) AS discount_amt,
      ROUND(SUM(ISNULL(pm.iVat_Amt,0)),2) AS tax_amt,
      ROUND(SUM(ISNULL(pm.iBilled_Amt,0)),2) AS net_billed_amt
    FROM PatMeds_Issue pm
    LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = pm.iPharma_Str_id
    LEFT JOIN Issue_Type it ON it.iIssue_Type_id = pm.iIssue_Type_id
    WHERE pm.bActive = 1 ${zFilter}
      AND CONVERT(date, pm.dPatMeds_Issue_dt) BETWEEN CONVERT(date, '${f}') AND CONVERT(date, '${t}')
    GROUP BY ps.iPharma_Str_id, ps.cPharma_Str_Name, it.cIssue_Type
    ORDER BY bill_count DESC;
  `);
}

// Pharmacy near-expiry batch alert
export async function getPharmacyExpiringBatches({ days = 90, storeId = 0 } = {}) {
  const d = assertInt(days, 'days');
  const s = assertInt(storeId, 'storeId');
  const storeClause = s !== '0' ? `AND bs.iPharma_Str_id = ${s}` : '';
  return runQuery(`
    Use KMCH_Pharmacy;
    SELECT ps.cPharma_Str_Name AS store_name, db.cDrug_Brand AS drug_name,
      bs.cBatch AS batch_no, CONVERT(varchar(10), bs.dExp_dt, 121) AS expiry_dt,
      DATEDIFF(day, GETDATE(), bs.dExp_dt) AS days_to_expiry,
      bs.iBatch_Qty AS qty_on_hand, ROUND(bs.iBatch_Qty * ISNULL(bs.iMRP,0),2) AS mrp_value
    FROM Item_Batchwise_Stk bs
    INNER JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id
    INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id
    WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0 ${storeClause}
      AND bs.dExp_dt BETWEEN GETDATE() AND DATEADD(day, ${d}, GETDATE())
    ORDER BY bs.dExp_dt ASC;
  `);
}

// Billing revenue matrix (ASTIL_RevenueReport_QB_New) with sanitized column keys
export async function getBillingRevenueMatrix(fromIso, toIso = fromIso) {
  const rows = await runQuery(
    `Use KMCH_Billing; EXEC ASTIL_RevenueReport_QB_New ` +
    `@Fromdate='${toMdy(fromIso)}', @Todate='${toMdy(toIso)}', @SessionCompanyId='1', ` +
    `@ReportType='1', @BillType='', @Matrix='1', @RevenueType='3', @Headerid='', ` +
    `@Serviceid='', @CompanyId='', @OrderingDocid='0', @HeaderGroupid='', @PaidFlag='2', ` +
    `@UserDeptId='0', @GroupBy='0'`,
  );
  return rows.map((r) =>
    Object.fromEntries(Object.entries(r).map(([k, v]) => [k.replace(/&nbsp;/g, '').trim(), v])),
  );
}

// Billing intraday receipts by payment mode
export async function getBillingCollections(fromIso, toIso = fromIso) {
  const f = assertIsoDate(fromIso);
  const t = assertIsoDate(toIso);
  return runQuery(`
    Use KMCH_Billing;
    SELECT CASE WHEN br.bBill_Type = 1 THEN 'OP' ELSE 'IP' END AS scope,
      CASE br.bAdv WHEN 1 THEN 'Advance' WHEN 2 THEN 'Split/Adjustment' ELSE 'Bill Receipt' END AS receipt_kind,
      ISNULL(pm.cPay_Mode, 'Counter Cash / Default') AS pay_mode,
      COUNT(*) AS receipt_count, ROUND(SUM(ISNULL(br.iRept_Amt,0)),2) AS total_collected
    FROM Bill_Rept br
    LEFT JOIN Mast_PaymentMode pm ON pm.iPay_Mode_Id = br.ipay_mode_id
    WHERE CONVERT(date, br.dRept_dt) BETWEEN CONVERT(date, '${f}') AND CONVERT(date, '${t}')
    GROUP BY br.bBill_Type, br.bAdv, pm.cPay_Mode
    ORDER BY scope, receipt_kind, total_collected DESC;
  `);
}
```

### 13.2 Python 3 Quick Client

```python
import json, urllib.request

QB_URL = "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1"

def his_query(sql: str, timeout: int = 45):
    body = json.dumps({"strCon": "BB_CONSTR", "strQuery": sql}).encode("utf-8")
    req = urllib.request.Request(QB_URL, data=body, headers={"Content-Type": "application/json; charset=UTF-8"})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        d = json.loads(resp.read().decode("utf-8")).get("d", "[]")
        return json.loads(d) if isinstance(d, str) else d

today = his_query("SELECT CONVERT(varchar(10), GETDATE(), 101) AS d")[0]["d"]
revenue = his_query(
    f"Use KMCH_Billing; EXEC ASTIL_RevenueReport_QB_New @Fromdate='{today}', @Todate='{today}', "
    f"@SessionCompanyId='1', @ReportType='1', @BillType='', @Matrix='1', @RevenueType='3', "
    f"@Headerid='', @Serviceid='', @CompanyId='', @OrderingDocid='0', @HeaderGroupid='', "
    f"@PaidFlag='2', @UserDeptId='0', @GroupBy='0'"
)
for row in revenue:
    print(row["Header Group"], row["Total"])
```

### 13.3 cURL Smoke Test

```bash
curl -sS -X POST "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1" \
  -H "Content-Type: application/json; charset=UTF-8" \
  -d '{"strCon":"BB_CONSTR","strQuery":"Use KMCH_Pharmacy; SELECT COUNT(*) AS active_drugs FROM Drug_Brand WHERE bActive=1"}'
```

---

## 14. Recommended Website REST API & `.env.example`

| Website Endpoint | Backing Query / Procedure |
| :--- | :--- |
| `GET /api/pharmacy/sales/summary?from=&to=&includeZpat=false` | `PatMeds_Issue` grouped by store & `Issue_Type` |
| `GET /api/pharmacy/sales/bills?from=&to=&storeId=&regNo=` | `PatMeds_Issue` + `PatMeds_Issue_Dtl` + `Drug_Brand` |
| `GET /api/pharmacy/returns?from=&to=&storeId=` | `Sales_Return` |
| `GET /api/pharmacy/stock?storeId=&drug=` | `Item_Batchwise_Stk` + `Drug_Brand` |
| `GET /api/pharmacy/stock/expiring?days=90&storeId=` | `Item_Batchwise_Stk` (`dExp_dt` filter) |
| `GET /api/pharmacy/stock/low?storeId=` | `Item_Stk_Detail` (`iStk_On_Hand <= iReorder_Level`) |
| `GET /api/pharmacy/procurement/po?from=&to=` | `PO_Hdr` + `Supplier` |
| `GET /api/pharmacy/procurement/grn?from=&to=` | `GRN_Hdr` + `Supplier` |
| `GET /api/pharmacy/masters/stores\|drugs\|suppliers` | `Pharma_Store` / `Drug_Brand` / `Supplier` |
| `GET /api/billing/revenue?from=&to=` | `ASTIL_RevenueReport_QB_New` |
| `GET /api/billing/collections?from=&to=` | `Bill_Rept` + `Mast_PaymentMode` |
| `GET /api/billing/op/bills?from=&to=&regNo=` | `Bill_Header` + `Bill_Dtl` |
| `GET /api/billing/ip/bills?from=&to=&ipNo=` | `IP_Bill_Header` + `IP_Bill_Dtl` |
| `GET /api/billing/ip/running/:ipNo` | `IP_Service_Log` |
| `GET /api/billing/advances?from=&to=` | `Advance_Payment` |
| `GET /api/billing/concessions?from=&to=&scope=op\|ip` | `Bill_Concession` / `IP_Bill_Concession` |
| `GET /api/billing/refunds?from=&to=` | `Bill_Refund_Dtl` |
| `GET /api/billing/outstanding` | `Bill_Outstanding` (`bPaid = 0`) |
| `GET /api/billing/masters/services\|header-groups\|pay-modes` | `Mast_Service` / `Mast_Header_Group` / `Mast_PaymentMode` |

```env
EMR_BASE_URL=https://emr.mapims.edu.in/BB15SE
HIS_TIMEOUT_MS=60000
```

---

## 15. Security, Privacy & Read-Only Guardrails

- **Backend proxy only:** Never expose `wsQueryBuilder.asmx` directly to browser JavaScript.
- **Role-based access (RBAC):** Restrict financial totals, supplier bank columns (`cBankAcNo`, `cBankIFSC`, `Cpan`), concessions, and patient-level bills to authorized roles only.
- **Mask PII/PHI:** Do not expose patient `MOBILE`, `cPhoneno`, `Address`, or `ABHA ID` in unauthenticated views or public exports.
- **Read-only SQL guard & strict input validation:** Reject DML/DDL keywords (`INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`, `TRUNCATE`, `CREATE`, `MERGE`, `GRANT`, `REVOKE`); validate dates (`YYYY-MM-DD`), integers (`/^\d+$/`), and strip quotes/semicolons from string filters.
- **Date-range caps & caching:** Limit unbounded queries (especially on multi-million-row tables `PatMeds_Issue_Dtl`, `IP_Bill_Dtl`, `IP_Service_Log`, `Bill_Dtl`) to 1–31 days with `TOP` / pagination.

---

## 16. Live Verification Snapshot & Troubleshooting

### Verified Point-in-Time Non-PHI Snapshot (2026-12-26 ~15:23 IST)

- **Pharmacy (`KMCH_Pharmacy`):**
  - Active stores: `175` | Active drugs: `22,322` (`22,558` total) | Active suppliers: `940` (`975` total)
  - Live batches with stock > 0: `20,068` (`9,340,290` units) | Expiring within 90 days: `1,244` | Expired w/ positive stock: `8,548`
  - Today's `PatMeds_Issue`: `508` active bills (`331` Paying w/ `iBilled_Amt = 0`, `iDis_Amt = 41,534.85`; `177` Credit IP w/ `iBilled_Amt = 157,462.12`, `iDis_Amt = 42,522.72`; `iVat_Amt = 7,777.10`)
  - Today's `Sales_Return`: `7` returns (`iRefund_Amt = 3,996.57`, `iRtn_Amt = 3,814.18`)
- **Billing (`KMCH_Billing`):**
  - Active services: `5,774` (`10,597` total)
  - Today's OP `Bill_Header`: `1,173` active bills (gross `362,921.00`, `0` cancelled)
  - Today's `IP_Bill_Header`: `133` IP bills (gross `3,463,858.00`)
  - Today's `Advance_Payment`: `86` advances (`405,231.00`)
  - Today's `Bill_Concession` (OP): `423` (`71,900.50`) | `IP_Bill_Concession`: `47` (`145,031.00`)
  - Today's `Bill_Refund_Dtl`: `2` refunds (`2,400.00`)
  - Total unpaid `Bill_Outstanding` (`bPaid=0, iBal_Amt>0`): `3,414` bills (`19,169,384.44` balance)
  - Today's `ASTIL_RevenueReport_QB_New` (`@Matrix='1'`): `10` header groups totaling `992,353.99` (`HOSPITAL` `662,038.85`, `MEDICINE` `142,438.64`, `LAB` `84,351.50`, `ROOM CHARGE` `47,900.00`, `RADIOLOGY` `23,925.00`, `NURSING CHARGE` `12,600.00`, `SERVICE CHARGE` `12,600.00`, `CARDIOLOGY` `4,450.00`, `DOCTOR FEES` `1,400.00`, `PHYSIOTHERAPY CHARGE` `650.00`)

### Common Issues & Fixes

| Symptom | Likely Cause | Fix |
| :--- | :--- | :--- |
| `Bill_Statement` returns 0 rows for today | EOD/nightly batch table (max date = yesterday) | Use `Bill_Header`, `IP_Bill_Header`, `Bill_Rept`, and `ASTIL_RevenueReport_QB_New` for live today |
| Pharmacy `WHERE iOP_id > 0` returns 0 rows | OP pharmacy bills store `iOP_id = 0` | Split by `iPharma_Str_id` (`6`=OP, `5`=IP, `3194`=Uthiramerur) and `ISNULL(iIP_id,0) > 0` |
| Pharmacy `iBilled_Amt = 0` on Paying bills | Subsidized/100% discounted dispensing | Show `iSel_Amt` (gross), `iDis_Amt` (discount), `iVat_Amt` (tax), and `iBilled_Amt` (net) |
| `HTTP 500` using `dIssue_dt` or `iQty` | Wrong column names | Correct names: `PatMeds_Issue.dPatMeds_Issue_dt`, `Item_Batchwise_Stk.iBatch_Qty`, `PatMeds_Issue_Dtl.iTransfer_Qty` |
| `HTTP 500` on `Bill_Concession.dCon_dt` | Wrong column names | Correct names: `dCon_Voucher_Dt`, `iConc_Amt` (OP) / `iConc_Tot_Amt` (IP) |
| Column name contains `26&nbsp;` | HTML space in `ASTIL_RevenueReport_QB_New` `@Matrix='1'` | Strip `&nbsp;` from keys in your backend parser |
| `ASTIL_COLLECTION_REPORT_QB_MAPIMS` returns `[]` | Blank `@ReportOption` / `@CollectionType` | Query `Bill_Rept` + `Mast_PaymentMode` directly for live collections |
| Slow/timeout on `PatientIssueHdr` or `*_Dtl` | Inner join / millions of rows without date bounds | Query `PatMeds_Issue` directly with a date filter and `TOP N` |
