# Wormation

Wormation is a self-hosted, low-code automation platform. Build workflows as graphs in the Vue Admin UI and run them manually, on a schedule, through webhooks, or in response to events. A Rust server manages flows and triggers, while Rust workers execute runs from a shared PostgreSQL queue. Add workers to increase execution capacity.

**[Documentation](docs/modules/ROOT/pages/index.adoc)** · [Quick start](docs/modules/ROOT/pages/quick-start.adoc) · [Architecture](docs/modules/ROOT/pages/architecture.adoc)

## What you can do

- Build and debug workflows visually, then publish versions independently of draft edits.
- Connect external services using built-in integrations and encrypted credentials.
- Use AI nodes and the flow assistant, or manage workflows from an MCP client.
- Extend the node catalog with WebAssembly plugins and move flows between environments using bundles or Git sync.

## Run locally

Prerequisites: Rust, Node.js 24, pnpm, `just`, `curl`, and Docker with Compose.

```sh
cp .env.example .env
# Set WORMATION_BOOTSTRAP_ADMIN_EMAIL and WORMATION_BOOTSTRAP_ADMIN_PASSWORD in .env.
just setup
just dev
```

Open the Admin UI at <http://localhost:5173> and sign in with the bootstrap credentials. The API listens on port `8080`. Run `just` to list development commands or `just docs` to build the documentation into `docs/build/site/`.

Already running Rustmation? See [Upgrade from Rustmation](docs/modules/ROOT/pages/deployment.adoc#upgrade-from-rustmation) to reuse your database and settings.

To run the browser smoke test, install Chromium with `pnpm -C admin-ui exec playwright install chromium` and run `just test-e2e`. The test uses a fresh Postgres container and does not need the development stack.

## License

Wormation is released under the [MIT License](LICENSE). Third-party components retain their respective licenses.
