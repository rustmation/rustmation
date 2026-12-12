---
name: technical-docs-audit
description: Audit Wormation's Antora technical guide in ./docs for missing topics, incomplete technical details, and hard-to-find coverage for developers and administrators. Use when asked what the docs are missing, whether a feature or branch change is adequately documented, or whether the guide covers an integration or operational task. In-app User Guide coverage is a separate review.
---

# Technical documentation audit

Review the guide in `docs/` against the Wormation behavior in the version being audited. Edit the guide only if asked.

## Set the scope

- Read the repo's `AGENTS.md`, `docs/antora.yml`, and the applicable navigation and pages under `docs/modules/`. Use the current worktree by default, including relevant local edits. If the user names a release, use that release's code and docs together.
- For a topic, follow its implementation and nearby documentation. For a change, inspect the requested diff or range and local changes in scope, including relevant untracked files. Use the diff to find changed behavior, then check the resulting worktree for coverage. State the base or range you used.
- For a guide-wide review, inventory implemented capabilities and supported operational tasks, then map them to pages or sections. Call out areas you did not check. Treat roadmap items as context; verify that a capability exists before calling its docs missing.

## Compare what readers need with what the guide covers

Use the areas below as applicable. Start with entry points and supported interfaces, then follow the implementation or tests when defaults, permissions, limits, and failure behavior need confirmation.

| Area | Evidence to compare with the guide |
| --- | --- |
| Development and architecture | `justfile`, build and CI config, crate entry points, and plugin SDK: local setup, component boundaries, data flow, build/test workflow, and extension contracts. |
| APIs and integrations | `proto/`, server and MCP routes, trigger definitions, node descriptors, credential types, and examples: prerequisites, authentication and permissions, request/response behavior, limits, and a working example where needed. |
| Deployment and configuration | `.env.example`, runtime config, CLI flags, and `docker/`: production topology, required settings, defaults and units, which process reads each setting, restart requirements, and security-sensitive settings. |
| Operations and maintenance | Health and metrics endpoints, logging and tracing, queue and worker behavior, migrations, backup and recovery tooling, and tests: monitoring, failure diagnosis, safe upgrades, recovery, and verification. |

Search the guide by concept, exact identifiers, and synonyms. Read the matching sections and follow cross-references; a topic can be covered in several places. Check whether a reader can reach the relevant section from navigation or a related page. Use the Antora component and module layout when checking xrefs, including anchors where relevant. `just docs` can corroborate structural issues if dependencies are available; a successful build does not verify topic coverage.

Flag a gap when missing, stale, or hard-to-find information would impede a developer or administrator. Look for an absent topic, an incomplete procedure, a missing contract detail, contradictory instructions, or documentation readers cannot find. Focus on the reader's task and its consequences. A private implementation detail or an editor workflow walkthrough is not a gap by itself.

## Report findings

Return findings directly in the coding agent's final response. Create a report file only if requested. Lead with the most consequential findings, then state the scope and any limits of the review. For each finding, include:

- **Impact:** which reader is affected and what they cannot do reliably. Prioritize security, data loss, and blocked setup or recovery over convenience.
- **Evidence:** cite the source path and line or symbol that establishes the behavior, and the guide page and section checked. For missing coverage, name the closest pages or search terms checked.
- **Proposed coverage:** say what to add and where. Prefer extending or linking an existing section; propose a new page when it serves a distinct technical task, with a navigation entry or relevant cross-reference.

Distinguish confirmed gaps from items that require verification. If you find no material gaps, say so and name what you checked.
