# AI Training Knowledge: Stores, Inventory, GRN & Pharmacy (MAPIMS / BB15SE)

> This file is embedded into the hospital AI assistant's PostgreSQL knowledge base at startup
> (`backend/src/db.rs` -> `ai_knowledge_documents`). It is trained on STORES / INVENTORY / GRN /
> PHARMACY / LINKED MODULE data only.
>
> What the assistant can answer with this file:
> - Store hierarchy and all 175 active stores with their tier (1 ward, 2 department, 3 main pharmacy, 5 inventory/OT/CSSD).
> - Procurement, temp GRN, final GRN, batch stock, reorder, expiry, stock movement ledger, indents,
>   transfer notes, department usage and adjustments, per store or hospital-wide.
> - Patient-linked stock: which store dispensed to a patient (`PatMeds_Issue`), how much stock that store
>   holds, and the full PO -> temp GRN -> GRN -> batch chain.
> - Past-date stock from `ASTIL_Stock..PH_Item_Batchwise_StkDailyBackup` (latest 2026-12-29).
>
> Complex / multi-part questions the assistant must handle: "Show me the full flow from PO to patient
> dispensing for a store", "which store is short and why", "compare two stores' stock and expiry",
> "what moved on this date in this store", "was this GRN linked to its PO and temp GRN",
> "how much expired stock sits in a store", "what does this patient's medicine consumption say about that store's stock".
>
> Key facts to use: live data is in KMCH_Pharmacy; Kmch_Inventory is a 3-store legacy shell;
> ASTIL_Stock holds daily backups (use PH_Item_Batchwise_StkDailyBackup, not Stk_Item_Close which stops in 2018);
> exclude ZPATIENT (patient_type_id 62) from real patient dispensing; block DML/DDL and multi-million-row tables
> unless a date/store filter is given.

# MAPIMS / BB15SE HIS — Complete Stores, Inventory, GRN, Pharmacy & Linked Modules Guide

> **Purpose:** Self-contained technical specification for building another website or backend service that fetches **live Stores, Procurement, PO, Gate/Temp GRN, GRN, Multi-Store Batch Inventory, Inter-Store Transfers, Indents, Pharmacy Dispensing, Daily Stock Snapshots, and Linked Modules** from the MAPIMS / BackBone HIS (`BB15SE`).
>
> **Critical Live Architecture Finding (Verified 2026-12-30):**
> - **All live hospital Stores, Inventory, PO, Temp GRN, GRN, Indents, Stock Transfers, Adjustments, Consumption, and Pharmacy Dispensing run inside `KMCH_Pharmacy`** (175 active stores across 4 store types) — **NOT** inside `Kmch_Inventory` (which is a near-empty config shell with only 3 stores and 366 indent rows).
> - **Daily historical batch stock snapshots** run live inside **`ASTIL_Stock`** (`PH_Item_Batchwise_StkDailyBackup`: `14.67M` rows, latest `2026-12-29`).
> - **Assets** run live inside **`ASTIL_Asset`** (`3,093` assets, latest `2026-12-29`), linked optionally to GRN/PO columns.
>
> **Important Rules:**
> - Contains **zero real patient records, zero real supplier bank/PAN/IFSC details, and zero credentials**. All examples use synthetic placeholders (`<STORE_ID>`, `<PO_NO>`, `<GRN_NO>`, `<DRUG_ID>`, `<SUPPLIER_ID>`, `<UHID>`, `<IP_NO>`).
> - Always call BB15SE HIS from a **server-side backend** (never directly from browser JavaScript).
> - **Never use the `KMCH_EMR` module.**

---

## Table of Contents

