<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { errorMessage, tableClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type { Config } from '@/flow/schema'
import type { InternalTable, InternalTableSchema } from '@/gen/wormation/v1/table_pb'
import { useAuthStore } from '@/stores/auth'
import TableNodeValue from '@/tables/TableNodeValue.vue'
import { filterOptions, filterTakesValue, Op } from '@/tables/values'

const model = defineModel<Config>({ required: true })
const auth = useAuthStore()
const tables = ref<InternalTable[]>([])
const schema = ref<InternalTableSchema>()
const listError = ref('')
const schemaError = ref('')
const operations = [
  { value: 'list', label: 'List rows' }, { value: 'get', label: 'Get row' },
  { value: 'create', label: 'Create row' }, { value: 'update', label: 'Update row' },
  { value: 'delete', label: 'Delete row' },
]
const modes = [{ value: 'omit', label: 'Leave alone' }, { value: 'set', label: 'Set value' }, { value: 'clear', label: 'Clear value' }]
const operators = new Map<number, string>([
  [Op.EMPTY, 'empty'], [Op.NOT_EMPTY, 'not_empty'], [Op.IS_TRUE, 'is_true'],
  [Op.IS_FALSE, 'is_false'], [Op.EQUAL, 'equal'], [Op.CONTAINS, 'contains'],
  [Op.LESS, 'less'], [Op.GREATER, 'greater'], [Op.RANGE, 'range'],
])
const operatorNumbers = new Map([...operators].map(([number, operator]) => [operator, number]))
const operation = computed(() => typeof model.value.operation === 'string' ? model.value.operation : 'list')
const tableId = computed(() => typeof model.value.tableId === 'string' ? model.value.tableId : '')
const writes = computed(() => ['create', 'update', 'delete'].includes(operation.value))
const cells = computed(() => record(model.value.values) ? model.value.values : {})
const clear = computed(() => Array.isArray(model.value.clear) ? model.value.clear.filter((id): id is string => typeof id === 'string') : [])
const filters = computed(() => Array.isArray(model.value.filters)
  ? model.value.filters.filter(record).filter((value) => typeof value.column === 'string' && typeof value.operator === 'string')
  : [])
const tableOptions = computed(() => {
  const options = tables.value.map((row) => ({ value: row.id, label: row.name }))
  if (tableId.value && !options.some(({ value }) => value === tableId.value)) options.push({ value: tableId.value, label: 'Unavailable table' })
  return options
})
const missing = computed(() => {
  if (!schema.value) return []
  const known = new Set(schema.value.columns.map((column) => column.id))
  const mapped = [...Object.keys(cells.value), ...clear.value, ...filters.value.map((filter) => String(filter.column))]
  return [...new Set(mapped.filter((column) => !known.has(column)))]
})

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === 'object' && !Array.isArray(value)
}

function set(patch: Config) {
  model.value = { ...model.value, ...patch }
}

function setTable(value?: string) {
  set({ tableId: value, filters: undefined, values: undefined, clear: undefined, cursor: undefined })
}

function setOperation(value?: string) {
  set({ operation: value ?? 'list', filters: undefined, values: undefined, clear: undefined, cursor: undefined })
}

function setCell(id: string, mode: string | undefined, value?: unknown) {
  const next = { ...cells.value }
  const cleared = clear.value.filter((column) => column !== id)
  if (mode === 'set') next[id] = value ?? null
  else delete next[id]
  if (mode === 'clear') cleared.push(id)
  set({ values: next, clear: cleared })
}

function setFilter(column: string, operator: string | undefined, patch: Config = {}) {
  const current = filters.value.find((filter) => filter.column === column)
  const next = filters.value.filter((filter) => filter.column !== column)
  if (operator) next.push({ ...current, column, operator, ...patch })
  set({ filters: next })
}

function filterNumber(column: string): number {
  const operator = filters.value.find((entry) => entry.column === column)?.operator
  return typeof operator === 'string' ? operatorNumbers.get(operator) ?? Op.UNSPECIFIED : Op.UNSPECIFIED
}

function filterValue(column: string, key: 'value' | 'upper') {
  return filters.value.find((entry) => entry.column === column)?.[key]
}

function scalar(value: unknown): string {
  return typeof value === 'string' || typeof value === 'number' ? String(value) : ''
}

function integerField(key: string, value: string | number) {
  const raw = String(value).trim()
  set({ [key]: raw === '' ? undefined : /^\d+$/.test(raw) ? Number(raw) : raw })
}

watch(() => auth.user?.tenantId, async (_, __, onCleanup) => {
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  try {
    const response = await tableClient.listTables({}, { signal: abort.signal })
    if (!abort.signal.aborted) tables.value = response.tables
  } catch (failure) {
    if (!abort.signal.aborted) listError.value = errorMessage(failure)
  }
}, { immediate: true })

