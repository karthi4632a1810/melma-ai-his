---
name: aph-healthcare
description: Design hospital HIS workflows and integrations while protecting patient safety, privacy, auditability, and clinical data integrity.
---
# APH Healthcare Systems

Healthcare workflows are safety-sensitive. Do not invent clinical rules, terminology, codes, or regulatory obligations. Flag items requiring clinical, legal, or compliance validation.

## Core principles
- Preserve patient identity integrity and prevent accidental cross-patient access.
- Use explicit patient identifiers and verify patient context in every workflow.
- Separate clinical records, operational records, billing, and reporting concerns while preserving traceability.
- Record who did what, to which record, when, and the reason where appropriate.
- Make corrections traceable; avoid silently overwriting signed or finalized clinical records.
- Apply least-privilege access and purpose-based access to sensitive data.
- Minimize patient data in logs, analytics, test fixtures, and AI prompts.

## Workflow design
For each workflow, document actors, preconditions, state transitions, permissions, validation, exceptions, audit events, and downstream effects.
Use explicit state machines for orders, specimens, reports, appointments, admissions, discharges, and billing when complexity warrants it.
Prevent duplicate submissions with idempotency keys and unique constraints.
Design downtime and reconciliation procedures for critical workflows.

## Interoperability
- Treat HL7 v2, FHIR, DICOM, and vendor-specific interfaces as separate contracts.
- Validate message versions, required fields, identifiers, code systems, and acknowledgements.
- Handle retries, duplicate messages, out-of-order events, and dead-letter queues.
- Never assume a device or vendor supports a feature without checking its documentation.

## AI in healthcare
- Treat model output as untrusted suggestions, not authoritative clinical decisions.
- Require human review for clinical actions and clearly show source data and uncertainty.
- Do not allow an AI agent to prescribe, diagnose, alter finalized records, or execute high-impact actions without appropriate authorization and human confirmation.
- Minimize prompt data and prevent prompt injection from documents, notes, and external content.
