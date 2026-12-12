<script setup lang="ts">
import { computed, shallowRef, toRaw, watch } from 'vue'

import FilterBuilder from '@/components/FilterBuilder.vue'
import { isFilterRecord, type FilterGroup } from '@/components/filterBuilder'
import { Input } from '@/components/ui/input'
import { type Config, parameterExpression } from '../schema'
import DatabaseCatalogPicker from './DatabaseCatalogPicker.vue'
import ExpressionModeField from './ExpressionModeField.vue'

const props = defineProps<{
  config: Config; nodeId: string; runId?: string; readonly?: boolean
  credential?: string; namespace?: string; relation?: string
}>()
const emit = defineEmits<{ change: [Partial<Config>]; binding: [name: string, value?: string] }>()
const operators = [
  { value: 'eq', label: 'Equals' },
  { value: 'ne', label: 'Does not equal' },
  { value: 'lt', label: 'Less than' },
  { value: 'lte', label: 'Less than or equal' },
  { value: 'gt', label: 'Greater than' },
  { value: 'gte', label: 'Greater than or equal' },
  { value: 'in', label: 'In list' },
  { value: 'isNull', label: 'Is null' },
  { value: 'isNotNull', label: 'Is not null' },
]
const defaults = { field: '', operator: 'eq', operands: '' }
const limits = { conditions: 64, groups: 16, depth: 4 }
const tree = shallowRef<FilterGroup>()
const filtersBinding = computed(() => parameterExpression(props.config, 'filters'))
const matchBinding = computed(() => parameterExpression(props.config, 'filterMatch'))
const showMatch = computed(() => !props.config.filters || Array.isArray(props.config.filters)
  || filtersBinding.value !== undefined || matchBinding.value !== undefined)
let lastEmitted: Partial<Config> | undefined
let loaded = 0

function read(value: unknown, id: string, depth = 1, flat = false): FilterGroup | undefined {
  if (!isFilterRecord(value) || depth > limits.depth || Object.keys(value).length !== 2) return
  const { combinator, children: entries } = value
  if ((combinator !== 'and' && combinator !== 'or') || !Array.isArray(entries)) return
  const children: FilterGroup['children'] = []
  for (const [index, entry] of entries.entries()) {
    if (!isFilterRecord(entry)) return
    const childId = `${id}-${index}`
    if ('combinator' in entry || 'children' in entry) {
      if (flat) return
      const group = read(entry, childId, depth + 1)
      if (!group) return
      children.push(group)
    } else {
      if (typeof entry.column !== 'string' || typeof entry.operator !== 'string') return
      children.push({ kind: 'condition', id: childId, field: entry.column, operator: entry.operator, operands: entry.value })
    }
  }
  return { kind: 'group', id, combinator, children }
}

type StoredCondition = { column: string; operator: string; value?: unknown }
type StoredGroup = { combinator: FilterGroup['combinator']; children: (StoredGroup | StoredCondition)[] }

function write(group: FilterGroup): StoredGroup {
  return {
    combinator: group.combinator,
    children: group.children.map((entry) => entry.kind === 'group' ? write(entry) : {
      column: entry.field ?? '',
      operator: entry.operator ?? '',
      value: entry.operands,
    }),
  }
}

watch([() => props.config.filters, () => props.config.filterMatch], ([filters, match]) => {
  if (tree.value && lastEmitted && toRaw(filters) === lastEmitted.filters && match === lastEmitted.filterMatch) return
  const flat = filters === undefined || Array.isArray(filters)
  const value = flat
    ? { combinator: match === 'any' ? 'or' : 'and', children: filters ?? [] }
    : filters
  tree.value = read(value, `loaded-${++loaded}`, 1, flat)
}, { immediate: true })

function set(group: FilterGroup) {
  const stored = write(group)
  tree.value = group
  lastEmitted = group.children.some((entry) => entry.kind === 'group')
    ? { filters: stored, filterMatch: undefined }
    : { filters: stored.children, filterMatch: group.combinator === 'or' ? 'any' : 'all' }
  emit('change', lastEmitted)
}

