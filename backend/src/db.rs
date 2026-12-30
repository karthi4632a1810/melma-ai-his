use sha2::{Digest, Sha256};
use sqlx::{postgres::PgPoolOptions, PgPool};
use uuid::Uuid;

use crate::{auth::hash_password, config::AppConfig};

pub async fn connect_and_migrate(database_url: &str) -> Result<PgPool, sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(16)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(database_url)
        .await?;

    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

pub async fn bootstrap_defaults(pool: &PgPool, config: &AppConfig) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // 1. Ensure configured bootstrap admin user exists.
    //    By default, DO NOT overwrite an existing admin's password on restart so rotated passwords persist.
    //    Set BOOTSTRAP_RESET_ADMIN_PASSWORD=true temporarily only for explicit password recovery.
    let existing_admin: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM users WHERE username = $1 LIMIT 1",
    )
    .bind(&config.bootstrap_admin_username)
    .fetch_optional(pool)
    .await?;

    let admin_id: Uuid = match existing_admin {
        Some((id,)) if !config.bootstrap_reset_admin_password => {
            tracing::info!(username = %config.bootstrap_admin_username, "bootstrap admin user exists (password preserved)");
            id
        }
        Some((id,)) => {
            let pw_hash = hash_password(&config.bootstrap_admin_password)?;
            sqlx::query(
                r#"
                UPDATE users
                SET role = 'admin',
                    password_hash = $2,
                    can_view_sensitive_phi = TRUE,
                    is_active = TRUE,
                    updated_at = NOW()
                WHERE id = $1
                "#,
            )
            .bind(id)
            .bind(&pw_hash)
            .execute(pool)
            .await?;
            tracing::warn!(username = %config.bootstrap_admin_username, "bootstrap admin password explicitly reset via BOOTSTRAP_RESET_ADMIN_PASSWORD=true");
            id
        }
        None => {
            let pw_hash = hash_password(&config.bootstrap_admin_password)?;
            let (id,): (Uuid,) = sqlx::query_as(
                r#"
                INSERT INTO users (email, username, full_name, password_hash, role, can_view_sensitive_phi, is_active, department_name)
                VALUES ($1, $2, $3, $4, 'admin', TRUE, TRUE, 'IT / Hospital Administration')
                ON CONFLICT (username) DO NOTHING
                RETURNING id
                "#,
            )
            .bind(&config.bootstrap_admin_email)
            .bind(&config.bootstrap_admin_username)
            .bind(&config.bootstrap_admin_name)
            .bind(&pw_hash)
            .fetch_one(pool)
            .await?;
            tracing::info!(username = %config.bootstrap_admin_username, "created bootstrap admin user");
            id
        }
    };

    // 2. Seed initial staff general announcement channel.
    let existing_ch: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM conversations WHERE kind = 'announcement' LIMIT 1")
            .fetch_optional(pool)
            .await?;
    if existing_ch.is_none() {
        let (conv_id,): (Uuid,) = sqlx::query_as(
            r#"
            INSERT INTO conversations (title, kind, created_by)
            VALUES ('APH Hospital Broadcast', 'announcement', $1)
            RETURNING id
            "#,
        )
        .bind(admin_id)
        .fetch_one(pool)
        .await?;

        sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, member_role) VALUES ($1, $2, 'owner') ON CONFLICT DO NOTHING",
        )
        .bind(conv_id)
        .bind(admin_id)
        .execute(pool)
        .await?;

        sqlx::query(
            "INSERT INTO messages (conversation_id, sender_id, content, message_type) VALUES ($1, $2, $3, 'system')",
        )
        .bind(conv_id)
        .bind(admin_id)
        .bind("Welcome to Melma AI. Use Staff Chat for secure team messaging and AI Assistant for live read-only AOSTA HIS patient, OP, IP, lab, and discharge intelligence.")
        .execute(pool)
        .await?;
    }

    // 3. Ensure latest hospital assistant prompt version (v12 compact ASK Melma + HRMS) is active.
    let prompt_content = std::fs::read_to_string(&config.system_prompt_path)
        .unwrap_or_else(|_| include_str!("../prompts/hospital_assistant.md").to_string());
    let has_v12: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM ai_prompt_versions WHERE name = 'hospital_assistant' AND version >= 12 LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;

    if has_v12.is_none() {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(728391002)").execute(&mut *tx).await?;
        sqlx::query("UPDATE ai_prompt_versions SET is_active = FALSE WHERE name = 'hospital_assistant'")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            r#"
            INSERT INTO ai_prompt_versions (name, version, content, is_active, notes, created_by)
            VALUES ('hospital_assistant', 12, $1, TRUE, 'ASK Melma v12: compact HRMS+clinical prompt (~7k chars) to restore Groq failover and remove hardcoded row counts', $2)
            ON CONFLICT (name, version) DO UPDATE SET content = EXCLUDED.content, is_active = TRUE
            "#,
        )
        .bind(&prompt_content)
        .bind(admin_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }

    // 4. Seed baseline hospital knowledge rules (zero PHI!).
    let doc_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM ai_knowledge_documents")
        .fetch_one(pool)
        .await?;

    if doc_count.0 == 0 {
        let seed_docs: &[(&str, &str, &str, &[&str])] = &[
            (
                "ZPATIENT Classification Rule",
                "hospital_rule",
                "Patient type ID 62 (ZPATIENT) represents dummy, test, or camp records in kmch_billing..mast_concessionsource. Original patient types are 1 (General), 2 (Employee), 3 (Doctor), 4 (Corporate), 6 (Camp), 10 (Employee Relative), and 52 (LOYALTY PROGRAM). Always exclude ZPATIENT when reporting original hospital counts unless the user explicitly requests ZPATIENT or all patients.",
                &["zpatient", "classification", "op", "ip"],
            ),
            (
                "IP Census & Active Inpatient Rule",
                "ip_workflow",
                "Fo_Rpt_IPPatdetailsprint_QB with @Status='0' returns ONLY admissions during the requested date range, NOT all currently active inpatients. @Status='1' returns discharges during the date range. Use CensusRpt_KMCTC_new for authoritative counts and MIS_Occ_Census_FO + admissions - discharges for the active patient list. Invariant: ACTIVE = OPENING + ADMISSIONS - DISCHARGES.",
                &["ip", "census", "active", "admission", "discharge"],
            ),
            (
                "OP Outpatient Workflow & Identity",
                "op_workflow",
                "Primary OP patient-level source is Fo_Rpt_OPPatdetailsprint_QB. Fast dashboard aggregates come from OPStatisticsView. A single patient (one UHID / REG NO) can have multiple OP visits (NEW, REVIEW, Cross Consultation). Never treat separate visits as separate patients; correlate by UHID.",
                &["op", "uhid", "visits"],
            ),
            (
                "Laboratory Orders, Deduplication & Flagging",
                "lab_reference",
                "LabTestResultHistoryQB in KMCH_Lab returns one row per analyte/parameter, not one row per order. Split OP vs IP using IP/OP/OT ('OP' vs 'IP <IP_NO>'). Deduplicate order summaries by (clean patient name, ordering doctor, order_id). Extract Orderid from REQ NO using /Orderid=(\\d+)/i; if null, show actual specimen status (e.g., SPECIMEN YET TO BE COLLECTED). For numeric thresholds like 'creatinine > 3', filter actual numeric values strictly while preserving original units and reference ranges. Flagging: min-max (< min = Low, > max = High), > limit (<= limit = Low), < limit / up to limit (> limit = High).",
                &["lab", "orderid", "creatinine", "flagging"],
            ),
            (
                "Discharge Summary Integration",
                "his_schema",
                "Primary table Mast_Dis_Summary (linked to Mast_IP_Admission by iIP_id) holds cFinal_Diag, cMajor_Proce, cMeds, dDisChrg_dt, bSign, and HTML cSummary. Stored procedure Ward_GetSummaryinfo supports @opt=1 (complete HTML) and @opt=2 (diagnosis & major procedure). Never trust cSumPdf as populated. Always sanitize cSummary HTML before rendering.",
                &["discharge", "summary", "html"],
            ),
            (
                "ASK Melma Conversation & Tool Training Playbook",
                "example_qa",
                "Q: 'today ip discharge patient' or 'who that discharged patient' -> Call discharge_report (default original, today IST) and directly report the patient name, UHID, IP NO, department, ward, doctor, admission & discharge date/time, and diagnosis. Never ask the user for an ID when they asked about a date. Q: 'glucose under 3mg' -> Call search_lab_results({test: 'glucose', max: 3}). Note hospital blood glucose is in mg/dl (reference 60-140 mg/dl). If 0 rows match < 3 mg/dl, report 0 matched accurately and offer to check < 70 mg/dl. Q: 'creatinine above 3' -> Call search_lab_results({test: 'serum creatinine', min: 3}). Q: 'hi' or 'vanakkam' -> Introduce yourself as Melma for Adhiparasakthi Hospitals in the user's language. Never mention internal tool names.",
                &["training", "melma", "discharge", "glucose", "creatinine", "qa"],
            ),
        ];

        for (title, category, content, tags) in seed_docs {
            let mut hasher = Sha256::new();
            hasher.update(content.as_bytes());
            let checksum = hex::encode(hasher.finalize());
            let tag_vec: Vec<String> = tags.iter().map(|s| (*s).to_string()).collect();

            let (doc_id,): (Uuid,) = sqlx::query_as(
                r#"
                INSERT INTO ai_knowledge_documents
                  (title, category, source_type, content, version, is_enabled, checksum_sha256, tags, created_by, updated_by)
                VALUES ($1, $2, 'manual', $3, 1, TRUE, $4, $5, $6, $6)
                RETURNING id
                "#,
            )
            .bind(title)
            .bind(category)
            .bind(content)
            .bind(&checksum)
            .bind(&tag_vec)
            .bind(admin_id)
            .fetch_one(pool)
            .await?;

            let token_est = (content.len() / 4).max(1) as i32;
            sqlx::query(
                "INSERT INTO ai_knowledge_chunks (document_id, chunk_index, content, token_estimate) VALUES ($1, 0, $2, $3)",
            )
            .bind(doc_id)
            .bind(content)
            .bind(token_est)
            .execute(pool)
            .await?;
        }
    }

    // 4b. Train Melma with the full IP/OP flow and Ward/Lab/OT/Radiology/Diet guides.
    //     Upserts by title and re-chunks only when guide content changes (zero PHI).
    let guide_docs: &[(&str, &str, &str, &str, &[&str])] = &[
        (
            "Hospital Overall Analytics Guide",
            "his_schema",
            "HOSPITAL_OVERALL_ANALYTICS_AI_GUIDE.md",
            include_str!("../knowledge/HOSPITAL_OVERALL_ANALYTICS_AI_GUIDE.md"),
            &["hospital analytics", "overall", "top patients", "kpi", "peak", "rank", "who visited the most", "most inpatients", "dashboard", "complex questions", "cross-module"],
        ),
        (
            "IP & OP Patient Full Flow Guide (KMCH_EMR Excluded)",
            "ip_workflow",
            "IP_OP_PATIENT_FULL_FLOW.md",
            include_str!("../knowledge/IP_OP_PATIENT_FULL_FLOW.md"),
            &["ip", "op", "patient flow", "join keys", "bb15se", "kmch_frontoffice", "kmch_lab", "kmch_ot", "kmch_pharmacy", "kmch_billing"],
        ),
        (
            "Ward, Lab, OT, Radiology & Diet Full Data Guide",
            "his_schema",
            "WARD_LAB_OT_RADIOLOGY_DIET_FULL_DATA_GUIDE.md",
            include_str!("../knowledge/WARD_LAB_OT_RADIOLOGY_DIET_FULL_DATA_GUIDE.md"),
            &["ward", "bed", "census", "lab", "ot", "surgery", "radiology", "pacs", "diet", "bb15se"],
        ),
        (
            "ASK Melma Training Playbook",
            "assistant_behaviour",
            "ASK_MELMA_TRAINING_PLAYBOOK.md",
            include_str!("../knowledge/ASK_MELMA_TRAINING_PLAYBOOK.md"),
            &["training", "melma", "question bank", "behaviour", "follow-up", "safety", "context"],
        ),
        (
            "ASK Melma Advanced Conversation Playbook",
            "assistant_behaviour",
            "ASK_MELMA_ADVANCED_CONVERSATION_PLAYBOOK.md",
            include_str!("../knowledge/ASK_MELMA_ADVANCED_CONVERSATION_PLAYBOOK.md"),
            &["training", "melma", "advanced conversation", "percentage", "comparison", "charts", "exports", "conversation history", "diagnosis history", "context"],
        ),
        (
            "Stores, Inventory, GRN & Pharmacy Full Data Guide",
            "his_schema",
            "STORES_INVENTORY_GRN_PHARMACY_FULL_GUIDE.md",
            include_str!("../knowledge/STORES_INVENTORY_GRN_PHARMACY_FULL_GUIDE.md"),
            &["stores", "inventory", "grn", "pharmacy", "purchase order", "po", "item_batchwise_stk", "stock_ctrl_register", "indent", "stk_request", "transfer note", "stk_transfer_note", "department usage", "stk_dept_usage", "stock adjustment", "stk_adj", "expiry", "reorder", "astil_stock", "kmch_pharmacy", "kmch_inventory", "patient dispensing", "patmeds_issue", "complex questions", "store flow"],
        ),
        (
            "HRMS, Employee & User Admin Playbook",
            "assistant_behaviour",
            "HRMS_USERS_ACCESS_PLAYBOOK.md",
            include_str!("../knowledge/HRMS_USERS_ACCESS_PLAYBOOK.md"),
            &["hrms", "employee", "user admin", "user account", "login", "session", "ip address", "role", "leave", "duty roster", "shift", "designation", "branch", "training", "melma", "complex questions"],
        ),
        (
            "Hospital Overall Analytics Guide",
            "his_schema",
            "HOSPITAL_OVERALL_ANALYTICS_AI_GUIDE.md",
            include_str!("../knowledge/HOSPITAL_OVERALL_ANALYTICS_AI_GUIDE.md"),
            &["hospital analytics", "overall", "top patients", "kpi", "peak", "rank", "who visited the most", "most inpatients", "dashboard", "complex questions", "cross-module"],
        ),
    ];

    for (title, category, filename, content, tags) in guide_docs {
        let checksum = crate::ai::knowledge::sha256_checksum(content);
        let tag_vec: Vec<String> = tags.iter().map(|s| (*s).to_string()).collect();

        let existing: Option<(Uuid, Option<String>)> = sqlx::query_as(
            "SELECT id, checksum_sha256 FROM ai_knowledge_documents WHERE title = $1 ORDER BY updated_at DESC LIMIT 1",
        )
        .bind(*title)
        .fetch_optional(pool)
        .await?;

        match existing {
            Some((doc_id, Some(old))) if old == checksum => {
                let chunk_count: (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM ai_knowledge_chunks WHERE document_id = $1",
                )
                .bind(doc_id)
                .fetch_one(pool)
                .await?;
                if chunk_count.0 == 0 {
                    crate::ai::knowledge::reindex_document_chunks(pool, doc_id, content).await?;
                }
            }
            Some((doc_id, _)) => {
                let mut tx = pool.begin().await?;
                sqlx::query(
                    r#"
                    UPDATE ai_knowledge_documents
                    SET category = $2,
                        source_type = 'markdown',
                        filename = $3,
                        content = $4,
                        checksum_sha256 = $5,
                        tags = $6,
                        is_enabled = TRUE,
                        version = version + 1,
                        updated_by = $7,
                        updated_at = NOW()
                    WHERE id = $1
                    "#,
                )
                .bind(doc_id)
                .bind(*category)
                .bind(*filename)
                .bind(*content)
                .bind(&checksum)
                .bind(&tag_vec)
                .bind(admin_id)
                .execute(&mut *tx)
                .await?;
                crate::ai::knowledge::reindex_document_chunks_tx(&mut tx, doc_id, content).await?;
                tx.commit().await?;
                tracing::info!(title = %title, "updated hospital knowledge guide and reindexed chunks");
            }
            None => {
                let mut tx = pool.begin().await?;
                let (doc_id,): (Uuid,) = sqlx::query_as(
                    r#"
                    INSERT INTO ai_knowledge_documents
                      (title, category, source_type, filename, content, version, is_enabled, checksum_sha256, tags, created_by, updated_by)
                    VALUES ($1, $2, 'markdown', $3, $4, 1, TRUE, $5, $6, $7, $7)
                    RETURNING id
                    "#,
                )
                .bind(*title)
                .bind(*category)
                .bind(*filename)
                .bind(*content)
                .bind(&checksum)
                .bind(&tag_vec)
                .bind(admin_id)
                .fetch_one(&mut *tx)
                .await?;
                crate::ai::knowledge::reindex_document_chunks_tx(&mut tx, doc_id, content).await?;
                tx.commit().await?;
                tracing::info!(title = %title, "seeded hospital knowledge guide and indexed chunks");
            }
        }
    }

    // 5. Sync central tool registry into PostgreSQL (preserves admin enabled/role overrides).
    crate::ai::registry::sync_registry_to_db(pool).await;

    Ok(())
}

