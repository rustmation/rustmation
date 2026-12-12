import { Code, createClient } from '@connectrpc/connect'
import { createGrpcWebTransport } from '@connectrpc/connect-web'
import { expect, test } from '@playwright/test'

import { AuthService } from '../src/gen/wormation/v1/auth_pb'
import { FlowService } from '../src/gen/wormation/v1/flow_pb'
import { RunService } from '../src/gen/wormation/v1/run_pb'
import { InternalColumnKind, TableService } from '../src/gen/wormation/v1/table_pb'

test('build, save and execute nested filters in the Internal Table node', async ({ page, baseURL }) => {
  test.setTimeout(75_000)
  if (!baseURL) throw new Error('The table filter fixture requires a Playwright base URL')
  const transport = createGrpcWebTransport({ baseUrl: baseURL })
  const account = { email: 'smoke@example.test', password: 'browser-smoke-password' }
  const { token } = await createClient(AuthService, transport).login(account)
  const auth = { headers: { Authorization: `Bearer ${token}` } }
  const tables = createClient(TableService, transport)
  const flows = createClient(FlowService, transport)
  const runs = createClient(RunService, transport)
  const created = await tables.editTable({ change: { case: 'createName', value: 'Filter builder requests' } }, auth)
  const tableId = created.schema?.table?.id
  if (!tableId) throw new Error('Expected the new table')
  const statusSchema = await tables.editTable({
    tableId, revision: created.schema?.table?.revision,
    change: { case: 'addColumn', value: { name: 'Status', kind: InternalColumnKind.VARCHAR, length: 255 } },
  }, auth)
  const fullSchema = await tables.editTable({
    tableId, revision: statusSchema.schema?.table?.revision,
    change: { case: 'addColumn', value: { name: 'Priority', kind: InternalColumnKind.INT } },
  }, auth)
  const [status, priority] = fullSchema.schema?.columns ?? []
  if (!status || !priority) throw new Error('Expected both filter columns')
  const rowIds = []
  for (const [label, number] of [['Open incident', 4], ['Needs review', 3], ['Open low', 1], ['Closed', 6]]) {
    const { row } = await tables.editRow({
      tableId,
      change: { case: 'create', value: { valuesJson: { [status.id]: JSON.stringify(label), [priority.id]: JSON.stringify(number) } } },
    }, auth)
    if (!row) throw new Error('Expected the new row')
    rowIds.push(row.id)
  }

  await page.goto('/flows')
  await page.getByLabel('Email', { exact: true }).fill(account.email)
  await page.getByLabel('Password', { exact: true }).fill(account.password)
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('button', { name: 'New flow', exact: true }).click()
  await page.getByRole('button', { name: 'Add a node after Start', exact: true }).click()
  await page.getByRole('combobox', { name: 'Search nodes' }).fill('Internal Table')
  await page.getByRole('option').filter({ has: page.getByText('Internal Table', { exact: true }) }).click()
  await page.getByRole('textbox', { name: 'Flow name' }).fill('Grouped filter demo')

  async function choose(label: string, value: string) {
    await page.getByRole('combobox', { name: label, exact: true }).click()
    await page.getByRole('option', { name: value, exact: true }).click()
  }
  await choose('Internal table', 'Filter builder requests')
  const filters = page.getByRole('group', { name: 'Row filters', exact: true })
  await expect(filters.getByText('Without conditions, all rows match.')).toBeVisible()
  await filters.getByRole('button', { name: 'Add condition', exact: true }).press('Enter')
  await expect(filters.getByText('Choose a column.', { exact: true })).toBeVisible()
  await choose('Condition 1 field', 'Priority')
  await choose('Condition 1 operator', 'Greater than')
  await page.getByLabel('Condition 1 value', { exact: true }).fill('2')

  await filters.getByRole('button', { name: 'Add group', exact: true }).click()
  const group = page.getByRole('group', { name: 'Filter group 2', exact: true })
  await group.getByText('Any (OR)', { exact: true }).press('Enter')
  await group.getByRole('button', { name: 'Add condition', exact: true }).click()
  await choose('Condition 2.1 field', 'Status')
  await choose('Condition 2.1 operator', 'Starts with')
  await page.getByLabel('Condition 2.1 value uses an expression', { exact: true }).check()
  await page.getByLabel('Condition 2.1 value', { exact: true }).fill('{{ $json.prefix }}')
  await group.getByRole('button', { name: 'Add condition', exact: true }).click()
  await choose('Condition 2.2 field', 'Status')
  await choose('Condition 2.2 operator', 'Ends with')
  await page.getByLabel('Condition 2.2 value', { exact: true }).fill('review')

  const tile = page.getByRole('region', { name: 'Flow canvas' }).locator('.rm-node')
    .filter({ has: page.getByText('Internal Table', { exact: true }) }).locator('.node-tile')
  const succeeded = page.getByTestId('status').filter({ hasText: 'succeeded' }).first()
  await page.getByRole('button', { name: 'Save draft*', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Save draft', exact: true })).toBeVisible()
  const savedUrl = page.url()
  const flowId = new URL(savedUrl).pathname.split('/').at(-1)
  if (!flowId) throw new Error('Expected the saved flow ID')
  await page.reload()
  await tile.click()
  await expect(page.getByRole('combobox', { name: 'Internal table', exact: true })).toContainText('Filter builder requests')
  await expect(page.getByLabel('Condition 2.1 value', { exact: true })).toHaveValue('{{ $json.prefix }}')
  await expect(page.getByLabel('Condition 2.2 value', { exact: true })).toHaveValue('review')

  await page.getByRole('button', { name: 'Run input', exact: true }).click()
  const input = page.getByRole('dialog', { name: 'Run input' })
  await input.getByLabel('Run input JSON').fill('{"prefix":"OPEN"}')
  await input.getByRole('button', { name: 'Execute', exact: true }).click()
  await expect(succeeded).toBeVisible()
  await page.getByRole('tab', { name: 'Output', exact: true }).click()
  const output = page.getByRole('tabpanel', { name: 'Output', exact: true })
  for (const id of rowIds.slice(0, 2)) await expect(output.getByRole('cell', { name: id, exact: true })).toBeVisible()
  for (const id of rowIds.slice(2)) await expect(output.getByRole('cell', { name: id, exact: true })).toHaveCount(0)

  const legacy = await flows.saveFlow({
    flow: {
      name: 'Legacy flat filters',
      nodes: [
        { id: 'start', type: 'trigger.start', configJson: '{}', x: 0, y: 0 },
        { id: 'list', type: 'core.internal_table', x: 270, y: 0, configJson: JSON.stringify({
          tableId,
          filters: [
            { column: status.id, operator: 'contains', value: 'open' },
            { column: priority.id, operator: 'greater', value: 2 },
          ],
        }) },
      ],
      edges: [{ from: 'start', to: 'list' }],
    },
  }, auth)
  if (!legacy.flow) throw new Error('Expected the saved legacy flow')
  await page.goto(`/flows/${legacy.flow.id}`)
  await tile.click()
  await expect(page.getByLabel('Condition 1 value', { exact: true })).toHaveValue('open')
  await expect(page.getByRole('button', { name: 'Save draft*', exact: true })).toHaveCount(0)
  await page.getByRole('button', { name: 'Execute', exact: true }).click()
  await expect(succeeded).toBeVisible()
  await page.getByRole('tab', { name: 'Output', exact: true }).click()
  await expect(output.getByRole('cell', { name: rowIds[0], exact: true })).toBeVisible()
  for (const id of rowIds.slice(1)) await expect(output.getByRole('cell', { name: id, exact: true })).toHaveCount(0)

  await tables.editTable({
    tableId, revision: fullSchema.schema?.table?.revision,
    change: { case: 'deleteColumnId', value: priority.id },
  }, auth)
  await page.goto(savedUrl)
  await tile.click()
  await expect(filters.getByText('This column no longer exists.', { exact: false })).toBeVisible()
  await expect(runs.startRun({ flowId, inputJson: '{"prefix":"open"}' }, auth))
    .rejects.toMatchObject({ code: Code.InvalidArgument, message: expect.stringContaining('filters.1') })
  await filters.getByRole('button', { name: 'Remove condition 1', exact: true }).click()
  await expect(filters.getByText('This column no longer exists.', { exact: false })).toHaveCount(0)
  await page.getByRole('button', { name: 'Run input', exact: true }).click()
  await input.getByLabel('Run input JSON').fill('{"prefix":"open"}')
  await input.getByRole('button', { name: 'Execute', exact: true }).click()
  await expect(succeeded).toBeVisible()
})