function valueText(value: unknown): string {
  if (typeof value === 'string') return value
  return JSON.stringify(value) ?? ''
}

function commitFilterValue(event: Event, update: (value: unknown) => void) {
  if (!(event.target instanceof HTMLInputElement)) return
  const text = event.target.value
  try {
    const value: unknown = JSON.parse(text)
    update(value)
  } catch {
    update(text)
  }
}
</script>

<template>
  <div class="grid gap-2">
    <p class="text-xs text-muted-foreground">
      Select Rows applies these filters in the database. For handwritten queries, use Run SQL and a WHERE clause.
    </p>
    <p
      v-if="showMatch"
      class="text-xs font-medium"
    >
      Match filters
    </p>
    <ExpressionModeField
      v-if="showMatch"
      :node-id="nodeId"
      :run-id="runId"
      :input-id="`${nodeId}-database-filter-match`"
      label="Match filters"
      runtime-type="select"
      :model-value="config.filterMatch === 'any' ? 'any' : 'all'"
      :binding="matchBinding"
      :readonly="readonly"
      @update:binding="emit('binding', 'filterMatch', $event)"
    >
      <template #default>
        <span class="sr-only">Use the filter builder to choose All or Any.</span>
      </template>
    </ExpressionModeField>
    <p
      v-if="matchBinding !== undefined && filtersBinding === undefined
        && tree?.children.some((entry) => entry.kind === 'group')"
      role="alert"
      class="text-xs text-destructive"
    >
      Switch Match filters to Plain to use nested groups.
    </p>
    <p class="text-xs font-medium">
      Filter source
    </p>
    <ExpressionModeField
      :node-id="nodeId"
      :run-id="runId"
      :input-id="`${nodeId}-database-filters`"
      label="Filters"
      runtime-type="array"
      :model-value="Array.isArray(config.filters) ? config.filters : []"
      :binding="filtersBinding"
      :readonly="readonly"
      @update:binding="emit('binding', 'filters', $event)"
    >
      <FilterBuilder
        v-if="tree"
        :key="tree.id"
        :model-value="tree"
        :fields="[]"
        :operators="() => operators"
        :defaults="defaults"
        :limits="limits"
        :readonly="readonly"
        :bound-combinator="matchBinding"
        keep-operands-on-operator-change
        @update:model-value="set"
      >
        <template #field="{ condition, label, update }">
          <DatabaseCatalogPicker
            :input-id="`${nodeId}-filter-${condition.id}-column`"
            :label="`${label} column`"
            :model-value="condition.field"
            :credential="credential"
            :namespace="namespace"
            :relation="relation"
            :readonly="readonly"
            @update:model-value="update($event ?? '')"
          />
        </template>
        <template #operands="{ condition, label, update }">
          <p
            v-if="!condition.field || !operators.some(({ value }) => value === condition.operator)"
            role="alert"
            class="text-xs text-destructive"
          >
            {{ !condition.field ? 'Select or enter a column.' : 'Choose a filter operator.' }}
          </p>
          <ExpressionModeField
            v-if="condition.operator !== 'isNull' && condition.operator !== 'isNotNull'"
            :node-id="nodeId"
            :run-id="runId"
            :input-id="`${nodeId}-filter-${condition.id}-value`"
            :model-value="condition.operands"
            :label="`${label} value`"
            :readonly="readonly"
            @update:model-value="update"
          >
            <template #default="{ value, update: updateValue }">
              <Input
                :id="`${nodeId}-filter-${condition.id}-value`"
                :aria-label="`${label} value`"
                :model-value="valueText(value)"
                :placeholder="condition.operator === 'in' ? '[1, 2, 3]' : 'Value'"
                :readonly="readonly"
                class="h-8"
                @change="commitFilterValue($event, updateValue)"
              />
            </template>
          </ExpressionModeField>
        </template>
      </FilterBuilder>
      <p
        v-else
        role="alert"
        class="text-sm text-destructive"
      >
        These filters could not be opened. Open the node’s JSON to repair them.
      </p>
    </ExpressionModeField>
  </div>
</template>
