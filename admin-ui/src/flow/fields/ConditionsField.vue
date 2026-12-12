<script setup lang="ts">
import { shallowRef, toRaw, watch } from 'vue'

import FilterBuilder from '@/components/FilterBuilder.vue'
import { isFilterRecord, type FilterGroup } from '@/components/filterBuilder'
import ExpressionModeField from './ExpressionModeField.vue'
import { type ConditionGroup, OPERATORS, isUnary, newCondition } from './operators'

defineProps<{ inputId: string; nodeId: string; runId?: string; readonly?: boolean }>()
const model = defineModel<ConditionGroup>()
const tree = shallowRef<FilterGroup>()
const initial = newCondition()
const defaults = { field: initial.left, operator: initial.operator, operands: initial.right }
let lastEmitted: ConditionGroup | undefined
let loaded = 0

function read(value: unknown, id: string, depth = 1): FilterGroup | undefined {
  if (!isFilterRecord(value) || depth > 4) return
  const { combinator = 'and', conditions = [] } = value
  if ((combinator !== 'and' && combinator !== 'or') || !Array.isArray(conditions)) return
  const children: FilterGroup['children'] = []
  for (const [index, condition] of conditions.entries()) {
    if (!isFilterRecord(condition)) return
    const childId = `${id}-${index}`
    if ('conditions' in condition || 'combinator' in condition) {
      if ('operator' in condition || !('combinator' in condition) || !('conditions' in condition)) return
      const child = read(condition, childId, depth + 1)
      if (!child) return
      children.push(child)
    } else {
      const { left = '', operator, right = '' } = condition
      if (typeof left !== 'string' || typeof operator !== 'string' || typeof right !== 'string') return
      children.push({ id: childId, kind: 'condition', field: left, operator, operands: right })
    }
  }
  return { id, kind: 'group', combinator, children }
}

function write(group: FilterGroup): ConditionGroup {
  return {
    combinator: group.combinator,
    conditions: group.children.map((entry) => entry.kind === 'group' ? write(entry) : {
      left: entry.field ?? '',
      operator: entry.operator ?? '',
      right: typeof entry.operands === 'string' ? entry.operands : '',
    }),
  }
}

watch(model, (value) => {
  if (tree.value && toRaw(value) === lastEmitted) return
  tree.value = read(value === undefined ? {} : value, `loaded-${++loaded}`)
}, { immediate: true })

function set(group: FilterGroup) {
  tree.value = group
  lastEmitted = write(group)
  model.value = lastEmitted
}
</script>

<template>
  <FilterBuilder
    v-if="tree"
    :key="tree.id"
    :model-value="tree"
    title="Conditions"
    :fields="[]"
    :operators="() => OPERATORS"
    :defaults="defaults"
    :limits="{ conditions: tree.children.some((entry) => entry.kind === 'group') ? 64 : Infinity, groups: 16, depth: 4 }"
    :readonly="readonly"
    keep-operands-on-operator-change
    @update:model-value="set"
  >
    <template #field="{ condition, label, update }">
      <ExpressionModeField
        :model-value="condition.field"
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${inputId}-${condition.id}-left`"
        :label="`${label} left value`"
        placeholder="Left value"
        :readonly="readonly"
        @update:model-value="update(String($event))"
      />
    </template>
    <template #operands="{ condition, label, update }">
      <p
        v-if="!OPERATORS.some(({ value }) => value === condition.operator)"
        role="alert"
        class="text-xs text-destructive"
      >
        Choose a condition operator.
      </p>
      <ExpressionModeField
        v-else-if="condition.operator && !isUnary(condition.operator)"
        :model-value="condition.operands"
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${inputId}-${condition.id}-right`"
        :label="`${label} right value`"
        placeholder="Right value"
        :readonly="readonly"
        @update:model-value="update(String($event))"
      />
    </template>
  </FilterBuilder>
  <p
    v-else
    role="alert"
    class="text-sm text-destructive"
  >
    These conditions could not be opened. Open the node’s JSON to repair them.
  </p>
</template>