watch([tableId, () => auth.user?.tenantId], async ([id], _, onCleanup) => {
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  schema.value = undefined
  schemaError.value = ''
  if (!id) return
  try {
    const response = await tableClient.getTable({ tableId: id }, { signal: abort.signal })
    if (!abort.signal.aborted) schema.value = response.schema
  } catch (failure) {
    if (!abort.signal.aborted) schemaError.value = errorMessage(failure)
  }
}, { immediate: true })
</script>

<template>
  <div class="space-y-3">
    <SimpleSelect
      :model-value="operation"
      :options="operations"
      aria-label="Internal table operation"
      @update:model-value="setOperation"
    />
    <SimpleSelect
      :model-value="tableId || undefined"
      :options="tableOptions"
      placeholder="Select table"
      aria-label="Internal table"
      @update:model-value="setTable"
    />
    <p
      v-if="listError || schemaError"
      role="alert"
      class="text-sm text-destructive"
    >
      {{ listError || schemaError }}
    </p>
    <p
      v-if="writes"
      class="rounded-md border p-2 text-sm"
    >
      Testing this node changes real rows in the selected table.
    </p>
    <div
      v-if="missing.length"
      role="alert"
      class="space-y-1 text-sm text-destructive"
    >
      <p>Some mapped columns no longer exist. Remove those mappings and select the intended columns.</p>
      <Button
        size="sm"
        variant="outline"
        @click="set({ values: Object.fromEntries(Object.entries(cells).filter(([id]) => !missing.includes(id))), clear: clear.filter((id) => !missing.includes(id)), filters: filters.filter((f) => !missing.includes(String(f.column))) })"
      >
        Remove unresolved mappings
      </Button>
    </div>
    <template v-if="operation === 'list'">
      <Input
        :model-value="scalar(model.limit)"
        aria-label="Page size or expression"
        placeholder="Page size (default 50)"
        @update:model-value="integerField('limit', $event)"
      />
      <Input
        :model-value="scalar(model.cursor)"
        aria-label="Page cursor or expression"
        placeholder="Optional cursor or expression"
        @update:model-value="set({ cursor: $event || undefined })"
      />
    </template>
    <template v-if="['get', 'update', 'delete'].includes(operation)">
      <Input
        :model-value="scalar(model.rowId)"
        aria-label="Row ID or expression"
        placeholder="Row UUID or expression"
        @update:model-value="set({ rowId: $event || undefined })"
      />
      <Input
        v-if="operation !== 'get'"
        :model-value="scalar(model.revision)"
        aria-label="Expected revision or expression"
        placeholder="Optional revision or expression"
        @update:model-value="integerField('revision', $event)"
      />
    </template>
    <template v-if="schema && ['list', 'create', 'update'].includes(operation)">
      <div
        v-for="column in schema.columns"
        :key="column.id"
        class="space-y-1 rounded-md border p-2"
      >
        <template v-if="column.spec">
          <div class="flex flex-wrap items-baseline gap-2">
            <span class="text-sm font-medium">{{ column.spec.name }}</span>
            <code class="text-xs text-muted-foreground">{{ column.key }}</code>
          </div>
          <template v-if="operation === 'list'">
            <SimpleSelect
              :model-value="String(filterNumber(column.id))"
              :options="filterOptions(column.spec.kind)"
              :aria-label="`Filter ${column.spec.name}`"
              @update:model-value="setFilter(column.id, operators.get(Number($event)))"
            />
            <TableNodeValue
              v-if="filterTakesValue(filterNumber(column.id))"
              :spec="column.spec"
              :label="`Filter value for ${column.spec.name}`"
              :value="filterValue(column.id, 'value')"
              @change="setFilter(column.id, operators.get(filterNumber(column.id)), { value: $event })"
            />
            <TableNodeValue
              v-if="filterNumber(column.id) === Op.RANGE"
              :spec="column.spec"
              :label="`Upper bound for ${column.spec.name}`"
              :value="filterValue(column.id, 'upper')"
              @change="setFilter(column.id, 'range', { upper: $event })"
            />
          </template>
          <template v-else>
            <SimpleSelect
              :model-value="clear.includes(column.id) ? 'clear' : Object.hasOwn(cells, column.id) ? 'set' : 'omit'"
              :options="modes"
              :aria-label="`Mapping for ${column.spec.name}`"
              @update:model-value="setCell(column.id, $event)"
            />
            <TableNodeValue
              v-if="Object.hasOwn(cells, column.id)"
              :spec="column.spec"
              :label="column.spec.name"
              :value="cells[column.id]"
              @change="setCell(column.id, 'set', $event)"
            />
          </template>
        </template>
      </div>
    </template>
  </div>
</template>
