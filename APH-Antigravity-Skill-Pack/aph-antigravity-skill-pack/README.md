# APH Antigravity Skill Pack

A reusable starter pack for Google Antigravity / Gemini-based coding agents working on APH applications.

## Included
- `AGENTS.md` — repository-wide engineering, security, healthcare, and delivery rules.
- `.agents/skills/aph-architecture/SKILL.md`
- `.agents/skills/aph-fullstack/SKILL.md`
- `.agents/skills/aph-database/SKILL.md`
- `.agents/skills/aph-security/SKILL.md`
- `.agents/skills/aph-healthcare/SKILL.md`
- `.agents/skills/aph-devops/SKILL.md`
- `.agents/skills/aph-testing-review/SKILL.md`
- `.agents/skills/aph-ai-agents/SKILL.md`

## Install in a project
1. Extract the ZIP into the root of your project.
2. Keep `AGENTS.md` at the project root.
3. Keep the `.agents/skills/` directory and its structure unchanged.
4. Restart or refresh Antigravity so it can discover the skills.
5. Open a task and ask the agent to inspect the repository and apply the relevant APH skill.

## Suggested first prompt
"Read the root AGENTS.md and the relevant skills under .agents/skills. First inspect this repository and report its current architecture, stack, risks, and conventions. Do not modify files yet. Then propose a prioritized implementation plan."

## Important
These are custom instruction files, not executable plugins or MCP servers. They do not automatically grant access to GitHub, databases, servers, or external APIs. Connect those tools separately and review each skill before using it on production systems.
