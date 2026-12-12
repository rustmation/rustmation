import { create } from '@bufbuild/protobuf'
import { Code, createClient } from '@connectrpc/connect'
import { createGrpcWebTransport } from '@connectrpc/connect-web'
import { expect, test, type Page } from '@playwright/test'

import { AuthService } from '../src/gen/wormation/v1/auth_pb'
import { CredentialSecretStorage, CredentialService } from '../src/gen/wormation/v1/credential_pb'
import { FlowNodeSchema, FlowService } from '../src/gen/wormation/v1/flow_pb'
import { TeamService } from '../src/gen/wormation/v1/team_pb'
import { VersionService } from '../src/gen/wormation/v1/version_pb'

const admin = { email: 'smoke@example.test', password: 'browser-smoke-password' }

async function signIn(page: Page, account = admin) {
  await page.goto('/credentials')
  await page.getByLabel('Email', { exact: true }).fill(account.email)
  await page.getByLabel('Password', { exact: true }).fill(account.password)
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Credentials', exact: true })).toBeVisible()
}

test('browse credential folders, follow saved flow references, and read Credentials Help', async ({ page, browser, baseURL }) => {
  if (!baseURL) throw new Error('Expected the Playwright base URL')
  const transport = createGrpcWebTransport({ baseUrl: baseURL })
  const auth = createClient(AuthService, transport)
  const { token } = await auth.login(admin)
  const options = { headers: { Authorization: `Bearer ${token}` } }
  const credentials = createClient(CredentialService, transport)
  const flows = createClient(FlowService, transport)
  const versions = createClient(VersionService, transport)
  const apiFields = { origin: 'https://inventory.example.test' }
  const local = await credentials.createCredential({
    name: 'Inventory local', type: 'httpBearer', fields: { ...apiFields, token: 'fixture-only-token' },
  }, options)
  const external = await credentials.createCredential({
    name: 'Inventory external', type: 'httpBearer', fields: apiFields, externalFields: { token: 'inventory-token' },
  }, options)
  const mixed = await credentials.createCredential({
    name: 'Inventory objects', type: 's3',
    fields: { baseUrl: 'https://objects.example.test', bucket: 'objects', region: 'us-east-1', accessKeyId: 'fixture-only-key' },
    externalFields: { secretAccessKey: 'inventory-objects' },
  }, options)
  const noSecret = await credentials.createCredential({
    name: 'Inventory broker', type: 'mqtt', fields: { host: 'broker.example.test' },
  }, options)
  if (!local.credential || !external.credential || !mixed.credential || !noSecret.credential) {
    throw new Error('Expected the seeded credentials')
  }
  const localId = local.credential.id
  const externalId = external.credential.id
  expect(mixed.credential.secretStorage).toBe(CredentialSecretStorage.MIXED)
  expect(noSecret.credential.secretStorage).toBe(CredentialSecretStorage.NONE)
  expect(local.credential.flowCount).toBeUndefined()
  expect(JSON.stringify(local.credential)).not.toContain('fixture-only-token')
  const limited = await auth.issueApiToken({ name: 'Inventory metadata only', scopes: ['credentials:read'] }, options)
  const limitedOptions = { headers: { Authorization: `Bearer ${limited.token}` } }
  const picker = await credentials.listCredentials({}, limitedOptions)
  expect(picker.credentials.find(({ id }) => id === localId)?.secretStorage).toBe(CredentialSecretStorage.LOCAL)
  expect(picker.credentials.every(({ flowCount }) => flowCount === undefined)).toBe(true)
  await expect(credentials.listCredentials({ includeUsage: true }, limitedOptions))
    .rejects.toMatchObject({ code: Code.PermissionDenied })
  await expect(credentials.listCredentialFlows({ credentialId: localId }, limitedOptions))
    .rejects.toMatchObject({ code: Code.PermissionDenied })

  const start = { id: 'start', type: 'trigger.start', configJson: '{}' }
  function httpNode(id: string, credential: string, disabled = false) {
    return {
      id, type: 'core.http', disabled,
      configJson: JSON.stringify({ url: `${apiFields.origin}/items`, authMode: 'credential', credential }),
    }
  }
  async function saveFlow(name: string, credential: string) {
    const saved = await flows.saveFlow({
      flow: {
        name,
        nodes: [start, httpNode('first', credential), httpNode('second', credential, true)],
        edges: [{ from: 'start', to: 'first' }, { from: 'first', to: 'second' }],
      },
    }, options)
    if (!saved.flow) throw new Error('Expected the saved flow')
    return saved.flow
  }
  const first = await saveFlow('Inventory intake', localId)
  await versions.publishFlow({ flowId: first.id, expectedDraftVersion: first.draftVersion }, options)
  const removal = await flows.saveFlow({
    flow: { ...first, nodes: [create(FlowNodeSchema, start)], edges: [] },
    expectedDraftVersion: first.draftVersion,
  }, options)
  if (!removal.flow) throw new Error('Expected the updated flow')

  await signIn(page)
  const table = page.getByRole('table')
  const group = table.getByRole('button', { name: 'HTTP Bearer', exact: true })
  const localRow = table.getByRole('row').filter({ hasText: 'Inventory local' })
  const externalRow = table.getByRole('row').filter({ hasText: 'Inventory external' })
  const brokerGroup = table.getByRole('button', { name: 'MQTT', exact: true })
  const objectsGroup = table.getByRole('button', { name: 'S3-compatible storage', exact: true })
  for (const folder of [group, brokerGroup, objectsGroup]) {
    await expect(folder).toHaveAttribute('aria-expanded', 'false')
  }
  await expect(localRow).toBeHidden()
  const headers = table.getByRole('columnheader')
  await expect(headers).toHaveCount(0)
  const headerBounds = () => headers.evaluateAll((elements) =>
    elements.map((header) => {
      const { x, width } = header.getBoundingClientRect()
      return { x, width }
    }),
  )
  await group.press('Enter')
  await expect(headers).toHaveCount(5)
  const folderHeaderBounds = await headerBounds()
  await brokerGroup.click()
  await objectsGroup.click()
  await expect(localRow).toContainText('Stored in Wormation')
  await expect(externalRow).toContainText('External secret')
  await expect(externalRow).toContainText('No flow references')
  await expect(table.getByRole('row').filter({ hasText: 'Inventory broker' })).toContainText('No secret stored')
  await expect(table.getByRole('row').filter({ hasText: 'Inventory objects' })).toContainText('Mixed')
  await expect(headers).toHaveCount(15)
  const expandedHeaderBounds = [...folderHeaderBounds, ...folderHeaderBounds, ...folderHeaderBounds]
  expect(await headerBounds()).toEqual(expandedHeaderBounds)
  await group.press('Enter')
  await expect(localRow).toBeHidden()
  await expect(headers).toHaveCount(10)
  await page.getByRole('searchbox').fill('Inventory local')
  await expect(localRow).toBeVisible()
  await expect(externalRow).toBeHidden()
  await page.getByRole('button', { name: 'Clear filters' }).click()
  await expect(group).toHaveAttribute('aria-expanded', 'false')
  await group.press('Space')

  const details = table.getByRole('button', { name: '1 flow using Inventory local' })
  await details.click()
  const flow = page.getByRole('link', { name: 'Inventory intake' })
  await expect(flow).toHaveAttribute('href', `/flows/${first.id}`)
  await expect(table.getByRole('row').filter({ has: flow })).toContainText('Published')
  expect(await headerBounds()).toEqual(expandedHeaderBounds)
  await flow.press('Enter')
  await expect(page).toHaveURL(new RegExp(`/flows/${first.id}$`))
  await expect(page.getByRole('textbox', { name: 'Flow name' })).toHaveValue('Inventory intake')
  await page.goBack()

  const listPath = '**/wormation.v1.CredentialService/ListCredentials'
  await page.route(listPath, (route) => route.fulfill({ status: 503 }), { times: 1 })
  await page.reload()
  await expect(page.getByRole('alert')).toContainText('Could not load credentials')
  await page.getByRole('button', { name: 'Retry' }).click()
  await expect(group).toHaveAttribute('aria-expanded', 'true')
  const usagePath = '**/wormation.v1.CredentialService/ListCredentialFlows'
  await page.route(usagePath, (route) => route.fulfill({ status: 503 }), { times: 1 })
  await details.click()
  await expect(table.getByRole('alert')).toHaveText('Could not load flows.')
  await expect(localRow).not.toContainText('No flow references')
  await table.getByRole('button', { name: 'Retry' }).click()
  await expect(flow).toBeVisible()

  await page.getByRole('combobox', { name: 'Filter by flow usage' }).click()
  await page.getByRole('option', { name: 'No flow references', exact: true }).click()
  await expect(localRow).toBeHidden()
  await page.getByRole('combobox', { name: 'Filter by secret storage' }).click()
  await page.getByRole('option', { name: 'External secret', exact: true }).click()
  await page.getByText('Flat list', { exact: true }).click()
  await expect(externalRow).toContainText('HTTP Bearer')
  await expect(group).toBeHidden()
  await expect(headers).toHaveCount(5)
  await page.goBack()
  await expect(group).toBeVisible()
  await expect(page).toHaveURL(/usage=unused&storage=external$/)

  await page.setViewportSize({ width: 360, height: 740 })
  await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' })
  await expect(externalRow.getByText('External secret')).toBeVisible()
  await expect(externalRow.getByText('No flow references')).toBeVisible()
  expect(await table.evaluate((element) => element.scrollWidth)).toBeLessThanOrEqual(360)
  const help = page.getByRole('link', { name: 'Help', exact: true })
  await help.click()
  const guide = page.getByRole('dialog', { name: 'User Guide' })
  await expect(guide.getByRole('heading', { name: 'Find credentials and the flows that use them' })).toBeVisible()
  await expect(guide.getByRole('heading', { name: 'Check where secrets are stored' })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(help).toBeFocused()

  await versions.publishFlow({
    flowId: first.id, expectedDraftVersion: removal.flow.draftVersion, expectedPublishedVersion: first.draftVersion,
  }, options)
  await page.goto('/credentials?usage=unused')
  await expect(localRow).toContainText('No flow references')
  await expect(externalRow).toContainText('No flow references')
  await saveFlow('Inventory reference added after viewing', externalId)
  await externalRow.getByRole('button', { name: 'Actions for credential Inventory external' }).click()
  await page.getByRole('menuitem', { name: 'Delete', exact: true }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete credential' }).click()
  const inUse = page.getByRole('alertdialog', { name: 'This credential is in use' })
  await expect(inUse).toBeVisible()
  await inUse.getByRole('button', { name: 'Cancel' }).click()

  const team = createClient(TeamService, transport)
  const editor = { email: 'credential-inventory-editor@example.test', password: 'inventory-fixture-password' }
  const invite = await team.invite({ email: editor.email, role: 'editor' }, options)
  await team.redeemInvitation({ token: invite.token, displayName: 'Inventory editor', password: editor.password })
  const context = await browser.newContext({ baseURL })
  try {
    const editorPage = await context.newPage()
    await signIn(editorPage, editor)
    await editorPage.getByRole('button', { name: 'HTTP Bearer', exact: true }).click()
    await expect(editorPage.getByRole('button', { name: 'New credential' })).toBeHidden()
    await expect(editorPage.getByRole('button', { name: 'Actions for credential Inventory external' })).toBeHidden()
    await editorPage.getByRole('button', { name: '1 flow using Inventory external' }).click()
    await expect(editorPage.getByRole('link', { name: 'Inventory reference added after viewing' })).toBeVisible()
  } finally {
    await context.close()
  }
})
