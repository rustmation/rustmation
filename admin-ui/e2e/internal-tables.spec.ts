import { Code, createClient } from '@connectrpc/connect'
import { createGrpcWebTransport } from '@connectrpc/connect-web'
import { expect, test } from '@playwright/test'

import { AuthService } from '../src/gen/wormation/v1/auth_pb'
import { TableService } from '../src/gen/wormation/v1/table_pb'

test('create, link, filter and conditionally edit internal table rows', async ({ page, baseURL }) => {
  test.setTimeout(60_000)
  if (!baseURL) throw new Error('The table fixture requires a Playwright base URL')
  const transport = createGrpcWebTransport({ baseUrl: baseURL })
  const api = createClient(TableService, transport)
  const account = { email: 'smoke@example.test', password: 'browser-smoke-password' }
  const { token } = await createClient(AuthService, transport).login(account)
  const auth = { headers: { Authorization: `Bearer ${token}` } }

  await page.goto('/tables')
  await page.getByLabel('Email', { exact: true }).fill(account.email)
  await page.getByLabel('Password', { exact: true }).fill(account.password)
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Tables' })).toBeVisible()

  async function createTable(name: string) {
    await page.getByRole('button', { name: 'New table' }).click()
    const dialog = page.getByRole('dialog', { name: 'New table' })
    await dialog.getByLabel('Table name').fill(name)
    await dialog.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(page.getByRole('heading', { name, exact: true })).toBeVisible()
  }

  async function openColumn(name: string, type: string) {
    await page.getByRole('button', { name: 'Add column' }).click()
    const dialog = page.getByRole('dialog', { name: 'Add column' })
    await dialog.getByLabel('Name', { exact: true }).fill(name)
    await dialog.getByRole('combobox', { name: 'Column type' }).click()
    await page.getByRole('option', { name: type, exact: true }).click()
    return dialog
  }

  async function saveColumn(name: string, type: string) {
    const dialog = await openColumn(name, type)
    await dialog.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(page.getByRole('columnheader').filter({ hasText: name }).first()).toBeVisible()
  }

  await createTable('Customers')
  await saveColumn('Name', 'Text')
  const customers = page.url()
  await page.getByRole('button', { name: 'Add row' }).click()
  let dialog = page.getByRole('dialog', { name: 'Add row' })
  await dialog.getByRole('checkbox', { name: 'Leave Name empty' }).uncheck()
  await dialog.getByLabel('Name', { exact: true }).fill('Münch_100%')
  await dialog.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('Münch_100%', { exact: true })).toBeVisible()

  await page.getByRole('button', { name: 'Table actions' }).click()
  await page.getByRole('menuitem', { name: 'Rename table' }).click()
  dialog = page.getByRole('dialog', { name: 'Rename table' })
  await dialog.getByLabel('Name', { exact: true }).fill('Customer directory')
  await dialog.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Customer directory' })).toBeVisible()
  await page.goto(customers)
  await expect(page.getByRole('heading', { name: 'Customer directory' })).toBeVisible()

  await page.goto('/tables')
  await createTable('Requests')
  const requests = new URL(page.url()).pathname.split('/').at(-1)
  if (!requests) throw new Error('Expected request table ID')
  const link = await openColumn('Customer', 'Link to table')
  await link.getByRole('combobox', { name: 'Target table' }).click()
  await page.getByRole('option', { name: 'Customer directory' }).click()
  await link.getByRole('combobox', { name: 'Row label' }).click()
  await page.getByRole('option', { name: 'Name', exact: true }).click()
  await link.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('columnheader').filter({ hasText: 'Customer' })).toBeVisible()
  for (const [name, type] of [
    ['Qty', 'Integer'], ['Sequence', 'Big integer'], ['Ratio', 'Float'], ['Paid', 'Boolean'],
    ['Title', 'Varchar'], ['Detail', 'Text'], ['Data', 'JSON'], ['Day', 'Date'],
    ['Local', 'Date/time'], ['Recorded', 'Timestamp'], ['Clock', 'Time'], ['Amount', 'Money'],
  ]) await saveColumn(name, type)

  await page.getByRole('button', { name: 'Add row' }).click()
  dialog = page.getByRole('dialog', { name: 'Add row' })
  await dialog.getByRole('checkbox', { name: 'Leave Customer empty' }).uncheck()
  await dialog.getByRole('button', { name: 'Select row' }).click()
  const picker = page.getByRole('dialog', { name: 'Select linked row' })
  await picker.getByLabel('Search rows').fill('Münch_')
  await picker.getByRole('button', { name: 'Select Münch_100%' }).click()
  await dialog.getByRole('checkbox', { name: 'Leave Sequence empty' }).uncheck()
  await dialog.getByLabel('Sequence', { exact: true }).fill('9223372036854775807')
  await dialog.getByRole('checkbox', { name: 'Leave Data empty' }).uncheck()
  await dialog.getByLabel('Data', { exact: true }).fill('null')
  await dialog.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('link', { name: 'Münch_100%' })).toBeVisible()
  await expect(page.getByText('9223372036854775807')).toBeVisible()
  await expect(page.getByText('null', { exact: true })).toBeVisible()

  const row = (await api.listRows({ tableId: requests }, auth)).rows[0]
  if (!row) throw new Error('Expected a request row')
  await page.getByRole('button', { name: 'Edit', exact: true }).click()
  dialog = page.getByRole('dialog', { name: 'Edit row' })
  await api.editRow({ tableId: requests, rowId: row.id, revision: row.revision, change: { case: 'update', value: {} } }, auth)
  await dialog.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(dialog.getByRole('alert')).toContainText('row changed')
  await expect(dialog.getByLabel('Sequence', { exact: true })).toHaveValue('9223372036854775807')
  await dialog.getByRole('button', { name: 'Reload row' }).click()
  await dialog.getByRole('button', { name: 'Cancel' }).click()

  await page.getByRole('button', { name: 'Filter Data' }).click()
  await page.getByRole('combobox', { name: 'Filter operator for Data' }).click()
  await page.getByRole('option', { name: 'Is empty', exact: true }).click()
  await page.getByRole('button', { name: 'Apply filter' }).click()
  await expect(page.getByText('No matching rows.')).toBeVisible()
  await page.getByRole('button', { name: 'Clear filters' }).click()
  await expect(page.getByRole('link', { name: 'Münch_100%' })).toBeVisible()

  for (let index = 0; index < 25; index++) {
    await api.editRow({ tableId: requests, change: { case: 'create', value: {} } }, auth)
  }
  await page.getByRole('combobox', { name: 'Rows per page' }).click()
  await page.getByRole('option', { name: '25 rows' }).click()
  await expect(page.getByRole('button', { name: 'Next', exact: true })).toBeEnabled()
  await page.getByRole('button', { name: 'Next', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(1)
  await page.getByRole('button', { name: 'Delete', exact: true }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(25)
  await expect(page.getByRole('button', { name: 'Previous', exact: true })).toBeDisabled()

  await page.getByRole('button', { name: 'Actions for Qty' }).click()
  await page.getByRole('menuitem', { name: 'Rename column' }).click()
  dialog = page.getByRole('dialog', { name: 'Rename column' })
  await dialog.getByLabel('Name', { exact: true }).fill('Quantity')
  await dialog.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('columnheader').filter({ hasText: 'Quantity' })).toBeVisible()
  await page.getByRole('button', { name: 'Actions for Quantity' }).click()
  await page.getByRole('menuitem', { name: 'Delete column' }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).click()
  await expect(page.getByRole('columnheader').filter({ hasText: 'Quantity' })).toHaveCount(0)
  await page.getByRole('button', { name: 'Table actions' }).click()
  await page.getByRole('menuitem', { name: 'Delete table' }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Table unavailable' })).toBeVisible()
  await expect(api.getTable({ tableId: requests }, auth)).rejects.toMatchObject({ code: Code.NotFound })
})
