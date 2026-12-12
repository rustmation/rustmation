import { create } from '@bufbuild/protobuf'
import { enableAutoUnmount, flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter, RouterView } from 'vue-router'

import { flowClient } from '@/api/client'
import { UserSchema } from '@/gen/wormation/v1/auth_pb'
import { GetFlowListViewsResponseSchema, ListFlowFoldersResponseSchema, ListFlowsResponseSchema } from '@/gen/wormation/v1/flow_pb'
import { useAuthStore } from '@/stores/auth'

import FlowList from './FlowList.vue'

vi.mock('@/api/client', () => ({
  flowClient: { getFlowListViews: vi.fn(), listFlowFolders: vi.fn(), listFlows: vi.fn() },
}))

enableAutoUnmount(afterEach)

beforeEach(() => {
  localStorage.clear()
  vi.mocked(flowClient.getFlowListViews).mockResolvedValue(create(GetFlowListViewsResponseSchema))
  vi.mocked(flowClient.listFlowFolders).mockResolvedValue(create(ListFlowFoldersResponseSchema, {
    folders: [
      { id: 'sales', name: 'Sales', hasContents: true },
      { id: 'orders', parentId: 'sales', name: 'Orders', hasContents: true },
    ],
  }))
  vi.mocked(flowClient.listFlows).mockImplementation(async ({ filters }) => {
    const orderFlow = { id: 'process-order', folderId: 'orders', name: 'Process order' }
    return create(ListFlowsResponseSchema, {
      flows: filters?.search ? [orderFlow] : [orderFlow, { id: 'send-email', name: 'Send email' }],
    })
  })
})

async function openFlows(path = '/flows', role = 'viewer') {
  const pinia = createPinia()
  useAuthStore(pinia).user = create(UserSchema, { id: 'user', tenantId: 'tenant', role })
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/flows', name: 'flows', component: FlowList },
      { path: '/flows/archive', name: 'flow-archive', component: { render: () => null } },
      { path: '/flows/health', name: 'flow-health', component: { render: () => null } },
      { path: '/flows/:id', component: { render: () => null } },
    ],
  })
  await router.push(path)
  const view = mount(RouterView, { global: { plugins: [pinia, router] } })
  await flushPromises()
  return { view, router }
}

function folderButton(view: VueWrapper, name: string) {
  const button = view.findAll('tbody button[aria-expanded]').find((button) => button.text() === name)
  if (!button) throw new Error(`Missing folder button: ${name}`)
  return button
}

it('starts collapsed and remembers opened and closed folders after navigation', async () => {
  const { view, router } = await openFlows()
  expect(folderButton(view, 'Sales').attributes('aria-expanded')).toBe('false')
  expect(folderButton(view, 'Unfiled').attributes('aria-expanded')).toBe('false')
  expect(view.text()).not.toContain('Orders')
  expect(view.text()).not.toContain('Send email')

  await folderButton(view, 'Sales').trigger('click')
  await folderButton(view, 'Orders').trigger('click')
  await router.push('/flows/process-order')
  await router.push('/flows')
  await flushPromises()
  const link = view.get('a[href="/flows/process-order"]')
  expect(link.text()).toBe('Process order')
  expect(link.get('svg.lucide-workflow').attributes('aria-hidden')).toBe('true')
  expect(folderButton(view, 'Unfiled').attributes('aria-expanded')).toBe('false')

  await folderButton(view, 'Orders').trigger('click')
  await router.push('/flows/process-order')
  await router.push('/flows')
  await flushPromises()
  expect(folderButton(view, 'Sales').attributes('aria-expanded')).toBe('true')
  expect(folderButton(view, 'Orders').attributes('aria-expanded')).toBe('false')
})

it('reveals search results without remembering the folders opened by search', async () => {
  const { view, router } = await openFlows('/flows?q=order')
  expect(view.get('a[href="/flows/process-order"]').text()).toBe('Process order')

  await router.push('/flows')
  await flushPromises()
  expect(folderButton(view, 'Sales').attributes('aria-expanded')).toBe('false')
  expect(view.find('a[href="/flows/process-order"]').exists()).toBe(false)
})

it('selects only visible flow rows and drops selection when those rows are hidden', async () => {
  const { view, router } = await openFlows('/flows', 'editor')
  const header = view.get<HTMLInputElement>('input[aria-label="Select all visible flows"]')
  expect(header.element.disabled).toBe(true)

  await folderButton(view, 'Unfiled').trigger('click')
  await header.setValue(true)
  expect(view.text()).toContain('1 selected')
  expect(view.find('input[aria-label="Select flow Process order"]').exists()).toBe(false)

  await folderButton(view, 'Unfiled').trigger('click')
  expect(view.text()).not.toContain('1 selected')
  expect(header.element.checked).toBe(false)
  expect(header.element.disabled).toBe(true)

  await router.push('/flows?view=flat')
  await header.setValue(true)
  expect(view.text()).toContain('2 selected')
  await router.push('/flows?view=flat&q=order')
  await flushPromises()
  expect(header.element.checked).toBe(false)
  expect(view.text()).not.toContain('selected')
})

it('does not present flow selection or Flow health to readers', async () => {
  const { view } = await openFlows('/flows?view=flat')
  expect(view.findAll('tbody a')).toHaveLength(2)
  expect(view.findAll('tbody a > svg.lucide-workflow[aria-hidden="true"]')).toHaveLength(2)
  expect(view.find('[aria-label="Select all visible flows"]').exists()).toBe(false)
  expect(view.find('a[href="/flows/health"]').exists()).toBe(false)
})
