import { create } from '@bufbuild/protobuf'
import { flushPromises, mount } from '@vue/test-utils'
import { expect, test, vi } from 'vitest'

import { credentialClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { ModelListPurpose, WatchCredentialJobResponseSchema } from '@/gen/rustmation/v1/credential_pb'

import AiModelField from './AiModelField.vue'

vi.mock('@/api/client', () => ({
  credentialClient: { beginModelList: vi.fn(), watchCredentialJob: vi.fn() },
  errorMessage: (error: Error) => error.message,
}))

test('model discovery follows the editor purpose and keeps manual entry available', async () => {
  const begin = vi.mocked(credentialClient.beginModelList)
  begin.mockResolvedValueOnce({ $typeName: 'rustmation.v1.BeginModelListResponse', jobId: 'chat' })
  begin.mockResolvedValueOnce({ $typeName: 'rustmation.v1.BeginModelListResponse', jobId: 'embed' })
  vi.mocked(credentialClient.watchCredentialJob).mockImplementation(async function* ({ jobId }) {
    const job = jobId === 'chat'
      ? { status: 'succeeded', models: ['dynamic/support'] }
      : { status: 'failed', error: 'Catalogue unavailable' }
    yield create(WatchCredentialJobResponseSchema, { job })
  })

  const field = mount(AiModelField, {
    props: { inputId: 'model', credential: 'gateway-id', purpose: ModelListPurpose.CHAT },
    global: { stubs: { SimpleSelect: true } },
  })
  await field.get('button').trigger('click')
  await flushPromises()
  expect(begin.mock.calls[0]?.[0]).toEqual({ id: 'gateway-id', purpose: ModelListPurpose.CHAT })
  expect(field.getComponent(SimpleSelect).props('options')).toEqual([
    { value: 'dynamic/support', label: 'dynamic/support' },
  ])

  await field.setProps({ purpose: ModelListPurpose.EMBEDDING })
  expect(begin.mock.calls[0]?.[1]?.signal?.aborted).toBe(true)
  expect(field.findComponent(SimpleSelect).exists()).toBe(false)
  await field.get('button').trigger('click')
  await flushPromises()
  expect(begin.mock.calls[1]?.[0]).toEqual({ id: 'gateway-id', purpose: ModelListPurpose.EMBEDDING })
  expect(field.text()).toContain('Catalogue unavailable')
  await field.get('input').setValue('vendor/embed-v1')
  expect(field.emitted('update:modelValue')).toEqual([['vendor/embed-v1']])
  field.unmount()
})
