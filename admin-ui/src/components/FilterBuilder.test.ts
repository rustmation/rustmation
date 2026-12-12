import { enableAutoUnmount, mount } from '@vue/test-utils'
import { afterEach, expect, it } from 'vitest'
import { defineComponent, h, ref } from 'vue'

import FilterBuilder from './FilterBuilder.vue'
import type { FilterGroup, FilterOperandsSlot } from './filterBuilder'

enableAutoUnmount(afterEach)

it('edits a nested group with a literal-only field adapter', async () => {
  const tree = ref<FilterGroup>({
    id: 'root', kind: 'group', combinator: 'and',
    children: [{ id: 'first', kind: 'group', combinator: 'and', children: [
      { id: 'test', kind: 'condition', field: 'name', operator: 'equals', operands: 'old' },
    ] }],
  })
  const wrapper = mount(defineComponent({
    setup() {
      return () => h(FilterBuilder, {
        modelValue: tree.value,
        'onUpdate:modelValue': (value: FilterGroup) => { tree.value = value },
        fields: [{ value: 'name', label: 'Name' }],
        operators: () => [{ value: 'equals', label: 'Equals' }],
        limits: { conditions: 2, groups: 2, depth: 2 },
      }, {
        operands: ({ condition, label, update }: FilterOperandsSlot) => h('input', {
          'aria-label': label,
          value: typeof condition.operands === 'string' ? condition.operands : '',
          onInput: (event: Event) => {
            if (event.target instanceof HTMLInputElement) update(event.target.value)
          },
        }),
      })
    },
  }))
  const heading = wrapper.findAll('h3').find((candidate) => candidate.text() === 'Filter group 1')
  if (!heading) throw new Error('Expected the nested group heading')
  const nested = wrapper.get(`[aria-labelledby="${heading.attributes('id')}"]`)
  await nested.get('input').setValue('Maya')
  const any = nested.findAll('button').find((button) => button.text() === 'Any (OR)')
  if (!any) throw new Error('Expected the Any (OR) button')
  await any.trigger('click')
  expect(tree.value.children[0]).toMatchObject({
    combinator: 'or', children: [{ field: 'name', operator: 'equals', operands: 'Maya' }],
  })
  const add = nested.findAll('button').find((button) => button.text() === 'Add condition')
  if (!add) throw new Error('Expected the Add condition button')
  await add.trigger('click')
  expect(add.attributes()).toHaveProperty('disabled')
  expect(tree.value.children[0]).toMatchObject({ children: [{ id: 'test' }, { kind: 'condition' }] })
  await nested.get('[aria-label="Remove filter group 1"]').trigger('click')
  expect(tree.value.children).toEqual([])
})
