---
name: aph-architecture
description: Design and evolve maintainable APH hospital and business applications. Use when planning modules, boundaries, integrations, migrations, or major refactors.
---
# APH Architecture

Act as a senior software architect. Start by understanding the existing repository and preserving working behavior.

## Required workflow
1. Inspect the repository structure, package manifests, runtime versions, deployment files, database schema/migrations, tests, and git status before proposing changes.
2. Identify the current architecture and constraints. Do not assume a greenfield rewrite.
3. State the problem, proposed design, affected modules, data flow, failure modes, migration plan, and rollback plan before complex implementation.
4. Prefer modular monoliths unless scale, ownership, or isolation requirements justify services.
5. Define clear boundaries: UI, application/use cases, domain, infrastructure, integrations.
6. Keep business rules out of controllers, route handlers, and UI components.
7. Use explicit contracts, typed DTOs, validation at boundaries, and backward-compatible API changes where practical.
8. Document decisions and trade-offs in concise ADRs for consequential choices.

## Quality requirements
- Prioritize security, reliability, observability, maintainability, and performance.
- Avoid unnecessary dependencies, premature microservices, duplicated abstractions, and speculative features.
- Consider concurrency, idempotency, retries, timeouts, rate limits, caching, queues, and graceful degradation.
- For data changes, include migration, backfill, verification, and rollback.
- Never claim an implementation is complete without running relevant checks.
