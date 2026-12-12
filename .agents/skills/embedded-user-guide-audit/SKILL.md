---
name: embedded-user-guide-audit
description: Audit Wormation's embedded English User Guide in the Admin UI for missing articles, incomplete or stale task instructions, contextual Help links, and missing or outdated screenshots. Use when asked whether a page or feature has enough in-app help, what the User Guide is missing, or whether Help opens the right topic. For the Antora technical guide in ./docs, use technical-docs-audit.
---

# Embedded User Guide audit

Review the guide from the point of view of someone completing a task in the Admin UI. Change articles, links, or screenshots only if asked.

## Set the scope

- Read the repo's `AGENTS.md` and `admin-ui/src/help/README.md` for the In-app User Guide requirements and screenshot workflow. New features need coverage in the English guide; every new Admin UI page needs an article and contextual **Help** link. Refresh screenshots when the UI change makes them inaccurate.
- Use the current worktree by default. For changes, compare against the requested base (use `HEAD` for uncommitted changes); include relevant local and untracked files. Follow changed UI behavior to the page where the user first encounters it. For a full audit, inventory reachable Admin UI pages, including detail pages and settings children, and map them to articles, Help entry points, and user tasks. Exclude redirects from the page inventory and mark development-only pages.

## Check the user journey

1. **Find the article.** Compare `admin-ui/src/router.ts` (`meta.help`) and `admin-ui/src/lib/navigation.ts` (including generated settings routes) with the registry in `admin-ui/src/help/topics.ts`. Trace the page's actual Help entry point through `GuideLink.vue` and the guide contents through `GuideNavigation.vue`. Check that Help opens the intended article or section and that shared `/help/...` links use registered slugs and existing section IDs. Check signed-out, authenticated, and role-dependent paths as relevant. Distinguish page access, visibility in the guide contents, and access through a direct guide link.
2. **Follow the instructions.** Read the matching article in `admin-ui/src/help/articles/` alongside the view, components, and relevant e2e tests. Check whether a user can find the feature, complete the task with the visible controls and their role, and recognize the outcome. Verify exact labels, prerequisites, permissions, defaults, and recovery from common failures where they matter to the task. Include warnings about actual consequences, such as a draft test writing data. Skip implementation details that do not change what the reader does.
3. **Check the figures.** Resolve each figure's `file` against its served asset (`/help-screenshots/`, normally `admin-ui/public/help-screenshots/`; check Vite configuration if needed). Check that its alt text and caption describe the visible state, and that controls and labels still match the UI. Distinguish missing assets, confirmed mismatches, and images you could not verify visually. An article needs a screenshot when it materially helps explain the task.

Static inspection can establish many gaps. When the relevant stack is available and the result depends on runtime behavior, use the existing Playwright setup (`just test-e2e`) or verify in a local browser with appropriate fixture data. Record what you actually checked.

## Report findings

Return findings directly in the coding agent's final response. Create a report file only if requested. Order findings by effect on the user's task. For each, name the affected page, task, and role; cite the UI behavior or route and the article, section, link, or asset checked; and say what to add, correct, or refresh. Prefer updating the article users reach from that page. For a new page, propose an article and the contextual Help wiring. Separate verified gaps from items that still need a browser check, and state the scope and comparison base. If there are no material gaps, say what you checked.

If asked to make fixes, use the existing `GuideArticle` structure and route-to-topic wiring. Keep valid slugs and section IDs stable for shared links. Use the labels shown in the UI and follow the README's Playwright capture workflow for replacement screenshots.
