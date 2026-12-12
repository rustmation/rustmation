import { generateKeyPairSync } from 'node:crypto'

import { defineConfig, devices } from '@playwright/test'

const api = 'http://127.0.0.1:18380'
const app = 'http://127.0.0.1:18381'
const fixture = 'http://127.0.0.1:18382'
const credentialPublicKey = generateKeyPairSync('x25519').publicKey
  .export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex')

export default defineConfig({
  testDir: './e2e',
  outputDir: '../target/browser-smoke',
  reporter: 'list',
  use: {
    ...devices['Desktop Chrome'],
    baseURL: app,
    viewport: { width: 1920, height: 1080 },
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  webServer: [
    {
      // Run outside the repository so the binary cannot pick up the developer's .env.
      cwd: process.env.E2E_RUNTIME,
      command: [
        'exec env -i "PATH=$PATH" "HOME=$HOME" "DATABASE_URL=$E2E_DATABASE_URL"',
        `WORMATION_LISTEN=${new URL(api).host}`,
        'WORMATION_BOOTSTRAP_ADMIN_EMAIL=smoke@example.test',
        'WORMATION_BOOTSTRAP_ADMIN_PASSWORD=browser-smoke-password',
        `WORMATION_CREDENTIALS_PUBLIC_KEY=${credentialPublicKey}`,
        'WORMATION_EDITOR_TRACE_DETAIL=true',
        'RUST_LOG=info "$E2E_SERVER" all',
      ].join(' '),
      url: `${api}/readyz`,
      stdout: 'pipe',
    },
    {
      command: `pnpm exec vite preview --outDir "$E2E_RUNTIME/ui" --host 127.0.0.1 --port ${new URL(app).port} --strictPort --bypass-lock`,
      env: { WORMATION_API: api },
      url: app,
    },
    {
      command: 'node e2e/fixture.mjs',
      env: { E2E_FIXTURE_PORT: new URL(fixture).port },
      url: `${fixture}/items`,
    },
  ],
})
