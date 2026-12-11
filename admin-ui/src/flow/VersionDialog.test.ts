import { create } from '@bufbuild/protobuf'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { afterEach, expect, test, vi } from 'vitest'

import { versionClient } from '@/api/client'
import { CompareVersionsResponseSchema, ListVersionsResponseSchema } from '@/gen/rustmation/v1/version_pb'

import VersionDialog from './VersionDialog.vue'

vi.mock('@/api/client', () => ({
  versionClient: { compareVersions: vi.fn(), listVersions: vi.fn() },
  errorMessage: (error: Error) => error.message,
}))

enableAutoUnmount(afterEach)

const position = { field: 'position', beforeJson: '{"x":0,"y":0}', afterJson: '{"x":20,"y":10}' }

async function openDialog(mode: 'publish' | 'history') {
  const dialog = mount(VersionDialog, {
    props: { open: false, mode, canRestore: true, flowId: 'flow', draftVersion: 2n, publishedVersion: 1n },
    global: {
      renderStubDefaultSlot: true,
      stubs: { DialogContent: true, SimpleSelect: true },
    },
  })
  await dialog.setProps({ open: true })
  await flushPromises()
  return dialog
}

test('a layout-only draft has no changes to review and can still be published', async () => {
  vi.mocked(versionClient.compareVersions).mockResolvedValueOnce(create(CompareVersionsResponseSchema, {
    changedNodes: [{ nodeId: 'moved', fields: [position] }],
  }))

  const dialog = await openDialog('publish')
  const diff = dialog.get('[aria-label="Version diff"]')
  expect(diff.text()).toContain('No changes to review.')
  expect(diff.find('details').exists()).toBe(false)
  const confirm = dialog.get('button:last-child')
  expect(confirm.text()).toBe('Confirm publish')
  expect(confirm.attributes('disabled')).toBeUndefined()
})

test.each(['publish', 'history'] as const)('%s review keeps node configuration changes', async (mode) => {
  vi.mocked(versionClient.listVersions).mockResolvedValue(create(ListVersionsResponseSchema, {
    versions: [{ version: 1n }],
  }))
  vi.mocked(versionClient.compareVersions).mockResolvedValueOnce(create(CompareVersionsResponseSchema, {
    changedNodes: [{
      nodeId: 'edited',
      fields: [position, { field: 'config.position', beforeJson: '1', afterJson: '2' }],
    }],
  }))

  const dialog = await openDialog(mode)
  const diff = dialog.get('[aria-label="Version diff"]')
  expect(diff.findAll('dt').map((field) => field.text())).toEqual(
    mode === 'publish' ? ['config.position'] : ['position', 'config.position'],
  )
})
