import { readFile } from 'node:fs/promises'

import { expect, test, type Page } from '@playwright/test'

const flowName = 'Browser smoke flow'
const fixtureUrl = 'http://127.0.0.1:18382/items'

function node(page: Page, name: string) {
  return page.getByRole('region', { name: 'Flow canvas' })
    .locator('.rm-node').filter({ has: page.getByText(name, { exact: true }) })
}

async function addAfter(page: Page, source: string, type: string, port?: string) {
  const suffix = port ? ` (${port})` : ''
  await page.getByRole('button', { name: `Add a node after ${source}${suffix}`, exact: true }).click()
  await page.getByRole('combobox', { name: 'Search nodes' }).fill(type)
  await page.getByRole('option').filter({ has: page.getByText(type, { exact: true }) }).click()
  await expect(node(page, type)).toBeVisible()
  await page.getByRole('button', { name: 'Fit View', exact: true }).click()
}

async function inspectOutput(page: Page) {
  await node(page, 'Split Out').locator('.node-tile').click()
  await page.getByRole('tab', { name: 'Output', exact: true }).click()
  await expect(page.getByText('1–20 of 25')).toBeVisible()
  await expect(page.getByRole('cell', { name: 'fixture-row-1', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Next page' }).click()
  await expect(page.getByText('21–25 of 25')).toBeVisible()
  await expect(page.getByRole('cell', { name: 'fixture-row-25', exact: true })).toBeVisible()
}

test('build, run, stop and inspect an unsaved workflow', async ({ page }) => {
  await page.goto('/')
  await page.getByLabel('Email', { exact: true }).fill('smoke@example.test')
  await page.getByLabel('Password', { exact: true }).fill('browser-smoke-password')
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('button', { name: 'New flow', exact: true }).click()
  await expect(node(page, 'Start')).toBeVisible()

  await page.getByRole('textbox', { name: 'Flow name' }).fill(flowName)
  await addAfter(page, 'Start', 'HTTP Request')
  await page.getByLabel('URL', { exact: true }).fill(fixtureUrl)
  await addAfter(page, 'HTTP Request', 'Split Out')
  await page.getByLabel('Array field', { exact: true }).fill('body')
  await addAfter(page, 'Split Out', 'If')
  await addAfter(page, 'If', 'Wait', 'true')
  await page.getByLabel('Amount', { exact: true }).fill('120')
  // The empty If condition matches every item. The last connected branch is
  // visited first in ordered mode, so the false branch is skipped before Wait.
  await addAfter(page, 'If', 'No Operation', 'false')
  await expect(page.getByRole('button', { name: 'Save draft*', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Execute', exact: true }).click()

  await expect(page.getByTestId('status').filter({ hasText: 'waiting' })).toBeVisible()
  await expect(node(page, 'HTTP Request').getByRole('img', { name: 'succeeded' })).toBeVisible()
  await expect(node(page, 'No Operation').getByRole('img', { name: 'skipped' })).toBeVisible()
  await page.getByRole('button', { name: 'Debug', exact: true }).click()
  await page.getByRole('tab', { name: 'Trace', exact: true }).click()
  const trace = page.getByRole('tabpanel', { name: 'Trace', exact: true })
  await expect(trace.getByText(/^Queue · /)).toBeVisible()
  await expect(trace.getByText(/Detailed timing/)).toBeVisible()
  await trace.getByRole('button', { name: /^core\.http/ }).click()
  await expect(trace.getByRole('listitem').filter({ hasText: /^Read inputs\s*·/ })).toBeVisible()
  await expect(trace.getByRole('listitem').filter({ hasText: /^Execute\s*·/ })).toBeVisible()
  await expect(trace.getByRole('listitem').filter({ hasText: /^Store output\s*·/ })).toBeVisible()
  await trace.getByRole('button', { name: /^core\.wait/ }).click()
  await expect(trace.getByRole('listitem').filter({ hasText: /^Wait\s*· In progress/ })).toBeVisible()
  await page.getByRole('button', { name: 'Close Debug' }).click()
  await inspectOutput(page)

  await page.getByRole('button', { name: 'Stop', exact: true }).click()
  await expect(page.getByTestId('status').filter({ hasText: 'cancelled' })).toBeVisible()
  await page.reload()
  await page.getByRole('button', { name: 'Executions', exact: true }).click()
  const history = page.getByRole('dialog', { name: 'Executions' })
  await history.getByRole('button', { name: /cancelled.*unsaved version/i }).click()
  await expect(history).toBeHidden()
  await expect(page.getByText('Viewing a past execution (read-only).')).toBeVisible()
  await expect(page.getByTestId('status').filter({ hasText: 'cancelled' })).toBeVisible()
  await page.getByRole('button', { name: 'Trace', exact: true }).click()
  await expect(trace.getByText(/^Queue · /)).toBeVisible()
  await trace.getByRole('button', { name: /^core\.wait/ }).click()
  await expect(trace.getByRole('listitem').filter({ hasText: /^Wait\s*· [\d.]+ (ms|s)/ })).toBeVisible()
  await page.getByRole('button', { name: 'Close Debug' }).click()
  await inspectOutput(page)
})

test('save an empty-success setting and run the next node', async ({ page }) => {
  await page.goto('/')
  await page.getByLabel('Email', { exact: true }).fill('smoke@example.test')
  await page.getByLabel('Password', { exact: true }).fill('browser-smoke-password')
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('button', { name: 'New flow', exact: true }).click()
  await addAfter(page, 'Start', 'Limit')
  await page.getByLabel('Maximum items', { exact: true }).fill('0')
  await page.getByRole('tab', { name: 'Settings', exact: true }).click()
  const setting = page.getByRole('switch', { name: 'Emit an item on empty success' })
  await expect(setting).not.toBeChecked()
  await setting.click()
  await expect(setting).toBeChecked()
  await addAfter(page, 'Limit', 'No Operation')

  await page.getByRole('button', { name: 'Save draft*', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Save draft', exact: true })).toBeVisible()
  await page.reload()
  await node(page, 'Limit').locator('.node-tile').click()
  await page.getByRole('tab', { name: 'Settings', exact: true }).click()
  await expect(setting).toBeChecked()
  await page.getByRole('button', { name: 'Execute', exact: true }).click()
  await expect(node(page, 'No Operation').getByRole('img', { name: 'succeeded' })).toBeVisible()
})

test('configure Faker and inspect its generated records', async ({ page }) => {
  await page.goto('/')
  await page.getByLabel('Email', { exact: true }).fill('smoke@example.test')
  await page.getByLabel('Password', { exact: true }).fill('browser-smoke-password')
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('button', { name: 'New flow', exact: true }).click()
  await addAfter(page, 'Start', 'Faker')
  await page.getByLabel('Record count (1–10,000)', { exact: true }).fill('2')
  await page.getByLabel('Seed (optional)', { exact: true }).fill('browser-fixture')
  await page.getByRole('button', { name: 'Add field', exact: true }).click()
  await page.getByLabel('Field path', { exact: true }).last().fill('status')
  await page.getByRole('combobox', { name: 'Generator', exact: true }).last().click()
  await page.getByRole('option', { name: 'Choice', exact: true }).click()
  await page.getByLabel('Options (JSON array)', { exact: true }).fill('["paid"]')

  await page.getByRole('button', { name: 'Save draft*', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Save draft', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Execute', exact: true }).click()
  await expect(node(page, 'Faker').getByRole('img', { name: 'succeeded' })).toBeVisible()
  await node(page, 'Faker').locator('.node-tile').click()
  await page.getByRole('tab', { name: 'Output', exact: true }).click()
  await expect(page.getByRole('cell', { name: 'paid', exact: true })).toHaveCount(2)
  await expect(page.getByRole('cell', { name: /@example\.com$/ })).toHaveCount(2)
})

test('publish a workflow endpoint and revoke its client token', async ({ page }) => {
  await page.goto('/')
  await page.getByLabel('Email', { exact: true }).fill('smoke@example.test')
  await page.getByLabel('Password', { exact: true }).fill('browser-smoke-password')
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('button', { name: 'New flow', exact: true }).click()
  await expect(node(page, 'Start')).toBeVisible()
  await page.getByRole('textbox', { name: 'Flow name' }).fill('MCP lookup fixture')
  await addAfter(page, 'Start', 'No Operation')
  await page.getByRole('button', { name: 'Save draft*', exact: true }).click()
  await page.getByRole('button', { name: 'Publish', exact: true }).click()
  await page.getByRole('button', { name: 'Confirm publish', exact: true }).click()
  const active = page.getByRole('switch', { name: 'Active', exact: true })
  await expect(page.getByRole('dialog', { name: /^Publish version/ })).toBeHidden()
  await expect(active).toBeEnabled()
  if (!await active.isChecked()) {
    const activation = page.waitForResponse((response) => response.url().endsWith('/SetFlowActive'))
    await active.click()
    await activation
    await expect(active).toBeEnabled()
  }
  await expect(active).toBeChecked()

  await page.goto('/admin/settings/workflow-endpoints')
  await page.getByRole('button', { name: 'New endpoint' }).click()
  await page.getByLabel('Endpoint name').fill('Browser fixture')
  await page.getByLabel('Public name').fill('lookup_fixture')
  await page.getByLabel('Description', { exact: true }).fill('Returns the lookup input')
  await page.getByLabel('Published flow').click()
  await page.getByRole('option', { name: /^MCP lookup fixture/ }).click()
  await page.getByLabel('Result node').click()
  await page.getByRole('option', { name: 'No Operation', exact: true }).click()
  await page.getByRole('button', { name: 'Publish endpoint' }).click()
  await expect(page.getByText('Published, revision 1, 1 tools')).toBeVisible()
  await page.getByLabel('Token name').fill('Browser client')
  await page.getByRole('button', { name: 'Issue token' }).click()
  const issued = page.getByLabel('Copy the new token now. It is shown only once.')
  await expect(issued).toHaveValue(/^rme_/)
  const token = await issued.inputValue()
  const path = await page.getByText(/^\/mcp\/workflows\//).textContent()
  if (!path) throw new Error('The published endpoint URL is missing')
  const initialize = () => page.request.post(path, {
    headers: { authorization: `Bearer ${token}`, accept: 'application/json, text/event-stream' },
    data: { jsonrpc: '2.0', id: 1, method: 'initialize', params: {
      protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'browser-smoke', version: '1' },
    } },
  })
  expect((await initialize()).status()).toBe(200)
  await page.getByRole('button', { name: 'Revoke token', exact: true }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Revoke token' }).click()
  await expect(page.getByText('(revoked)', { exact: true })).toBeVisible()
  expect((await initialize()).status()).toBe(401)
})

test('inspect and export the published fleet', async ({ page }) => {
  const name = 'Fleet inventory fixture'
  await page.goto('/')
  await page.getByLabel('Email', { exact: true }).fill('smoke@example.test')
  await page.getByLabel('Password', { exact: true }).fill('browser-smoke-password')
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('button', { name: 'New flow', exact: true }).click()
  await expect(node(page, 'Start')).toBeVisible()
  await page.getByRole('textbox', { name: 'Flow name' }).fill(name)
  await page.getByRole('button', { name: 'Save draft*', exact: true }).click()
  await page.getByRole('button', { name: 'Publish', exact: true }).click()
  await page.getByRole('button', { name: 'Confirm publish', exact: true }).click()
  await expect(page.getByRole('dialog', { name: /^Publish version/ })).toBeHidden()

  await page.goto('/published-fleet')
  const row = page.locator('details').filter({ has: page.getByText(name, { exact: true }) })
  await expect(row.getByText('No production runs in 24 hours', { exact: true })).toBeVisible()
  await row.locator('summary').click()
  await expect(row.getByText('On demand', { exact: true })).toBeVisible()
  await expect(row.getByText('trigger.start', { exact: true })).toBeVisible()
  const download = page.waitForEvent('download')
  await page.getByRole('button', { name: 'Export published fleet' }).click()
  const file = await download
  expect(file.suggestedFilename()).toBe('rustmation-published-fleet.json')
  const path = await file.path()
  if (!path) throw new Error('The published fleet bundle is missing')
  const bundle: unknown = JSON.parse(await readFile(path, 'utf8'))
  expect(bundle).toMatchObject({ format: 2, batches: [expect.arrayContaining([expect.objectContaining({ name })])] })
})
