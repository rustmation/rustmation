import { create } from '@bufbuild/protobuf'
import { flushPromises, mount } from '@vue/test-utils'
import { expect, it, vi } from 'vitest'

import { credentialClient } from '@/api/client'
import {
  BeginDatabaseCatalogResponseSchema,
  type GetDatabaseCatalogResponse,
  GetDatabaseCatalogResponseSchema,
} from '@/gen/rustmation/v1/credential_pb'

import DatabaseCatalogPicker from './DatabaseCatalogPicker.vue'

vi.mock('@/api/client', () => ({
  credentialClient: { beginDatabaseCatalog: vi.fn(), getDatabaseCatalog: vi.fn() },
  errorMessage: (error: Error) => error.message,
}))

it('ignores a catalog page from the previous schema and preserves manual entry', async () => {
  const begin = vi.mocked(credentialClient.beginDatabaseCatalog)
  begin.mockResolvedValue(create(BeginDatabaseCatalogResponseSchema, { jobId: 'old-job' }))
  let resolvePage: (page: GetDatabaseCatalogResponse) => void = () => { throw new Error('Lookup did not start') }
  const page = new Promise<GetDatabaseCatalogResponse>((resolve) => { resolvePage = resolve })
  vi.mocked(credentialClient.getDatabaseCatalog).mockImplementation(() => page)
  const picker = mount(DatabaseCatalogPicker, {
    props: { credential: 'credential', namespace: 'old', label: 'Table', modelValue: 'manually entered' },
  })
  await picker.get('button[aria-label="Browse table"]').trigger('click')
  await flushPromises()
  expect(begin.mock.calls[0]?.[0]).toMatchObject({ namespace: 'old' })
  await picker.setProps({ namespace: 'new' })
  expect(begin.mock.calls[0]?.[1]?.signal?.aborted).toBe(true)
  resolvePage(create(GetDatabaseCatalogResponseSchema, { status: 'succeeded', names: ['old-table'] }))
  await flushPromises()
  expect(picker.find('button[aria-label="Choose table"]').exists()).toBe(false)
  expect(picker.get('input').element.value).toBe('manually entered')
  picker.unmount()
})
