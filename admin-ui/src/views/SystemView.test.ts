import { create } from '@bufbuild/protobuf'
import { flushPromises, mount } from '@vue/test-utils'
import { expect, it, vi } from 'vitest'

import { systemClient } from '@/api/client'
import { GetSystemStatusResponseSchema } from '@/gen/rustmation/v1/system_pb'

import SystemView from './SystemView.vue'

vi.mock('@/api/client', () => ({
  systemClient: { getSystemStatus: vi.fn() },
  errorMessage: (error: Error) => error.message,
}))

it('explains which worker credential checks need attention', async () => {
  vi.mocked(systemClient.getSystemStatus).mockResolvedValue(create(GetSystemStatusResponseSchema, {
    configuration: {
      serverCredentialKeyConfigured: true,
      onlineWorkers: 4n,
      workersMissingCredentialKey: 1n,
      workersMismatchedCredentialKey: 2n,
      workersWithoutCredentialKeyReport: 1n,
    },
  }))
  const view = mount(SystemView, { global: { stubs: { RouterLink: true } } })
  await flushPromises()
  expect(view.text()).toContain('1 online worker has no credential private key')
  expect(view.text()).toContain('RUSTMATION_CREDENTIALS_PRIVATE_KEY_FILE')
  expect(view.text()).toContain('2 online workers have a mismatched credential key')
  expect(view.text()).toContain('1 online worker hasn’t reported credential key status')
  expect(view.text()).not.toContain('All online workers report a credential key')
  view.unmount()
})