pub fn extract_client_meta(headers: &axum::http::HeaderMap) -> (Option<String>, Option<String>) {
    let ip = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .or_else(|| {
            headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.split(',').next())
        })
        .map(|s| s.trim().chars().take(64).collect::<String>())
        .filter(|s| !s.is_empty());

    let ua = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().chars().take(240).collect::<String>())
        .filter(|s| !s.is_empty());

    (ip, ua)
}

#[allow(clippy::too_many_arguments)]
pub async fn write_audit_log_ctx(
    pool: &PgPool,
    actor_user_id: Option<Uuid>,
    actor_role: Option<&str>,
    action: &str,
    resource_type: &str,
    resource_id: Option<&str>,
    patient_ref: Option<&str>,
    phi_accessed: bool,
    outcome: &str,
    details: serde_json::Value,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) {
    let res = sqlx::query(
        r#"
        INSERT INTO audit_logs
          (request_id, actor_user_id, actor_role, action, resource_type, resource_id, patient_ref, phi_accessed, ip_address, user_agent, outcome, details)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(actor_user_id)
    .bind(actor_role)
    .bind(action)
    .bind(resource_type)
    .bind(resource_id)
    .bind(patient_ref)
    .bind(phi_accessed)
    .bind(ip_address)
    .bind(user_agent)
    .bind(outcome)
    .bind(details)
    .execute(pool)
    .await;

    if let Err(err) = res {
        tracing::warn!(error = %err, action, "failed to write audit log");
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn write_audit_log(
    pool: &PgPool,
    actor_user_id: Option<Uuid>,
    actor_role: Option<&str>,
    action: &str,
    resource_type: &str,
    resource_id: Option<&str>,
    patient_ref: Option<&str>,
    phi_accessed: bool,
    outcome: &str,
    details: serde_json::Value,
) {
    write_audit_log_ctx(
        pool,
        actor_user_id,
        actor_role,
        action,
        resource_type,
        resource_id,
        patient_ref,
        phi_accessed,
        outcome,
        details,
        None,
        None,
    )
    .await;
}

/// Hourly background retention reaper enforcing data minimization:
/// - Purges expired `ai_conversations` past `retention_expires_at` (messages/tool calls cascade).
/// - Purges temporary `export_files` older than 7 days (both object storage and DB row).
pub fn spawn_retention_reaper(pool: PgPool, storage: crate::storage::StorageClient) {
    tokio::spawn(async move {
        // Delay first sweep slightly so startup remains responsive.
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            match sqlx::query(
                "DELETE FROM ai_conversations WHERE retention_expires_at IS NOT NULL AND retention_expires_at < NOW()",
            )
            .execute(&pool)
            .await
            {
                Ok(res) if res.rows_affected() > 0 => {
                    tracing::info!(deleted_conversations = res.rows_affected(), "retention reaper purged expired AI conversations");
                }
                Err(e) => tracing::warn!(error = %e, "retention reaper failed deleting expired AI conversations"),
                _ => {}
            }

            match sqlx::query_as::<_, (Uuid, Option<String>)>(
                "SELECT id, object_key FROM export_files WHERE created_at < NOW() - INTERVAL '7 days' LIMIT 500",
            )
            .fetch_all(&pool)
            .await
            {
                Ok(expired) if !expired.is_empty() => {
                    let count = expired.len();
                    for (eid, okey) in expired {
                        if let Some(k) = okey {
                            storage.delete_object(&k).await;
                        }
                        let _ = sqlx::query("DELETE FROM export_files WHERE id = $1").bind(eid).execute(&pool).await;
                    }
                    tracing::info!(deleted_exports = count, "retention reaper purged expired export files");
                }
                Err(e) => tracing::warn!(error = %e, "retention reaper failed querying expired export files"),
                _ => {}
            }
        }
    });
}
