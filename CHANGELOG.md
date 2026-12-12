# Changelog

All notable changes to Wormation will be documented in this file.

The format is based on [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.8.0] - 2026-12-12

### Added

- Build nested AND/OR filters in the table grid and saved views, in If, Filter, and Switch, and in Select Rows on PostgreSQL, MariaDB, and MySQL. SQL filters run in the database before pagination.
- List, create, and delete saved internal table views through MCP.
- Publish version-tagged server, worker, and Admin UI Docker images to GitHub Container Registry.
- Run a production Docker Compose stack using the published container images and a persistent PostgreSQL volume.

### Changed

- The Flows list displays tags in a dedicated column and keeps each flow on one line. Open the **+** count to see extra tags.

## [0.7.0] - 2026-12-12

### Added

- Run operator-approved SSH commands using tenant-bound credentials and pinned host keys. Interrupted commands are never replayed automatically.
- Read and write run-scoped JSON files and round-trip arbitrary file bytes as Base64.
- Combine items across up to four Merge inputs by position or matching fields, with linked-item ancestry for every contributing row.
- Manage typed, linked tenant data in **Tables** and read or change it in workflows with **Internal Table**. The gRPC and MCP APIs support the same catalog, revision checks, filtering and paging.
- Save a table’s filters as a named, bookmarkable view shared with the tenant.
- Build nested **All (AND)** and **Any (OR)** filters in **Internal Table → List rows**, including **Starts with** and **Ends with** for text. The MCP row-list tool also accepts grouped filters.
- Archive and restore standalone workflows without losing version or execution history. Admins can preview dependencies and permanently purge selected archived flows.
- Export selected flow drafts together from the Flows page. Bundle downloads use `.bundle.json`.
- Open the English User Guide from **Help** on any Admin UI page. The matching article opens over your current work, with screenshots for key tasks and a shareable link.
- Browse **Credentials** in folders by type or as a flat list, open the flows that reference each credential, filter for credentials with no flow references, and see whether secret values are stored in Wormation, externally, or both.
- Choose **Wormatia** for light and dark mode in the Admin UI, with colors from the VfR Wormatia 08 Worms website.

### Changed

- Flow names have a workflow icon in the Admin UI lists, making them easier to spot among folders.
- Open **Flow health** from the **Flows** list to inspect or export published flows. Existing **Published fleet** links still work.
- Admin UI error popups stay open until dismissed. **Copy error** includes the full message and available details, such as a gRPC status or the failed execution’s run and node.
- **Breaking:** `DeleteFlow` now archives the flow. Permanent deletion requires `flows:purge` and a selection from the archive preview.
- Edit existing table rows directly in the grid. New columns default to **Short text** (`varchar`, 255 characters), and the column picker uses plain-language type names.
- Choose column types in groups with icons and example values in the **Add column** dialog.
- Work in a spreadsheet-style table with a fixed header, arrow-key selection, Tab-to-save editing, and a column **+** in the header. Add rows in place and keep them at the end of the table after saving.
- **Breaking:** **Internal Table** emits flat row items with `id`, `revision`, and column keys at the top level. Update downstream expressions from `$json.values.<key>` to `$json.<key>`. Restart paging from the first page if you have a cursor from before the upgrade.
- Use `.wormation-plugin` for new WASM plugin bundles. The Admin UI and `plugin test` still accept existing `.rmplugin` bundles.

### Fixed

- **Import JSON** on the Flows page accepts flow bundles without variables, including the node smoke test examples.

## [0.6.0] - 2026-12-12

### Added

