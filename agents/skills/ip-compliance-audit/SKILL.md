---
name: ip-compliance-audit
description: Run an IP, copyright, trademark and unfair-competition compliance audit of this codebase against a reference brand/product (the skill asks which one) or as a general contamination scan. Covers code and license-header contamination, copied schemas and expression syntax, branding, visual assets, and dependency licenses, and produces a structured audit report.
---

# IP & Compliance Audit

Use this skill when the user wants to check the repository for intellectual-property,
copyright, trademark, or unfair-competition risks relative to a reference product or
brand — or for a general scan with no specific reference. Frame the audit for German/EU
law: functional concepts, standard technical terms, short tokens and data formats are
not protected; direct copying of code, assets, schemas, or misleading branding is.

## Step 1 — Ask what to audit

Before scanning anything, ask the user with `ask_user_question` (one call, two questions):

1. **"Reference brand or product to audit against?"** with options:
   - `General scan` (recommended): no specific brand; look for generic contamination
     (foreign copyright headers, copied assets, license conflicts, suspicious dependencies).
   - `Named brand/product`: the user types the name into the free-text "Other" field;
     treat that text as `BRAND` in all searches below.
2. **"Scan root?"** — default `.` (repository root); accept any subdirectory.

Set `BRAND` to the typed name, or `""` for a general scan, and `ROOT` to the chosen root.

## Step 2 — Run the five audit areas

Run searches from `ROOT`, excluding `node_modules`, `.git`, `target`, `dist`, `docs/build`
and similar generated/vendored output unless the user says otherwise (note: generated API
clients from the repo's own proto files are the project's own output — only flag them if
their source proto/comments reference a foreign product). When `BRAND` is set, derive
patterns from it: case-insensitive brand name, `<brand>` org URLs / GitHub org, `(c)
<brand>` copyright lines, known brand hex colors. When empty, scan generically.

### 1. Copyright & code contamination
- All occurrences of `BRAND` (or, generally, foreign product names) in code, docs, UI
  strings, CLI commands, env vars, tests, package metadata — classify each.
- License contamination: `Copyright`, `SPDX-License-Identifier`, `(c) <brand>`, foreign
  license texts, source-available license names ("sustainable use", "fair-code", BUSL)
  in comments or manifests, `<brand>` URLs.
- Suspicious 1:1 translations: identical variable names inside complex algorithms or
  regexes, TypeScript-to-target-language line-by-line ports, verbatim help texts, node
  descriptions, tooltips, or error messages.

### 2. Schemas & expression syntax
- Workflow/node/config JSON schemas: large dumps that look copied vs. independent designs.
- Expression engines and templates: proprietary magic tokens (e.g. `$`-prefixed
  shorthand variables for current item / other nodes). Overlap of short functional tokens
  is LOW risk if the parser/evaluator is an independent implementation; flag copied
  evaluator logic or verbatim copied syntax documentation.

### 3. Trademark & branding
- Every `BRAND` occurrence: nominative/descriptive (importer, compatibility note,
  benchmark, docs) vs. infringing branding (product name, `<title>`, package `name`,
  logo, CLI command name, env-var prefix, marketing copy).
- Third-party trademarks in node names / icons / docs: must be purely descriptive
  compatibility indications, never used as the product's own brand.
- Check `index.html` `<title>`, root and package `package.json` names, favicon/logo.

### 4. Visual assets & UI similarity
- SVG/icon provenance: extracted brand logos vs. original drawings or a licensed icon
  set (check the icon build script's guarantees, e.g. shape whitelisting).
- Color palette: grep for the reference brand's known hex colors; compare CSS theme tokens.
- DOM/CSS structure: flag only if close enough that users could confuse the origin.

### 5. Dependencies
- Manifests (`Cargo.toml`, `package.json`, `go.mod`, `requirements.txt`, …) and lockfiles:
  any package under the reference brand's proprietary/source-available license, any
  `@<brand>/*` scoped packages, any AGPL/SSPL/GPL/copyleft or fair-code/SUSL/BUSL license.
- Check the repo's license gate (e.g. `deny.toml`, `scripts/check-licenses.*`) and that
  CI enforces it (`just licenses`, workflow files).

## Step 3 — Report

Produce a structured **Compliance Audit Report**:

1. **Executive Summary** — overall risk (Low / Medium / High) and clean-room assessment.
2. **Findings by category** — each finding with `Severity: [HIGH]/[MEDIUM]/[LOW]`,
   `Location:` exact file path and line numbers, `Issue:` what was found and why it is a
   legal/IP risk, `Remediation:` concrete refactor/rename/replace recommendation.
3. **Clean areas** — briefly confirm which audited areas show no signs of infringement.
4. Always close with the note that final legal clearance requires a specialized IP lawyer.