1. [Connection, Base URLs & Live Linked Modules Matrix](#1-connection-base-urls--live-linked-modules-matrix)
2. [End-to-End Stores, GRN, Inventory & Pharmacy Flow](#2-end-to-end-stores-grn-inventory--pharmacy-flow)
3. [Store Hierarchy & Master Mapping (`Pharma_Store` — 175 Active Stores)](#3-store-hierarchy--master-mapping-pharma_store--175-active-stores)
4. [Procurement Stage — Purchase Orders (`PO_Hdr` / `PO_Dtl`) & Suppliers](#4-procurement-stage--purchase-orders-po_hdr--po_dtl--suppliers)
5. [GRN Stage — Gate/Temp GRN (`GRN_Temp_*`) → Final GRN (`GRN_Hdr` / `GRN_Dtl`)](#5-grn-stage--gatetemp-grn-grn_temp_--final-grn-grn_hdr--grn_dtl)
6. [Inventory & Batch Stock (`Item_Batchwise_Stk`, `Item_Stk_Detail`, `Stock_Ctrl_Register`)](#6-inventory--batch-stock-item_batchwise_stk-item_stk_detail-stock_ctrl_register)
7. [Inter-Store Indent, Approval & Transfer Flow (`Stk_Request` → `Stk_Request_App` → `Stk_Transfer_Note`)](#7-inter-store-indent-approval--transfer-flow-stk_request--stk_request_app--stk_transfer_note)
8. [Pharmacy Connect, Dept Consumption, Adjustments & Returns](#8-pharmacy-connect-dept-consumption-adjustments--returns)
9. [Linked Modules (`ASTIL_Stock`, `Kmch_Inventory`, `ASTIL_Asset`, `KMCH_CSSD`, Finance/Tally/Canteen)](#9-linked-modules-astil_stock-kmch_inventory-astil_asset-kmch_cssd-financetallycanteen)
10. [Verified Store / GRN / PO / Inventory Stored Procedure Signatures](#10-verified-store--grn--po--inventory-stored-procedure-signatures)
11. [Ready-to-Use Backend Code (Node.js, Python, cURL)](#11-ready-to-use-backend-code-nodejs-python-curl)
12. [Recommended Website REST API & `.env.example`](#12-recommended-website-rest-api--envexample)
13. [Security, Privacy & Read-Only Guardrails](#13-security-privacy--read-only-guardrails)
14. [Live Verification Snapshot (2026-12-30) & Troubleshooting](#14-live-verification-snapshot-2026-12-30--troubleshooting)

---

## 1. Connection, Base URLs & Live Linked Modules Matrix

| Environment | QueryBuilder POST Endpoint | Auth | Status (2026-12-30) |
| :--- | :--- | :---: | :--- |
| **Preferred (HTTPS Domain)** | `https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | None | Live & Working |
| **Internal Hospital LAN** | `http://192.168.103.37/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | None | Live & Working |

- **Header:** `Content-Type: application/json; charset=UTF-8`
- **Payload:** `{ "strCon": "BB_CONSTR", "strQuery": "Use KMCH_Pharmacy; SELECT ..." }`
- **Double-Encoded Response:** `{ "d": "[{...}]" }` — always parse `JSON.parse(res.d)` / `json.loads(res["d"])`.
- **Blocked Write / DML Endpoints (NEVER USE):** `fnsave`, `fnUpdate`, `fnDelete`, and all `INSERT`/`UPDATE`/`DELETE`/`DROP`/`ALTER`/`TRUNCATE`/`CREATE`/`MERGE` SQL.
- **ZPATIENT Rule:** `ZPATIENT` is always **`62`** (`KMCH_Billing..Mast_ConcessionSource.iConcession_Source_Id = 62`). Exclude `62` when calculating real patient pharmacy dispensing (`ISNULL(iPat_type_id, 0) <> 62`).
- **Date Formats:** Stored procedures expect **`MM/DD/YYYY`** (or `date`). Server clock is **IST (`+05:30`)**.

### Live Database Status (All Store & Linked Modules — Verified 2026-12-30)

| Database | Tables / Views / SPs | Live Status | Role in Stores Ecosystem |
| :--- | :---: | :--- | :--- |
| **`KMCH_Pharmacy`** | `457` / `78` / `1,327` | **LIVE** (`2026-12-30`) | **Primary Engine:** All 175 stores, PO, Temp GRN, GRN, batches, indents, transfers, adjustments, dept usage, returns, pharmacy sales |
| **`ASTIL_Stock`** | Daily backup DB | **LIVE** (`2026-12-29`) | Daily closing/historical batch stock (`PH_Item_Batchwise_StkDailyBackup`: `14.67M` rows; `PH_Item_Stk_DetailDailyBackup`: `9.41M` rows) |
| **`ASTIL_Asset`** | `79` / `2` / `241` | **LIVE** (`2026-12-29`) | Biomedical/hospital assets (`Mast_Asset_Def`: `3,093`, `Asset_AMC`: `97`) with GRN/PO link columns |
| **`Kmch_Inventory`** | `217` / `18` / `954` | **Minimal / Legacy Shell** | Only `3` stores, `366` indent rows (`PurcIndent_StkReq_Dtl`), `20` stock update rows — keep for schema/Tally view references only |
| **`KMCH_CSSD`** | `66` / `8` / `88` | **Historical Only** | `Sterlized_Batch` latest `2018-01-11`; `Stk_Request` latest `2015-12-01` (live CSSD stock sits in `KMCH_Pharmacy` store `1005` & `2007`) |
| **`ASTIL_Finance`** | `28` / `1` / `30` | **Empty / Shell** | Only `Mast_Account_Type` (`4` rows) |
| **`ASTIL_Tally`** | `39` / `1` / `23` | **Empty / Shell** | `0` populated rows |
| **`ASTIL_Canteen`** | Config only | **Minimal** | `1` store (`Mast_Stores`), `40` rows in `Dir_Cant_Bill_Report` |

---

## 2. End-to-End Stores, GRN, Inventory & Pharmacy Flow

```mermaid
flowchart TD
  SUP["1. Supplier Master (KMCH_Pharmacy.Supplier: 975 / 940 active)"]
  PO["2. Purchase Order (PO_Hdr -> PO_Dtl: 6,348 POs, 191 / 30d)<br/>Central Drug Store (1) & Inventory Store (2006)"]
  GRNT["3. Gate Entry / Temp GRN (GRN_Temp_Hdr -> GRN_Temp_Dtl: 12,713 / 550 in 30d)"]
  GRN["4. Final Approved GRN (GRN_Hdr -> GRN_Dtl: 10,044 / 449 in 30d)<br/>100% linked to PO & Temp GRN"]
  BATCH["5. Live Batch Stock (Item_Batchwise_Stk: 83,278 batches)<br/>+ Store Summary (Item_Stk_Detail: 63,327)<br/>+ Daily Backup (ASTIL_Stock.PH_Item_Batchwise_StkDailyBackup)"]
  LEDGER["6. Movement Ledger (Stock_Ctrl_Register: 2.53M rows)<br/>+ Item_Stk_Trans_Log (2.02M) + Item_Stk_Detail_Log (2.44M)"]

  IND["7. Inter-Store Indent (Stk_Request -> Stk_Request_Dtl: 19,247 / 543 in 30d)"]
  APP["8. Indent Approval (Stk_Request_App -> Stk_Request_App_Dtl: 27,257)"]
  TRN["9. Stock Transfer Note (Stk_Transfer_Note -> Dtl: 8,917 / 160 in 30d)<br/>Main Stores -> IP/OP/ER Pharmacies, Wards, OT, Lab, CSSD, Clinics"]

  subgraph OUT["10. Outward Consumption, Dispensing & Linked Modules"]
    PH["Pharmacy Dispensing (PatMeds_Issue / Dtl)<br/>IP Pharmacy (5), OP Pharmacy (6), Uthiramerur (3194), ER (3193)"]
    DU["Dept Consumption (StkDept_Usage: 18,497)<br/>Wards / OT / Lab / Blood Bank / Dietary"]
    SR["Patient Sales Return (Sales_Return / Dtl: 13,645)"]
    STRN["Inter-Store Return (Stk_Return / Dtl: 116)"]
    PR["Supplier Purchase Return (Purchase_Return / Dtl: 4)"]
    ADJ["Stock Adjustment (Stk_Adj: 2,631)"]
    AST["Assets & AMC (ASTIL_Asset.Mast_Asset_Def: 3,093)"]
  end

  SUP --> PO --> GRNT --> GRN --> BATCH
  GRN --> AST
  BATCH --> LEDGER
  BATCH --> IND --> APP --> TRN --> OUT
  TRN --> BATCH
  BATCH --> PH
  PH --> SR --> BATCH
  DU --> LEDGER
  STRN --> BATCH
  PR --> BATCH
  ADJ --> BATCH
```

### Live Verified Referential Integrity (2026-12-30)

- **`PO_Hdr` → `GRN_Temp_Hdr` → `GRN_Hdr`:** **`448 / 448` (`100.0%`)** of GRNs in the last 30 days link back to **both** a `PO_Hdr` (`iPO_id > 0`) and a `GRN_Temp_Hdr` (`iGRN_Temp_id`).
- **`GRN_Hdr` → `GRN_Dtl` → `Item_Batchwise_Stk`:** **`460 / 460` (`100.0%`)** of GRN line items in the last 7 days map directly to a live batch row via `iBatch_Stk_Dtl_id`.
- **`Stk_Request` → `Stk_Request_App` → `Stk_Transfer_Note` (last 30d):** `543` indents → `677` approval batches → `109` linked transfer notes (plus `51` direct/older-indent transfers = `160` total).

---

## 3. Store Hierarchy & Master Mapping (`Pharma_Store` — 175 Active Stores)

`KMCH_Pharmacy..Pharma_Store` organizes **every hospital store, pharmacy, ward sub-store, OT/CSSD/Lab/Blood Bank store, and satellite clinic** under 4 `iStr_Type` tiers:

| `iStr_Type` | Tier / Purpose | Active | Inactive | Key Examples (`iPharma_Str_id`) |
| :---: | :--- | :---: | :---: | :--- |
| **`3`** | **Main Drug Stores & Dispensing Pharmacies** | **`7`** | `2` | `1` `CENTRAL DRUG STORE` (`iRaise_PO=1`), `5` `MAPIMS IP PHARMACY`, `6` `MAPIMS OP PHARMACY`, `3061` `INSURANCE PHARMACY`, `3190` `PRIME CLINIC`, `3193` `MAPIMS ER PHARMACY`, `3194` `UTHIRAMERUR STORES` |
| **`5`** | **General Inventory, OT, CSSD & Equipment Stores** | **`7`** | `2` | `2006` `INVENTORY STORE` (`iRaise_PO=1`), `7` `OT STORE`, `1005` `CSSD STORE`, `1006` `KIT STORE`, `2007` `STERILIZATION STORE`, `3178` `INSTRUMENTAL EQUIPMENTS`, `4` `TEST PHARMACY OLD` |
| **`2`** | **Department Sub-Stores** | **`113`** | `11` | `3005` `GASTROENTEROLOGY`, `3006` `BLOOD BANK`, `3009` `ICU`, `3010` `IMPLANT`, `3011` `LABORATORY`, `3012` `MICROBIOLOGY`, `3013` `MOLECULAR BIOLOGY`, `3014` `NEPHROLOGY`, `3015` `NEUROLOGY`, `3019` `DIETARY` |
| **`1`** | **Ward Sub-Stores** | **`48`** | `11` | `3062` `MALE MEDICAL WARD`, `3063` `ADMITTING WARD`, `3064` `AICU`, `3065` `CICU`, `3066` `CATH LAB WARD`, `3069` `CRADLE WARD`, `3072` `DIALYSIS WARD`, `3073` `FEMALE ENT WARD`, `3074` `FEMALE MEDICAL WARD` |

> **Top Actual Transfer Corridors (Last 30 Days, Verified 2026-12-30):**
> - `CENTRAL DRUG STORE (1)` → `MAPIMS IP PHARMACY (5)` (`32`), `BLOOD BANK` (`18`), `MAPIMS OP PHARMACY (6)` (`8`), `PHLEBOTOMY` (`8`), `CSSD STORE` (`6`), `UTHIRAMERUR STORES` (`5`), `KALAVAI` / `MADURANTHAKAM` / `VENMALAGARAM` Health Centres (`10`), `HISTOPATHOLOGY` (`3`), `OPERATION THEATRE` (`3`)
> - `INVENTORY STORE (2006)` → `BLOOD BANK` (`10`), `MAINTENANCE` (`5`), `CSSD STORE` (`3`), `OPERATION THEATRE` (`1`), `PURCHASE DPT` (`1`)
> - Reverse/balancing: `MAPIMS IP PHARMACY` ↔ `CENTRAL DRUG STORE` (`12`), `MAPIMS OP PHARMACY` ↔ `MAPIMS IP PHARMACY` (`11`), `MAPIMS OP PHARMACY` → `MAPIMS ER PHARMACY` (`4`)

```sql
-- All active stores grouped by tier
Use KMCH_Pharmacy;
SELECT
  ps.iPharma_Str_id,
  ps.cPharma_Str_Name,
  ps.cPharma_Str_Short_Name,
  ps.iStr_Type,
  ps.iStr_Reports_To,
  parent.cPharma_Str_Name AS reports_to_store,
  ps.iDept_id,
  md.cDept_Name AS department,
  ps.iBilling,
  ps.iRaise_PO
FROM Pharma_Store ps
LEFT JOIN Pharma_Store parent ON parent.iPharma_Str_id = ps.iStr_Reports_To
LEFT JOIN kmch_frontoffice.dbo.Mast_Dept md ON md.iDept_id = ps.iDept_id
WHERE ps.bActive = 1
ORDER BY ps.iStr_Type, ps.cPharma_Str_Name;
```

---

## 4. Procurement Stage — Purchase Orders (`PO_Hdr` / `PO_Dtl`) & Suppliers

### 4.1 Core Tables

- **`Supplier`** (`975` total / `940` active): `iSupplier_id`, `cSupplier_Name`, `cSupp_Short_Name`, `cContact_Person`, `cPhone`, `cMobile`, `cEmail`, `cTIN_No`, `iGST_NO`, `cDL_No1`, `cDl_No2`, `iCredit_Days`, `bActive` *(**block** `cBankAcNo`, `cBankIFSC`, `cBankName`, `Cpan` in non-finance UIs!)*
- **`PO_Hdr`** (`6,348` rows; `191` / 30d; latest `2026-12-29`): `iPO_id`, `iPO_No`, `dPO_Dt`, `iSupplier_id`, `iPharma_Str_id` *(active PO issuers: `1` Central Drug Store, `2006` Inventory Store)*, `iPO_Status`, `iOrder_Status`, `iGRN_Raised`, `iPO_Reject`, `iPO_Sign`, `bAppr_Lvl`, `iPO_TotPrice`, `iPO_TotVat`, `iPO_TotDis`, `iPO_Cost`, `cRemarks`, `bActive`
- **`PO_Dtl`** (`162,770` rows): `iPO_Dtl_id`, `iPO_id`, `iDrug_Brand_id`, `iPO_Qty`, `iPending_Qty`, `iFree_Qty`, `iRejected_Qty`, `iPO_Price`, `iItem_Dis`, `iTotTaxVal`, `iMRP`, `iPTR`, `iDrug_Pack_Qty`
- **`PO_Cancelled`** (`14` rows), **`PO_Hdr_Amendment`** (`18` rows), **`PO_Dtl_Amendment`** (`159` rows), **`PurcIndent_Appr_Log`** (`98` rows)

```sql
-- Open / Pending Purchase Orders with supplier & line counts
Use KMCH_Pharmacy;
SELECT
  po.iPO_id, po.iPO_No, CONVERT(varchar(10), po.dPO_Dt, 121) AS po_dt,
  ps.cPharma_Str_Name AS store_name,
  sup.cSupplier_Name AS supplier,
  po.iPO_Status, po.iGRN_Raised, po.iPO_Sign,
  ROUND(ISNULL(po.iPO_TotPrice, 0), 2) AS net_price,
  ROUND(ISNULL(po.iPO_TotVat, 0), 2) AS tax_amt,
  ROUND(ISNULL(po.iPO_Cost, 0), 2) AS total_cost,
  COUNT(d.iPO_Dtl_id) AS line_items,
  SUM(CASE WHEN ISNULL(d.iPending_Qty, 0) > 0 THEN 1 ELSE 0 END) AS pending_lines
FROM PO_Hdr po
LEFT JOIN PO_Dtl d ON d.iPO_id = po.iPO_id
LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = po.iPharma_Str_id
LEFT JOIN Supplier sup ON sup.iSupplier_id = po.iSupplier_id
WHERE po.bActive = 1 AND ISNULL(po.iPO_Reject, 0) = 0
  AND CONVERT(date, po.dPO_Dt) >= DATEADD(day, -30, CONVERT(date, GETDATE()))
GROUP BY po.iPO_id, po.iPO_No, po.dPO_Dt, ps.cPharma_Str_Name, sup.cSupplier_Name,
  po.iPO_Status, po.iGRN_Raised, po.iPO_Sign, po.iPO_TotPrice, po.iPO_TotVat, po.iPO_Cost
ORDER BY po.dPO_Dt DESC;
```

---

## 5. GRN Stage — Gate/Temp GRN (`GRN_Temp_*`) → Final GRN (`GRN_Hdr` / `GRN_Dtl`)

- **`GRN_Temp_Hdr`** (`12,713` rows; `550` / 30d; latest `2026-12-30`): staging / verification / gate-entry GRN linked to `iPO_Id` and final `iGRN_Id` (`cInvNo`, `dInvDt`, `cDcNo`, `cGRN_GatPass_No`, `dGRN_GatPass_Dt`, `iGRN_Temp_Status`, `bAppr_Lvl`, `iGRN_Temp_Total`, `bActive`)
- **`GRN_Temp_Dtl`** (`82,584` rows): staged line items (`iGRN_Temp_id`, `iPO_Dtl_Id`, `iDrug_Brand_id`, `cBatch`, `dExp_Dt`, `iBatch_Qty`, `iFree_Qty`, `iPO_Price`, `iMRP`, `iPending_Qty`, `iBatch_Stk_Dtl_id`)
- **`GRN_Hdr`** (`10,044` rows; `449` / 30d; latest `2026-12-30`): final approved Goods Receipt Note (`iGRN_id`, `iGRN_No`, `dGRN_dt`, `iSupplier_id`, `iPO_id`, `iPharma_Str_id`, `cInvNo`, `dInvDt`, `cDcNo`, `iGRN_Amount`, `iGRN_Vat`, `iGRN_Total`, `bSentToAC`, `bActive`)
- **`GRN_Dtl`** (`53,736` rows): finalized line items with **`iBatch_Stk_Dtl_id`** (`100%` matched to `Item_Batchwise_Stk`), **`iPo_Dtl_Id`**, `cBatch`, `dExp_Dt`, `iBatch_Qty`, `iFree_Qty`, `iPO_Price`, `iPO_Cost`, `iDiscount`, `iSel_Price`, `iMRP`
- **`GRN_Cancelled`** (`56` rows), **`GRN_Temp_CrDr_Note`** (`2,572` rows), **`GRN_Outstanding`** (`4` rows)

```sql
-- Full PO -> Temp GRN -> Final GRN -> Line Item -> Live Batch Stock trace
Use KMCH_Pharmacy;
SELECT TOP 200
  po.iPO_No AS po_no, CONVERT(varchar(10), po.dPO_Dt, 121) AS po_dt,
  gt.iGRN_Temp_No AS temp_grn_no, gt.cGRN_GatPass_No AS gatepass_no,
  g.iGRN_No AS grn_no, CONVERT(varchar(10), g.dGRN_dt, 121) AS grn_dt,
  g.cInvNo AS invoice_no, CONVERT(varchar(10), g.dInvDt, 121) AS invoice_dt,
  ps.cPharma_Str_Name AS receiving_store,
  sup.cSupplier_Name AS supplier,
  db.cDrug_Brand AS item_name,
  gd.cBatch AS batch_no,
  CONVERT(varchar(10), gd.dExp_Dt, 121) AS expiry_dt,
  gd.iBatch_Qty AS recv_qty, gd.iFree_Qty AS free_qty,
  gd.iPO_Price AS po_rate, gd.iMRP AS mrp,
  bs.iBatch_Qty AS current_qty_on_hand,
  g.bSentToAC AS sent_to_accounts
FROM GRN_Hdr g
INNER JOIN GRN_Dtl gd ON gd.iGRN_id = g.iGRN_id
LEFT JOIN GRN_Temp_Hdr gt ON gt.iGRN_Id = g.iGRN_id AND gt.bActive = 1
LEFT JOIN PO_Hdr po ON po.iPO_id = g.iPO_id
LEFT JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = gd.iBatch_Stk_Dtl_id
LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = bs.iDrug_Brand_id
LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = g.iPharma_Str_id
LEFT JOIN Supplier sup ON sup.iSupplier_id = g.iSupplier_id
WHERE g.bActive = 1
  AND CONVERT(date, g.dGRN_dt) >= DATEADD(day, -7, CONVERT(date, GETDATE()))
ORDER BY g.dGRN_dt DESC, gd.iGRN_dtl_id ASC;
```

---

## 6. Inventory & Batch Stock (`Item_Batchwise_Stk`, `Item_Stk_Detail`, `Stock_Ctrl_Register`)

### 6.1 Core Ledger & Stock Tables

- **`Item_Batchwise_Stk`** (`83,278` rows): live batch-level qty, cost, MRP, expiry, block flag, barcode (`cBatch_BarCode`), and GRN back-link (`iGRN_Dtl_id`).
- **`Item_Stk_Detail`** (`63,327` rows): item × store rollup (`iStk_On_Hand`, `iLedger_Bal`, `iMin_Stk_Level`, `iMax_Stk_Level`, `iReorder_Level`, `iReorder_Qty`, `dLast_Issue_Dt`, `dLast_GRN_Dt`).
- **`Stock_Ctrl_Register`** (`2,531,205` rows): complete movement ledger (`dTrans_dt`, `iTrans_id`, `iTrans_no`, `iPharma_Str_id`, `iStr_id_To`, `iTrans_qty`, `iTrans_Type`, `iBal_Qty`).
  - **Live verified `iTrans_Type` values (last 30d):**
    `'Issue'` (`83,602`), `'Stock Issue'` (`4,234`), `'Opening Stock'` (`2,403`), `'Receipts'` (`2,188`), `'Sales Return'` (`2,010`), `'Batch Stock'` (`1,585`), `'Stock Recpt'` (`1,287`), `'Department Usage'` (`82`), `'Stock Adjustment'` (`16`), `'Issue Cancel'` (`8`), `'Receipts Cancel'` (`4`), `'Stock Rtn'` (`2`).
- **`Item_Stk_Trans_Log`** (`2,021,224` rows) & **`Item_Stk_Detail_Log`** (`2,437,557` rows): opening/transaction/closing stock audit logs.

```sql
-- 1. Stock valuation summary across all active stores
Use KMCH_Pharmacy;
SELECT
  ps.iPharma_Str_id, ps.cPharma_Str_Name AS store_name, ps.iStr_Type,
  COUNT(*) AS active_batches,
  ROUND(SUM(ISNULL(bs.iBatch_Qty, 0)), 2) AS total_units,
  ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iPO_Price, 0)), 2) AS cost_value,
  ROUND(SUM(ISNULL(bs.iBatch_Qty, 0) * ISNULL(bs.iMRP, 0)), 2) AS mrp_value,
  SUM(CASE WHEN bs.dExp_dt < GETDATE() THEN 1 ELSE 0 END) AS expired_batches,
  SUM(CASE WHEN bs.dExp_dt BETWEEN GETDATE() AND DATEADD(day, 90, GETDATE()) THEN 1 ELSE 0 END) AS exp_90d_batches
FROM Item_Batchwise_Stk bs
INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id
WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0
GROUP BY ps.iPharma_Str_id, ps.cPharma_Str_Name, ps.iStr_Type
ORDER BY cost_value DESC;

-- 2. Item movement ledger (bounded by date — Stock_Ctrl_Register has 2.53M rows!)
Use KMCH_Pharmacy;
SELECT TOP 200
  CONVERT(varchar(19), r.dTrans_dt, 120) AS trans_dt,
  r.iTrans_Type AS trans_type,
  r.iTrans_no AS trans_no,
  pf.cPharma_Str_Name AS store_name,
  pt.cPharma_Str_Name AS to_store,
  db.cDrug_Brand AS item_name,
  bs.cBatch AS batch_no,
  r.iTrans_qty AS qty,
  r.iBal_Qty AS balance_after
FROM Stock_Ctrl_Register r
LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = r.iDrug_Brand_id
LEFT JOIN Item_Batchwise_Stk bs ON bs.iBatch_Stk_Dtl_id = r.iBatch_Stk_Dtl_id
LEFT JOIN Pharma_Store pf ON pf.iPharma_Str_id = r.iPharma_Str_id
LEFT JOIN Pharma_Store pt ON pt.iPharma_Str_id = r.iStr_id_To
WHERE r.bActive = 1
  AND CONVERT(date, r.dTrans_dt) = CONVERT(date, '2026-12-30')
  AND r.iPharma_Str_id = 1 -- Central Drug Store
ORDER BY r.dTrans_dt DESC;
```

---

## 7. Inter-Store Indent, Approval & Transfer Flow (`Stk_Request` → `Stk_Request_App` → `Stk_Transfer_Note`)

```sql
-- Full indent -> approval -> transfer note pipeline (last 30d)
Use KMCH_Pharmacy;
SELECT TOP 200
  r.iReq_no AS indent_no,
  CONVERT(varchar(19), r.dStk_Req_dt, 120) AS indent_dt,
  pf.cPharma_Str_Name AS requesting_store,
  pt.cPharma_Str_Name AS supplying_store,
  r.iReq_Status AS req_status, r.bUrgent AS is_urgent,
  db.cDrug_Brand AS item_name,
  rd.iReq_Qty AS req_qty, rd.iPending_Qty AS pending_qty,
  a.iStk_App_No AS app_no, CONVERT(varchar(19), a.dStk_App_dt, 120) AS app_dt,
  ad.iApprove_Qty AS approved_qty,
  t.iStk_Transfer_Nt_id AS transfer_id, t.cRec_Issue_No AS issue_no,
  CONVERT(varchar(19), t.dStk_Transfer_Nt_dt, 120) AS transfer_dt,
  CONVERT(varchar(19), t.dStkrecDt, 120) AS received_dt,
  td.iTransfer_Qty AS transferred_qty
FROM Stk_Request r
INNER JOIN Stk_Request_Dtl rd ON rd.iStk_Req_id = r.iStk_Req_id
LEFT JOIN Drug_Brand db ON db.iDrug_Brand_id = rd.iDrug_Brand_id
LEFT JOIN Pharma_Store pf ON pf.iPharma_Str_id = r.iPharma_Str_id
LEFT JOIN Pharma_Store pt ON pt.iPharma_Str_id = r.iPharma_Str_id_To
LEFT JOIN Stk_Request_App a ON a.iStk_Req_id = r.iStk_Req_id
LEFT JOIN Stk_Request_App_Dtl ad ON ad.iStk_Req_App_id = a.iStk_Req_App_id AND ad.iStk_Request_Dtl_id = rd.iStk_Request_Dtl_id
LEFT JOIN Stk_Transfer_Note t ON t.iStk_Req_id = r.iStk_Req_id AND t.bActive = 1
LEFT JOIN Stk_Transfer_Note_Dtl td ON td.iStk_Transfer_Nt_id = t.iStk_Transfer_Nt_id AND td.iStk_Request_Dtl_id = rd.iStk_Request_Dtl_id
WHERE r.bActive = 1
  AND CONVERT(date, r.dStk_Req_dt) >= DATEADD(day, -7, CONVERT(date, GETDATE()))
ORDER BY r.dStk_Req_dt DESC;
```

---

## 8. Pharmacy Connect, Dept Consumption, Adjustments & Returns

- **Pharmacy Patient Dispensing (connects Store Stock → Patient Bills):** `PatMeds_Issue` (`588,293` rows; `20,069` / 30d; latest `2026-12-30`) + `PatMeds_Issue_Dtl` (`2.06M`) → deducts `Item_Batchwise_Stk` via `iBatch_Stk_Dtl_id`. *(Full pharmacy billing details in [PHARMACY_BILLING_FULL_DATA_GUIDE.md](PHARMACY_BILLING_FULL_DATA_GUIDE.md).)*
  - Main dispensing stores: `5` (`MAPIMS IP PHARMACY`), `6` (`MAPIMS OP PHARMACY`), `3194` (`UTHIRAMERUR STORES`), `3193` (`MAPIMS ER PHARMACY`), `3061` (`INSURANCE PHARMACY`).
  - Remember: OP pharmacy sets `iOP_id = 0` — filter OP vs IP using `iPharma_Str_id` and `ISNULL(iIP_id, 0) > 0`, and exclude `ZPATIENT` (`ISNULL(iPat_type_id, 0) <> 62`).
- **Department Consumption (`StkDept_Usage` — `18,497` rows; `82` / 30d; latest `2026-12-16`):** `iStkDept_Usage_No`, `iPharma_Str_id`, `iBatch_Stk_Dtl_id`, `iUsage_Qty`, `cUsage_Reason`, `iUsage_Type`, `iIP_Id`, `dCreate_dt`.
- **Inter-Store Stock Returns (`Stk_Return` / `Stk_Return_Dtl` — `116` / `210` rows; latest `2026-12-21`):** returns from sub-stores/pharmacies back to `iTo_Pharma_Str_id` linked to `iStk_Transfer_Nt_id`.
- **Stock Adjustments (`Stk_Adj` — `2,631` rows; `16` / 30d; latest `2026-12-04`):** `iAdj_Qty`, `iOP_Stk`, `iTrns_Stk`, `iCls_Stk`, `cAdj_Reason`, `iAdj_Reason_Type`, `iStk_Adj_Mode`.
- **Supplier Purchase Returns (`Purchase_Return` / `Dtl` — `4` rows; latest `2026-03-27`):** supplier returns linked via `iGRN_id` / `iGRN_Dtl_Id`.

---

## 9. Linked Modules (`ASTIL_Stock`, `Kmch_Inventory`, `ASTIL_Asset`, `KMCH_CSSD`, Finance/Tally/Canteen)

### 9.1 `ASTIL_Stock` — Historical Daily Closing Stock (**LIVE**)

Use `ASTIL_Stock..PH_Item_Batchwise_StkDailyBackup` (`14.67M` rows; latest `dStk_dt = 2026-12-29`) when your website needs **stock "as of" a past date**:

```sql
Use ASTIL_Stock;
SELECT TOP 200
  CONVERT(varchar(10), b.dStk_dt, 121) AS stock_date,
  b.iPharma_Str_id, ps.cPharma_Str_Name AS store_name,
  db.cDrug_Brand AS item_name, b.cBatch AS batch_no,
  b.iBatch_Qty AS closing_qty, b.iPO_Price AS po_rate, b.iMRP AS mrp
FROM PH_Item_Batchwise_StkDailyBackup b
LEFT JOIN KMCH_Pharmacy.dbo.Pharma_Store ps ON ps.iPharma_Str_id = b.iPharma_Str_id
LEFT JOIN KMCH_Pharmacy.dbo.Drug_Brand db ON db.iDrug_Brand_id = b.iDrug_Brand_id
WHERE CONVERT(date, b.dStk_dt) = CONVERT(date, '2026-12-29')
  AND b.iPharma_Str_id = 1 AND b.iBatch_Qty > 0
ORDER BY db.cDrug_Brand;
```

*(Note: `ASTIL_Stock..Stk_Item_Close` stopped on `2018-05-18` — always use `PH_Item_Batchwise_StkDailyBackup`!)*

### 9.2 `ASTIL_Asset` — Hospital Assets & AMC (**LIVE**)

`Mast_Asset_Def` (`3,093` rows, latest `2026-12-29`), `Asset_AMC` (`97`), `Mast_Placed_Loc` (`107`), `Mast_Servicer` (`94`), `Mast_Asset_Grp` (`17`), `Asset_Category` (`12`), `Asset_Transfer` (`2`). Includes optional PO/GRN link columns: `iSupplier_Id`, `iPO_No`, `dPO_Date`, `bGRN`, `iGrn_Dtl_id`, `dGRN_Dt`, `iGrn_ItemPrice`, `dQA_Due_Dt`, `dCalibration_Due_Dt`. *(Currently `bGRN=1` count is `0`.)*

### 9.3 `Kmch_Inventory`, `KMCH_CSSD`, `ASTIL_Finance`, `ASTIL_Tally`, `ASTIL_Canteen`

- **`Kmch_Inventory`:** Contains only 3 stores (`1` `GENERAL STORE`, `2` `CONSIGNMENT STORE`, `3` `GENERAL WARD`) and `366` indent rows (`PurcIndent_StkReq_Dtl`). Useful mainly for legacy Tally views (`GRN_TallyData*`) if enabled later.
- **`KMCH_CSSD`:** Legacy sterilization records (`Sterlized_Batch` latest `2018-01-11`, `Stk_Request` latest `2015-12-01`). **Live CSSD & sterilization stock** sits in `KMCH_Pharmacy` stores **`1005` (`CSSD STORE`)**, **`1006` (`KIT STORE`)**, and **`2007` (`STERILIZATION STORE`)**.
- **`ASTIL_Finance` / `ASTIL_Tally`:** Present on SQL instance, currently unpopulated shells.

---

## 10. Verified Store / GRN / PO / Inventory Stored Procedure Signatures

All reside in **`KMCH_Pharmacy`** (verified from `sys.parameters`):

| Stored Procedure | Verified Parameters |
| :--- | :--- |
| `Pharm_PO_Rpt_QB` | `@Opt(int), @FromDt(datetime), @ToDate(datetime), @SuppId(int), @DrugId(int), @StrId(int), @Status(varchar)` |
| `Pharm_Rpt_GRN_Details_QB` | `@StrId(int), @DrugId(int), @SupId(int), @MfrId(int), @MedType(int), @DrugTax(int), @SrtBy(int), @FrmDt(date), @ToDt(date)` |
| `Pharm_QB_GRN_Audit_KMCH` | `@strId(int), @frmdt(datetime), @Todt(datetime)` |
| `Pharm_QB_PurchaseRpt_Audit_KMCH` | `@strId(int), @frmdt(datetime), @Todt(datetime)` |
| `PHARM_QB_PURINDENT_STATUS` | `@FrmDt(datetime), @Todt(datetime), @StrId(int), @PINo(int), @POStat(int)` |
| `Inven_Rpt_Sales_ReqTransfer_QB` | `@Opt(int), @FrmDt(datetime), @ToDt(datetime), @StrId(int), @ToStrId(int), @DrugId(int), @MfrId(int), @OrdBy(varchar), @Status(varchar), @Pending(varchar), @DeptType(int), @RecPend(varchar), @GenericId(varchar), @type(int)` |
| `Inven_Rpt_Stock_Date_List_QB` | `@StoreID(int), @StkDt(date), @DrugBrand_ID(int), @Supplier_ID(int), @Manf_ID(int), @Location_ID(int), @MedType(int), @ROL(int), @StkLvl(int), @ZeroStk(int), @DBTypeId(varchar)` |
| `Inven_ItemTransaction_Report_QB` | `@StrId(int), @Opt(int), @FrmDt(date), @ToDt(date), @TransType(int)` |

---

## 11. Ready-to-Use Backend Code (Node.js, Python, cURL)

### 11.1 Node.js (`storesClient.js` — ESM, Node 20+)

```javascript
import axios from 'axios';

const BASE_URL = (process.env.EMR_BASE_URL || 'https://emr.mapims.edu.in/BB15SE').replace(/\/+$/, '');
const QB_URL = `${BASE_URL}/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`;
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const INT_RE = /^\d{1,10}$/;

const assertDate = (d) => { if (!DATE_RE.test(d)) throw new Error('Expected YYYY-MM-DD'); return d; };
const assertInt = (v) => { const s = String(v ?? '0'); if (!INT_RE.test(s)) throw new Error('Expected integer'); return s; };

async function runQuery(strQuery) {
  const { data } = await axios.post(
    QB_URL,
    { strCon: 'BB_CONSTR', strQuery },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: 60_000 },
  );
  const raw = data?.d;
  const parsed = typeof raw === 'string' && raw.trim() ? JSON.parse(raw) : raw;
  return Array.isArray(parsed) ? parsed : [];
}

// 1. All active stores by tier
export const getStores = () => runQuery(`
  Use KMCH_Pharmacy;
  SELECT ps.iPharma_Str_id, ps.cPharma_Str_Name AS store_name, ps.iStr_Type,
    ps.iStr_Reports_To, ps.iBilling, ps.iRaise_PO
  FROM Pharma_Store ps WHERE ps.bActive = 1 ORDER BY ps.iStr_Type, ps.cPharma_Str_Name;
`);

// 2. PO -> Temp GRN -> Final GRN trace
export const getGrnTrace = (fromIso, toIso = fromIso, { storeId = 0 } = {}) => {
  const f = assertDate(fromIso), t = assertDate(toIso), s = assertInt(storeId);
  const sf = s !== '0' ? `AND g.iPharma_Str_id = ${s}` : '';
  return runQuery(`
    Use KMCH_Pharmacy;
    SELECT po.iPO_No AS po_no, gt.iGRN_Temp_No AS temp_grn_no, g.iGRN_No AS grn_no,
      CONVERT(varchar(10), g.dGRN_dt, 121) AS grn_dt, g.cInvNo AS invoice_no,
      ps.cPharma_Str_Name AS store_name, sup.cSupplier_Name AS supplier,
      g.iGRN_Amount AS amount, g.iGRN_Vat AS tax_amt, g.iGRN_Total AS total_amt
    FROM GRN_Hdr g
    LEFT JOIN GRN_Temp_Hdr gt ON gt.iGRN_Id = g.iGRN_id AND gt.bActive = 1
    LEFT JOIN PO_Hdr po ON po.iPO_id = g.iPO_id
    LEFT JOIN Pharma_Store ps ON ps.iPharma_Str_id = g.iPharma_Str_id
    LEFT JOIN Supplier sup ON sup.iSupplier_id = g.iSupplier_id
    WHERE g.bActive = 1 ${sf}
      AND CONVERT(date, g.dGRN_dt) BETWEEN CONVERT(date, '${f}') AND CONVERT(date, '${t}')
    ORDER BY g.dGRN_dt DESC;
  `);
};

// 3. Stock valuation & expiry snapshot by store
export const getStoreValuation = () => runQuery(`
  Use KMCH_Pharmacy;
  SELECT ps.iPharma_Str_id, ps.cPharma_Str_Name AS store_name, ps.iStr_Type,
    COUNT(*) AS active_batches, ROUND(SUM(ISNULL(bs.iBatch_Qty,0)),2) AS total_units,
    ROUND(SUM(ISNULL(bs.iBatch_Qty,0)*ISNULL(bs.iPO_Price,0)),2) AS cost_value,
    ROUND(SUM(ISNULL(bs.iBatch_Qty,0)*ISNULL(bs.iMRP,0)),2) AS mrp_value,
    SUM(CASE WHEN bs.dExp_dt < GETDATE() THEN 1 ELSE 0 END) AS expired_batches
  FROM Item_Batchwise_Stk bs
  INNER JOIN Pharma_Store ps ON ps.iPharma_Str_id = bs.iPharma_Str_id
  WHERE bs.bActive = 1 AND bs.iBatch_Qty > 0
  GROUP BY ps.iPharma_Str_id, ps.cPharma_Str_Name, ps.iStr_Type
  ORDER BY cost_value DESC;
`);
```

### 11.2 Python 3 & cURL Quick Test

```python
import json, urllib.request

QB_URL = "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1"

def his_query(sql: str, timeout: int = 45):
    body = json.dumps({"strCon": "BB_CONSTR", "strQuery": sql}).encode("utf-8")
    req = urllib.request.Request(QB_URL, data=body, headers={"Content-Type": "application/json; charset=UTF-8"})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        d = json.loads(resp.read().decode("utf-8")).get("d", "[]")
        return json.loads(d) if isinstance(d, str) else d

print(his_query("Use KMCH_Pharmacy; SELECT iStr_Type, COUNT(*) AS active_stores FROM Pharma_Store WHERE bActive=1 GROUP BY iStr_Type ORDER BY iStr_Type"))
```

```bash
curl -sS -X POST "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1" \
  -H "Content-Type: application/json; charset=UTF-8" \
  -d '{"strCon":"BB_CONSTR","strQuery":"Use KMCH_Pharmacy; SELECT COUNT(*) AS grns_total FROM GRN_Hdr WHERE bActive=1"}'
```

---

## 12. Recommended Website REST API & `.env.example`

| Website Endpoint | Backing Source |
| :--- | :--- |
| `GET /api/stores` | `KMCH_Pharmacy..Pharma_Store` (`175` active) |
| `GET /api/stores/valuation` | `Item_Batchwise_Stk` grouped by store |
| `GET /api/stores/stock/as-of?date=YYYY-MM-DD&storeId=` | `ASTIL_Stock..PH_Item_Batchwise_StkDailyBackup` |
| `GET /api/stores/po?from=&to=&storeId=` | `PO_Hdr` + `PO_Dtl` + `Supplier` |
| `GET /api/stores/grn?from=&to=&storeId=` | `GRN_Hdr` + `GRN_Temp_Hdr` + `PO_Hdr` + `GRN_Dtl` |
| `GET /api/stores/indents?from=&to=&fromStore=&toStore=` | `Stk_Request` + `Stk_Request_App` + `Stk_Transfer_Note` |
| `GET /api/stores/ledger?date=&storeId=` | `Stock_Ctrl_Register` |
| `GET /api/stores/usage?from=&to=&storeId=` | `StkDept_Usage` |
| `GET /api/stores/adjustments?from=&to=` | `Stk_Adj` |
| `GET /api/assets` | `ASTIL_Asset..Mast_Asset_Def` + `Asset_AMC` |

```env
EMR_BASE_URL=https://emr.mapims.edu.in/BB15SE
HIS_TIMEOUT_MS=60000
```

---

## 13. Security, Privacy & Read-Only Guardrails

- **Backend proxy only + RBAC:** Never expose `wsQueryBuilder.asmx` to browsers; restrict PO/GRN pricing, valuation, and supplier records to authorized procurement/store/finance roles.
- **Mask supplier financial fields:** Never expose `Supplier.cBankAcNo`, `cBankIFSC`, `cBankName`, or `Cpan` in standard UIs or exports.
- **Mask patient PHI:** On `PatMeds_Issue` and `StkDept_Usage`, restrict patient names/phone/address fields to authorized roles.
- **Read-only SQL guard & bounded queries:** Block all DML/DDL keywords; always pass date filters on multi-million-row tables (`PH_Item_Batchwise_StkDailyBackup` `14.67M`, `PH_Item_Stk_DetailDailyBackup` `9.41M`, `Stock_Ctrl_Register` `2.53M`, `Item_Stk_Detail_Log` `2.44M`, `Item_Stk_Trans_Log` `2.02M`).

---

## 14. Live Verification Snapshot (2026-12-30) & Troubleshooting

### Verified Point-in-Time Non-PHI Snapshot (~09:13 IST)

- **Stores (`KMCH_Pharmacy..Pharma_Store`):** `175` active (`iStr_Type=1`: `48` ward stores, `2`: `113` dept sub-stores, `3`: `7` main/pharmacy stores, `5`: `7` inventory/OT/CSSD/equipment stores).
- **30-Day Procurement & GRN:** `PO_Hdr`: `191` total (`108` active: `66` Central Drug Store = `22.95M`, `42` Inventory Store = `3.71M`) | `GRN_Temp_Hdr`: `550` | `GRN_Hdr`: `449` total (`448` active: `381` Central = `23.47M`, `63` Inventory = `6.44M`, `4` Instrumental Equipments = `0.40M`; **`448 / 448` = `100%` linked PO → Temp GRN → Final GRN**).
- **30-Day Movement:** `Stk_Request`: `543` | `Stk_Request_App`: `677` | `Stk_Transfer_Note`: `160` | `PatMeds_Issue`: `20,069` | `StkDept_Usage`: `82` | `Stk_Adj`: `16` | `Stk_Return`: `2`.
- **Linked Live DBs:** `ASTIL_Stock..PH_Item_Batchwise_StkDailyBackup` (`14.67M` rows, latest `2026-12-29`) | `ASTIL_Asset..Mast_Asset_Def` (`3,093` assets, `97` AMCs, latest `2026-12-29`).

### Common Gotchas & Fixes

| Symptom | Cause | Fix |
| :--- | :--- | :--- |
| `Kmch_Inventory` shows almost no GRNs/POs | Live stores run in `KMCH_Pharmacy` | Query `KMCH_Pharmacy` (`PO_Hdr`, `GRN_Temp_Hdr`, `GRN_Hdr`, `Stk_Transfer_Note`, `Item_Batchwise_Stk`) |
| `KMCH_CSSD` looks frozen in 2018 | Legacy DB unused | Use `KMCH_Pharmacy` stores `1005` (`CSSD STORE`), `1006` (`KIT STORE`), `2007` (`STERILIZATION STORE`) |
| `ASTIL_Stock..Stk_Item_Close` ends in 2018 | Old close table retired | Use `ASTIL_Stock..PH_Item_Batchwise_StkDailyBackup` (`dStk_dt`) |
| `Stk_Request_App.dCreate_dt` throws HTTP 500 | Wrong column name | Use `dStk_App_dt` |
| `Kmch_Inventory.Mast_Store.iStore_id` throws HTTP 500 | Wrong column name | Use `iStr_id` / `cStr_Name` |
| `bSentToAC = 0` on all recent GRNs | `ASTIL_Tally` / `ASTIL_Finance` unpopulated | Do not block GRN reporting on `bSentToAC = 1` |