- Browse and create tenant environments, manage their non-secret variables, and select existing environments in flow settings, bundles, Git sync, and packages.
- Free an occupied local development port with `just dev-free-port <port>`. `just dev` reports API and Admin UI port conflicts before startup when `lsof` is available.
- Publish, import, and export versioned flow packages in **Library**. Organize their flows and folders by dragging them as in **Flows**, and call a named entry on an exact release from other flows.
- Publish package drafts as automatically numbered releases (`v1`, `v2`, …) and open the editable draft from an installed release.
- Add and edit package entry points in a guided form with reachable result nodes and typed output fields.
- Test a saved package member directly from its Sub-flow trigger, including private members with no entry point.
- Load upstream input and test individual nodes on an unsaved package member canvas.
- Pick required environment variables from existing names when editing a package draft.
- Bring recorded execution data into the flow editor to retest a node or rerun a draft with a node's retained output.
- Set node breakpoints for interactive debug runs. Inspect a paused node's input, then continue or cancel without affecting automatic executions.
- Select a recorded execution for debugging directly from history. **Execute** uses the selected execution’s trigger data and honors editor breakpoints.
- See which connections carry data: a short pulse shows direction during execution, and the routed connections stay highlighted afterward.
- Delete unused deprecated Library releases. Library explains which saved caller, dependent release, or execution history still uses a release.
- Define Sub-flow input fields with a name, type, and required checkbox. Open **Edit JSON schema** when you need the underlying contract.
- Widen the **Input** pane from the panel's outer left edge without narrowing **Parameters**. Input opens on color-coded **Fields**, followed by **JSON** and **Table**.
- Use typed expressions for runtime node parameters, including numbers, booleans, dropdowns, arrays, and objects. Switching back to **Plain** restores the last fixed value.
- Use `mapBy`, `filterBy`, and `findBy` to transform or select array elements with bounded expressions.
- Generate seeded sample records or fill fields on existing items with the **Faker** node. Choose from 34 generators for contacts, addresses, products, prices, timestamps, and more.
- Generate plain-text or Markdown placeholder paragraphs with the **Lorem Ipsum** node.
- Read CSV files as items and export items as CSV binary objects for S3 or SFTP.
- Inspect execution timings in the editor or over MCP; opt in to detailed node phases and waits with `WORMATION_EDITOR_TRACE_DETAIL=true`.
- Ask the Flow assistant to explain execution timings and follow its references back to the trace.
- Resolve credential fields at runtime from Vault, OpenBao KV v2, or AWS Secrets Manager.
- Cancel active runs and retry failed executions from MCP with a scoped token.
- Show the latest outcome and schedule for published event triggers in the editor and over MCP.
- Organize workflows into nested folders or switch to a flat list. Expand draft or published sub-flow calls and edit tags from the flow list.
- Open a sub-flow from its **Execute Flow** node and use the editor breadcrumbs to return to a caller or the Flows list.
- Open the menu beside a folder breadcrumb to jump directly to another flow in that folder.
- Open a flow’s folder or any parent folder directly from its editor breadcrumbs.
- Drag flows and folders between folders. Find management actions in each row's **…** menu in the flow list.
- Delete a standalone flow directly from **Flow settings**.
- Select multiple flows in **Folders** or **Flat list** and move them together to a folder or to **Unfiled**.
- Remember each user's flow list filters per tenant. Save named views for frequently used combinations and confirm before overwriting one.
- Browse credentials grouped by type or as a flat list, and filter by name, type, or encryption key status.
- Find potentially unused workflows with execution activity filters that stay accurate after run history is pruned.
- Show configuration checks in System overview for worker connectivity and missing or mismatched credential keys.
- Add a MariaDB node and a Select Rows query builder for PostgreSQL, MySQL, and MariaDB, with schema and table browsing, column selection, filters, sorting, and pagination.
- Run one SQL statement directly in a new database node and choose whether it runs once or for each incoming item.
- Compare two datasets by explicit key pairs and route equal, changed, and unmatched rows to separate ports.
- Configure up to sixteen inputs on Merge and forward a selected branch.
- Reference an item's actual upstream source with `$('node-id').linked()` after filtering, sorting, splitting, or merging.
- Select the first or last item of the current input or a completed node's output in expressions.
- Let downstream steps continue after an empty result by opting in to one empty item on a node's main output.
- Follow linked-item references through Compare Datasets to the original records from either input.
- Run sub-flows in resumable serial batches with a completion summary and optional child results.
- Remove duplicates across runs using tenant-scoped workflow state with expiry, without an external database credential.
- Follow bounded next-page links in HTTP Request and collect JSON items in page order.
- Stream HTTP file requests and responses using binary references, and convert UTF-8 files to and from text.
- Extract text, markup, and attributes with CSS selectors and convert HTML to Markdown with resolved links.
- Convert between JSON, YAML, XML, HTML, and CSS with **Format Parser** and **Write Document**. Format Parser emits the parsed value directly; map fields when the target needs a different structure.
- Publish workflows as MCP tools with endpoint-specific tokens, input contracts, and bounded results.
- Fetch and decode IMAP messages, move them by UID, and save reply drafts without sending mail.
- Select or change MQTT 3.1, 3.1.1, or 5.0 on the credential used by MQTT Publish, MQTT Trigger, and connection tests. Credentials without a version keep using 3.1.1.
- Pause workflows for a named reviewer and route approved, rejected, and expired requests separately.
- Chunk and embed documents with source metadata, replace stale chunks atomically, and retrieve ranked excerpts.
- Inspect published workflows, dependencies, models, and health in the Admin UI and over MCP, and export the fleet as a portable bundle.

