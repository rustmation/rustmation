<script setup lang="ts">
import { ArrowDown, ArrowUp, Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { allowMapping, insertMapping } from '../dataMapping'
import type { Config } from '../schema'
import DatabaseCatalogPicker from './DatabaseCatalogPicker.vue'
import ExpressionButton from './ExpressionButton.vue'

const props = defineProps<{
  config: Config
  credential?: string
  namespace?: string
  relation?: string
  nodeId: string
  runId?: string
  readonly?: boolean
}>()
const emit = defineEmits<{ change: [Partial<Config>] }>()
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
const matches = [{ value: 'all', label: 'Match all' }, { value: 'any', label: 'Match any' }]
const directions = [{ value: 'asc', label: 'Ascending' }, { value: 'desc', label: 'Descending' }]
type Filter = { column: string; operator: string; value?: unknown }
type Sort = { column: string; direction: string }

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function isFilter(value: unknown): value is Filter {
  return isRecord(value) && typeof value.column === 'string' && typeof value.operator === 'string'
}

function isSort(value: unknown): value is Sort {
  return isRecord(value) && typeof value.column === 'string' && typeof value.direction === 'string'
}

const columns = computed(() => Array.isArray(props.config.columns)
  ? props.config.columns.filter((value): value is string => typeof value === 'string') : [])
const filters = computed(() => Array.isArray(props.config.filters) ? props.config.filters.filter(isFilter) : [])
const sort = computed(() => Array.isArray(props.config.sort) ? props.config.sort.filter(isSort) : [])
const browse = computed(() => props.namespace && props.relation ? props.credential : undefined)
const offset = computed(() => typeof props.config.offset === 'string' || typeof props.config.offset === 'number'
  ? String(props.config.offset) : '')

function changeRow<T>(field: string, rows: T[], index: number, row: T) {
  emit('change', { [field]: rows.map((previous, i) => i === index ? row : previous) })
}

function removeRow<T>(field: string, rows: T[], index: number) {
  emit('change', { [field]: rows.filter((_, i) => i !== index) })
}

function moveSort(index: number, direction: number) {
  const rows = [...sort.value]
  const row = rows[index]
  const target = rows[index + direction]
  if (!row || !target) return
  rows[index] = target
  rows[index + direction] = row
  emit('change', { sort: rows })
}

function valueText(value: unknown): string {
  if (value === undefined) return ''
  if (typeof value === 'string' && value.includes('{{')) return value
  return JSON.stringify(value) ?? ''
}

function setFilterValue(index: number, filter: Filter, text: string) {
  let value: unknown = text
  try { value = JSON.parse(text) } catch { /* Plain text and expressions are valid filter values. */ }
  changeRow('filters', filters.value, index, { ...filter, value })
}

function commitFilterValue(index: number, filter: Filter, event: Event) {
  if (event.target instanceof HTMLInputElement) setFilterValue(index, filter, event.target.value)
}

function map(event: DragEvent, current: string, apply: (text: string) => void) {
  const mapped = insertMapping(event, current, !props.readonly)
  if (mapped !== undefined) apply(mapped)
}
</script>

<template>
  <div class="grid gap-3">
    <fieldset class="grid gap-1">
      <legend class="mb-1 text-sm font-medium">
        Columns
      </legend>
      <p
        v-if="!columns.length"
        class="text-xs text-muted-foreground"
      >
        All columns
      </p>
      <div
        v-for="(column, i) in columns"
        :key="i"
        class="flex items-start gap-1"
      >
        <DatabaseCatalogPicker
          class="flex-1"
          label="Column"
          :model-value="column"
          :credential="browse"
          :namespace="namespace"
          :relation="relation"
          :readonly="readonly"
          @update:model-value="changeRow('columns', columns, i, $event ?? '')"
        />
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Remove column"
          @click="removeRow('columns', columns, i)"
        >
          <X />
        </Button>
      </div>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        class="justify-self-start"
        @click="emit('change', { columns: [...columns, ''] })"
      >
        <Plus /> Add column
      </Button>
    </fieldset>

    <fieldset class="grid gap-2">
      <legend class="mb-1 text-sm font-medium">
        Filters
      </legend>
      <SimpleSelect
        v-if="filters.length > 1"
        aria-label="Match filters"
        :model-value="config.filterMatch === 'any' ? 'any' : 'all'"
        :options="matches"
        @update:model-value="emit('change', { filterMatch: $event })"
      />
      <div
        v-for="(filter, i) in filters"
        :key="i"
        class="grid gap-1 rounded-md border p-2"
      >
        <div class="flex items-start gap-1">
          <DatabaseCatalogPicker
            class="flex-1"
            label="Filter column"
            :model-value="filter.column"
            :credential="browse"
            :namespace="namespace"
            :relation="relation"
            :readonly="readonly"
            @update:model-value="changeRow('filters', filters, i, { ...filter, column: $event ?? '' })"
          />
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Remove filter"
            @click="removeRow('filters', filters, i)"
          >
            <X />
          </Button>
        </div>
        <SimpleSelect
          aria-label="Filter operator"
          :model-value="filter.operator"
          :options="operators"
          @update:model-value="changeRow('filters', filters, i, { ...filter, operator: $event ?? 'eq' })"
        />
        <div
          v-if="filter.operator !== 'isNull' && filter.operator !== 'isNotNull'"
          class="flex items-center gap-1"
        >
          <Input
            aria-label="Filter value"
            :model-value="valueText(filter.value)"
            :placeholder="filter.operator === 'in' ? '[1, 2, 3] or expression' : 'Value or expression'"
            class="h-8"
            @change="commitFilterValue(i, filter, $event)"
            @dragover="allowMapping($event, !readonly)"
            @drop="map($event, valueText(filter.value), (text) => setFilterValue(i, filter, text))"
          />
          <ExpressionButton
            v-if="!readonly"
            :node-id="nodeId"
            :run-id="runId"
            :value="valueText(filter.value)"
            @apply="setFilterValue(i, filter, $event)"
          />
        </div>
      </div>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        class="justify-self-start"
        @click="emit('change', { filters: [...filters, { column: '', operator: 'eq', value: '' }] })"
      >
        <Plus /> Add filter
      </Button>
    </fieldset>

    <fieldset class="grid gap-2">
      <legend class="mb-1 text-sm font-medium">
        Sort order
      </legend>
      <div
        v-for="(entry, i) in sort"
        :key="i"
        class="grid gap-1 rounded-md border p-2"
      >
        <DatabaseCatalogPicker
          label="Sort column"
          :model-value="entry.column"
          :credential="browse"
          :namespace="namespace"
          :relation="relation"
          :readonly="readonly"
          @update:model-value="changeRow('sort', sort, i, { ...entry, column: $event ?? '' })"
        />
        <div class="flex items-center gap-1">
          <SimpleSelect
            aria-label="Sort direction"
            :model-value="entry.direction"
            :options="directions"
            @update:model-value="changeRow('sort', sort, i, { ...entry, direction: $event ?? 'asc' })"
          />
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Move sort column up"
            :disabled="i === 0"
            @click="moveSort(i, -1)"
          >
            <ArrowUp />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Move sort column down"
            :disabled="i === sort.length - 1"
            @click="moveSort(i, 1)"
          >
            <ArrowDown />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Remove sort column"
            @click="removeRow('sort', sort, i)"
          >
            <X />
          </Button>
        </div>
      </div>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        class="justify-self-start"
        @click="emit('change', { sort: [...sort, { column: '', direction: 'asc' }] })"
      >
        <Plus /> Add sort column
      </Button>
    </fieldset>

    <div class="grid gap-1">
      <label
        :for="`${nodeId}-database-limit`"
        class="text-sm font-medium"
      >Row limit</label>
      <Input
        :id="`${nodeId}-database-limit`"
        type="number"
        min="1"
        max="1000"
        :model-value="typeof config.limit === 'number' ? config.limit : 100"
        class="h-8"
        @update:model-value="emit('change', { limit: $event === '' ? undefined : Number($event) })"
      />
    </div>
    <label class="flex items-center gap-2 text-sm">
      <Switch
        :model-value="config.pagination === true"
        @update:model-value="emit('change', { pagination: $event })"
      />
      Paginate results
    </label>
    <template v-if="config.pagination === true">
      <div class="grid gap-1">
        <label
          :for="`${nodeId}-database-offset`"
          class="text-sm font-medium"
        >Offset</label>
        <div class="flex items-center gap-1">
          <Input
            :id="`${nodeId}-database-offset`"
            :model-value="offset"
            placeholder="0 or expression"
            class="h-8"
            @update:model-value="emit('change', { offset: String($event) })"
            @dragover="allowMapping($event, !readonly)"
            @drop="map($event, offset, (text) => emit('change', { offset: text }))"
          />
          <ExpressionButton
            v-if="!readonly"
            :node-id="nodeId"
            :run-id="runId"
            :value="offset"
            @apply="emit('change', { offset: $event })"
          />
        </div>
      </div>
      <p class="text-xs text-muted-foreground">
        The primary key is added to the sort for stable pages. For a table or view without a primary key, use a unique sort.
      </p>
      <label
        v-if="sort.length"
        class="flex items-center gap-2 text-sm"
      >
        <Switch
          :model-value="config.uniqueSort === true"
          @update:model-value="emit('change', { uniqueSort: $event })"
        />
        The sort columns uniquely identify each row
      </label>
    </template>
  </div>
</template>
