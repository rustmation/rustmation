# Changelog

All notable changes to Rustmation will be documented in this file.

The format is based on [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.5.0] - 2026-12-10

### Added

- View registered workers, their versions, and last heartbeats in Admin settings, with a warning for mixed online builds.
- Let opted-in flows run two independent nodes at a time on workers with spare parallel node slots.
- Browse or query executions across the active tenant with filters, recent run statistics, and the trigger node from each run's snapshot.
- Run up to a node or execute just that step from its canvas context menu.
- Read RSS, Atom, and JSON Feed entries as individual items from inside an existing flow with **RSS Feed Read**.
- Add a sticky note directly from the flow canvas context menu.
- Parse JSON, YAML, XML, HTML, and CSS text into structured data with five built-in Data nodes.
- Watch **Log** nodes in the flow editor's **Debug** panel and jump from each entry to its output.
- Show or hide sample values in **Input fields** to choose the right field when mapping a node parameter.

### Changed

- Show input fields beside the node editor so you can drag them into parameters while scrolling the form independently.
- Hide node coordinate changes in the flow publish review.
- Show execution errors above the flow canvas, highlight failed nodes, and jump straight to the node's error details.
- Group the documentation sidebar into collapsible sections.

### Fixed

- Let HTTP and OAuth credential tests target a protected endpoint and report its HTTP status on failure.
- Keep authorization-code tokens usable until expiry when the provider issues no refresh token.
- Accept a bare Ollama server URL by using its `/v1` API, and show immutable credential fields as read-only when editing.
- Connect to SFTP servers that use RSA host keys with SHA-2 signatures.
- Fetch the latest RSS or Atom entry when testing an RSS Feed trigger without sample input.
- Keep the starter node at normal size when opening a new flow by capping fit-to-view at 100% zoom.

### Removed

- **Breaking:** Remove the experimental third-party workflow importer from the Admin UI, CLI, gRPC API, and MCP. Existing flows are unaffected; callers of the removed import commands or methods must update their integrations.

## [0.4.0] - 2026-12-10

### Added

- Upload, resize, or reset the instance logo in Platform appearance. It appears in the header, on sign-in, and on invitation pages across all tenants.
- Disable individual workflow steps and pass their input through to downstream steps.
- Pan across the flow canvas and resize the editor's side and run-data panels.
- Verify and trust an SFTP server's SSH host key during a credential connection test.

### Fixed

- Load the bundled JavaScript Code node when its Rust WASI standard library imports `exit-with-code`.
- Wait for the API to become ready before starting the worker and UI with `just dev`.

## [0.3.0] - 2026-12-10

### Added

- List or create installation tenants and switch between your memberships from Admin settings.
- View deployment environment variables in Admin settings, with configured values from the serving replica and secrets masked.

### Changed

- Store tenant workflow data and execution details in PostgreSQL schemas named after each tenant's slug.
  Existing installations should back up PostgreSQL and stop API and worker replicas before upgrading.

## [0.2.0] - 2026-12-10

### Added

- Insert a node into an existing connection or remove the connection directly from the flow canvas.
- Choose light and dark color schemes in the Admin UI. Installation administrators can set defaults for both modes.
- Open Admin settings from the account menu to manage tenant and installation settings in a dedicated sidebar.

### Changed

- Manage environment variables and Git sync in Admin settings. Editors can still look up variables and import or export flow bundles in Environments.

## [0.1.0] - 2026-12-10

Initial release.

### Added

- Self-hosted workflow automation with a visual editor and Rust workers backed by a durable PostgreSQL queue. Run workflows manually, on a schedule, through webhooks, or from MQTT, Kafka, IMAP, RSS, and file events.
- Debug workflows with live run status, paged node inputs and outputs, partial runs, single-step execution, and pinned test data. Reuse workflows as subflows and configure retries, timeouts, and error flows.
- Publish workflow versions independently of drafts, review version diffs, and restore earlier versions as drafts. Move workflows between environments with bundles or sync them through Git.
- Connect HTTP APIs, databases, storage, email, messaging, and other services with built-in nodes and encrypted credentials. Extend the node catalog with sandboxed WebAssembly plugins or run JavaScript in the sandboxed Code node.
- Use the flow assistant to propose draft edits and add AI nodes for chat, extraction, classification, embeddings, vector search, and tool-using agents. AI providers include Anthropic, OpenAI-compatible endpoints, Ollama, Opper AI, and OpenRouter.
- Discover, build, run, and inspect workflows from MCP clients using scoped API tokens or OAuth authorization.
- Manage tenant access with roles, invitations, audit logs, and local or OpenID Connect sign-in.
- Deploy with Docker Compose or Helm, scale API replicas and workers independently, and monitor the installation with Prometheus metrics and OpenTelemetry traces.

[Unreleased]: https://github.com/rustmation/rustmation/compare/v0.5.0...main
[0.5.0]: https://github.com/rustmation/rustmation/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/rustmation/rustmation/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/rustmation/rustmation/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/rustmation/rustmation/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/rustmation/rustmation/tree/v0.1.0