### Changed

- Browse Library by package, expand exact release history, and resume work from a dedicated Drafts view.
- Open Debug and Trace from below the flow canvas, next to the tools they control.
- Identify Run input with a JSON icon so it is easier to distinguish from Flow settings.
- Use icon-only Flow assistant and Version history buttons to save space in the editor toolbar.
- Map upstream data beside the node editor. **Load input** stops before the open node; **Test this node** reuses retained input and runs only the open node.
- Edit fixed values in **Plain** mode or use **Expression** mode for syntax highlighting, nested field and function completion, and input-sample previews.
- Renamed Rustmation to Wormation. The binaries, container images, configuration prefix (`WORMATION_`), and gRPC namespace (`wormation.v1`) use the new name. See [Upgrade from Rustmation](docs/modules/ROOT/pages/deployment.adoc#upgrade-from-rustmation) for existing installations.
- Updated the Wormation logo and icons in the Admin UI and documentation.
- Rename the **Set** node to **Edit Fields** in the editor. Existing flows keep working.
- Credential tests show a green checkmark on success and a red error panel with details on failure.
- Parse XML now returns nested JSON values by default. Select **DOM tree** in workflows that depend on the previous output shape.
- Folders in the Flows list start collapsed, and the browser remembers which folders you leave open.

### Fixed

- Select a recorded execution for debugging while another run is active. The execution overview only offers replay for standalone flows.
- Insert both parentheses when completing a function in the expression editor and place the cursor where arguments go.
- Report whether the flow assistant produced a usable proposal, and show the canvas after applying it.
- Show the SQL and write fields for the selected operation in the database node editor.
- Flag credentials saved under a different encryption key and let admins re-enter their secrets without changing flow references.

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

[Unreleased]: https://github.com/wormation/wormation/compare/v0.8.0...main
[0.8.0]: https://github.com/wormation/wormation/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/wormation/wormation/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/wormation/wormation/releases/tag/v0.6.0
[0.5.0]: https://github.com/wormation/wormation/releases/tag/v0.5.0-clean
[0.4.0]: https://github.com/wormation/wormation/releases/tag/v0.4.0-clean
[0.3.0]: https://github.com/wormation/wormation/releases/tag/v0.3.0-clean
[0.2.0]: https://github.com/wormation/wormation/releases/tag/v0.2.0-clean
[0.1.0]: https://github.com/wormation/wormation/tree/v0.1.0
