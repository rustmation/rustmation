import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const theme = fileURLToPath(new URL('../', import.meta.url))
const bundle = 'https://gitlab.com/antora/antora-ui-default/-/jobs/artifacts/HEAD/raw/build/ui-bundle.zip?job=bundle-stable'

function buildSites (project) {
  const docs = join(project, 'docs')
  const module = join(docs, 'modules/ROOT')
  mkdirSync(join(module, 'pages'), { recursive: true })
  symlinkSync(theme, join(docs, 'antora-ui'), 'dir')
  symlinkSync(join(theme, 'node_modules'), join(docs, 'node_modules'), 'dir')
  writeFileSync(join(docs, 'antora.yml'), 'name: example\nversion: 2.4\nnav:\n  - modules/ROOT/nav.adoc\n')
  writeFileSync(join(module, 'nav.adoc'), '.Guides\n* xref:index.adoc[]\n* xref:quick-start.adoc[]\n** Reference\n*** xref:api-reference.adoc[]\n')
  writeFileSync(join(module, 'pages/quick-start.adoc'), '= Quick Start\n\nInstall Example.\n')
  writeFileSync(join(module, 'pages/api-reference.adoc'), '= API Reference\n\nRead the API documentation.\n')
  writeFileSync(join(module, 'pages/index.adoc'), `= Example Overview

Welcome to Example.

ifdef::show-diagrams[]
.Build flow
[mermaid]
----
flowchart LR
  Source --> Antora --> Site
----
endif::[]
`)
  execFileSync('git', ['init', '--quiet'], { cwd: project })
  execFileSync('git', ['add', 'docs/antora.yml', 'docs/modules'], { cwd: project })
  execFileSync('git', [
    '-c', 'user.name=Antora QA',
    '-c', 'user.email=antora-qa@example.test',
    '-c', 'commit.gpgsign=false',
    'commit', '--quiet', '--message', 'Add example content'
  ], { cwd: project })

  const playbook = `site:
  title: Example & Co Docs
  url: /hosting
  start_page: example::index.adoc
content:
  sources:
    - url: ./..
      branches: HEAD
      start_path: docs
ui:
  bundle:
    url: '${bundle}'
    snapshot: true
  supplemental_files: ./antora-ui/supplemental-ui
  output_dir: assets
runtime:
  cache_dir: ./.cache/antora
  log:
    failure_level: warn
`
  const withMermaid = playbook.replace('content:', `  keys:
    site-description: 'Example <documentation>'
    quick-start-url: /example/2.4/quick-start.html
    api-reference-url: /example/2.4/api-reference.html
content:`) + `antora:
  extensions:
    - ./antora-ui/extensions/mermaid-asset.js
asciidoc:
  extensions:
    - ./antora-ui/extensions/mermaid-block.js
  attributes:
    show-diagrams: ''
`
  for (const [variant, config] of Object.entries({ plain: playbook, mermaid: withMermaid })) {
    writeFileSync(join(docs, `${variant}.yml`), config)
    execFileSync(join(theme, 'node_modules/.bin/antora'), [
      '--stacktrace', '--to-dir', join(project, 'hosting', variant), `${variant}.yml`
    ], { cwd: docs, stdio: 'inherit' })
  }
}

test('Antora theme builds and works with and without Mermaid', async (t) => {
  const project = mkdtempSync(join(tmpdir(), 'antora-theme-'))
  t.after(() => rmSync(project, { recursive: true, force: true }))
  buildSites(project)

  const browser = await chromium.launch()
  t.after(() => browser.close())
  const errors = []
  const failedRequests = []
  const prefix = 'http://docs.example.test/hosting'

  async function openSite (variant, options) {
    const page = await browser.newPage(options)
    page.on('pageerror', (error) => errors.push(error.message))
    page.on('console', (message) => {
      if (message.type() === 'error') errors.push(message.text())
    })
    page.on('response', (response) => {
      if (!response.ok()) failedRequests.push(response.url())
    })
    await page.route(`${prefix}/**`, async (route) => {
      const { pathname } = new URL(route.request().url())
      const file = join(project, pathname)
      await route.fulfill(existsSync(file) ? { path: file } : { status: 404 })
    })
    await page.goto(`${prefix}/${variant}/example/2.4/index.html`)
    return page
  }

  const plain = await openSite('plain', { colorScheme: 'light', viewport: { width: 1440, height: 900 } })
  const plainTheme = plain.locator('html')
  assert.equal(await plainTheme.getAttribute('data-theme'), 'light')
  assert.equal(await plain.locator('.brand-footer-title').textContent(), 'Example & Co Docs')
  assert.equal(await plain.locator('.brand-footer-copy, .brand-top-link:has-text("Quick Start")').count(), 0)
  assert.equal(await plain.locator('script[src$="/mermaid.min.js"]').count(), 0)
  assert.ok(await plain.locator('.brand-logo-mark').evaluate((logo) => logo.naturalWidth > 0))

  const nestedLink = plain.locator('.nav-menu').getByRole('link', { name: 'API Reference', includeHidden: true })
  await nestedLink.waitFor({ state: 'hidden' })
  await plain.locator('.nav-item[data-depth="2"] > .nav-item-toggle').click()
  await nestedLink.waitFor({ state: 'visible' })
  await plain.getByRole('button', { name: 'Switch to dark theme' }).click()
  await plain.reload()
  assert.equal(await plainTheme.getAttribute('data-theme'), 'dark')

  const mermaid = await openSite('mermaid', { colorScheme: 'dark', viewport: { width: 1440, height: 900 } })
  const diagram = mermaid.locator('.mermaid-diagram-canvas svg')
  await diagram.waitFor({ state: 'visible' })
  const renderId = await diagram.getAttribute('id')
  await mermaid.getByRole('button', { name: 'Switch to light theme' }).click()
  await mermaid.waitForFunction((previous) => {
    const svg = document.querySelector('.mermaid-diagram-canvas svg')
    return svg && svg.id !== previous
  }, renderId)
  assert.equal(await mermaid.locator('.brand-footer-copy').textContent(), 'Example <documentation>')
  await mermaid.getByRole('link', { name: 'API', exact: true }).click()
  await mermaid.waitForURL(`${prefix}/mermaid/example/2.4/api-reference.html`)
  await mermaid.locator('.brand-logo-link').click()
  await mermaid.waitForURL(`${prefix}/mermaid/example/2.4/index.html`)

  const mobile = await openSite('plain', {
    colorScheme: 'dark', viewport: { width: 393, height: 852 }, isMobile: true, hasTouch: true
  })
  await mobile.getByRole('button', { name: 'Toggle main menu' }).click()
  await mobile.getByRole('button', { name: 'Switch to light theme' }).click()
  assert.equal(await mobile.locator('html').getAttribute('data-theme'), 'light')
  assert.deepEqual(errors, [])
  assert.deepEqual(failedRequests, [])
})
