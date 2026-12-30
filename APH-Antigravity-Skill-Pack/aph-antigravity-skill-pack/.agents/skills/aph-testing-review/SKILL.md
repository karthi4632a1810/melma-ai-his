---
name: aph-testing-review
description: Review code and create unit, integration, API, and end-to-end tests for reliable APH applications.
---
# APH Testing and Code Review

## Review process
1. Read the diff and relevant surrounding code.
2. Trace callers, data flow, permissions, persistence, and failure handling.
3. Prioritize correctness, security, data loss, compatibility, and operational risks.
4. Report actionable findings first, with file and line references where available.
5. Distinguish confirmed defects from questions or style suggestions.

## Test strategy
- Unit-test domain rules and pure functions.
- Integration-test database, queue, filesystem, and external-service boundaries.
- API-test validation, authentication, authorization, idempotency, and error contracts.
- E2E-test critical user journeys and responsive behavior.
- Include negative cases, boundary values, concurrency, retries, and duplicate requests.
- Use synthetic fixtures; never copy production patient data into tests.

## Completion gate
Run the project's formatter, linter, type checker, tests, and build as applicable. Report exact commands and results. If a check cannot run, state why. Never fabricate passing results.
