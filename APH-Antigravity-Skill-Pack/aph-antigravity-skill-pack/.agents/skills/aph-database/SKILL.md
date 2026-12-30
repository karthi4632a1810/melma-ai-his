---
name: aph-database
description: Design, query, migrate, and optimize PostgreSQL, MySQL, MongoDB, and SQL Server data layers safely.
---
# APH Database Engineering

## Before changes
- Inspect the actual schema, indexes, constraints, data volume assumptions, access patterns, and existing migration tooling.
- Never infer a column, relationship, or enum that has not been verified.
- Identify transaction boundaries and concurrent update risks.

## Design
- Use appropriate primary keys, foreign keys, unique constraints, check constraints, and indexes.
- Normalize transactional data by default; denormalize only for measured read requirements.
- Store timestamps consistently (UTC where appropriate) and document timezone handling.
- Use parameterized queries and least-privilege database accounts.
- Avoid SELECT * in performance-sensitive or stable application queries.

## Migrations
- Make migrations repeatable where the framework supports it and safe for existing production data.
- Prefer expand-migrate-contract for risky schema changes.
- Include backfill strategy, validation queries, expected locks/downtime, and rollback limitations.
- Never run destructive production SQL without explicit approval and a verified backup.

## Performance
- Use EXPLAIN/EXPLAIN ANALYZE where safe, inspect query plans, and measure before tuning.
- Check N+1 queries, missing indexes, unbounded scans, connection pool sizing, and long transactions.
- Use pagination with stable ordering for large result sets.
