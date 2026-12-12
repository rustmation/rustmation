<script setup lang="ts">
import { ArrowDown, ArrowUp, Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { type Config, parameterExpression } from '../schema'
import DatabaseCatalogPicker from './DatabaseCatalogPicker.vue'
import ExpressionModeField from './ExpressionModeField.vue'

const props = defineProps<{
  config: Config
  credential?: string
  namespace?: string
  relation?: string
  nodeId: string
  runId?: string
  readonly?: boolean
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

function plainFilterValue(text: string): unknown {
  let value: unknown = text
  try { value = JSON.parse(text) } catch { /* Plain text and expressions are valid filter values. */ }
  return value
}

function commitFilterValue(event: Event, update: (value: unknown) => void) {
  if (event.target instanceof HTMLInputElement) update(plainFilterValue(event.target.value))
}
</script>

<template>
  <div class="grid gap-3">
    <fieldset class="grid gap-1">
      <legend class="mb-1 text-sm font-medium">
        Columns
      </legend>
      <ExpressionModeField
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${nodeId}-database-columns`"
        label="Columns"
        runtime-type="array"
        :model-value="columns"
        :binding="parameterExpression(config, 'columns')"
        :readonly="readonly"
        @update:binding="emit('binding', 'columns', $event)"
      >
        <div class="grid gap-1">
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
        </div>
      </ExpressionModeField>
    </fieldset>

    <fieldset class="grid gap-2">
      <legend class="mb-1 text-sm font-medium">
        Filters
      </legend>
      <ExpressionModeField
        v-if="filters.length > 1 || parameterExpression(config, 'filters') !== undefined"
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${nodeId}-database-filter-match`"
        label="Match filters"
        runtime-type="select"
        :model-value="config.filterMatch === 'any' ? 'any' : 'all'"
        :binding="parameterExpression(config, 'filterMatch')"
        :readonly="readonly"
        @update:binding="emit('binding', 'filterMatch', $event)"
      >
        <SimpleSelect
          :id="`${nodeId}-database-filter-match`"
          aria-label="Match filters"
          :model-value="config.filterMatch === 'any' ? 'any' : 'all'"
          :options="matches"
          @update:model-value="emit('change', { filterMatch: $event })"
        />
      </ExpressionModeField>
      <ExpressionModeField
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${nodeId}-database-filters`"
        label="Filters"
        runtime-type="array"
        :model-value="filters"
        :binding="parameterExpression(config, 'filters')"
        :readonly="readonly"
        @update:binding="emit('binding', 'filters', $event)"
      >
        <div class="grid gap-2">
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
            <template
              v-if="filter.operator !== 'isNull' && filter.operator !== 'isNotNull'"
            >
              <ExpressionModeField
                v-if="!readonly"
                :node-id="nodeId"
                :run-id="runId"
                :input-id="`${nodeId}-database-filter-${i}`"
                :model-value="filter.value"
                label="Filter value"
                @update:model-value="changeRow('filters', filters, i, { ...filter, value: $event })"
              >
                <template #default="{ value, update }">
                  <Input
                    :id="`${nodeId}-database-filter-${i}`"
                    aria-label="Filter value"
                    :model-value="valueText(value)"
                    :placeholder="filter.operator === 'in' ? '[1, 2, 3]' : 'Value'"
                    class="h-8"
                    @change="commitFilterValue($event, update)"
                  />
                </template>
              </ExpressionModeField>
              <Input
                v-else
                :model-value="valueText(filter.value)"
                class="h-8"
                readonly
              />
            </template>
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
        </div>
      </ExpressionModeField>
    </fieldset>

    <fieldset class="grid gap-2">
      <legend class="mb-1 text-sm font-medium">
        Sort order
      </legend>
      <ExpressionModeField
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${nodeId}-database-sort`"
        label="Sort order"
        runtime-type="array"
        :model-value="sort"
        :binding="parameterExpression(config, 'sort')"
        :readonly="readonly"
        @update:binding="emit('binding', 'sort', $event)"
      >
        <div class="grid gap-2">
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
        </div>
      </ExpressionModeField>
    </fieldset>

    <div class="grid gap-1">
      <label
        :for="`${nodeId}-database-limit`"
        class="text-sm font-medium"
      >Row limit</label>
      <ExpressionModeField
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${nodeId}-database-limit`"
        label="Row limit"
        runtime-type="number"
        :model-value="typeof config.limit === 'number' ? config.limit : 100"
        :binding="parameterExpression(config, 'limit')"
        :readonly="readonly"
        @update:binding="emit('binding', 'limit', $event)"
      >
        <Input
          :id="`${nodeId}-database-limit`"
          type="number"
          min="1"
          max="1000"
          :model-value="typeof config.limit === 'number' ? config.limit : 100"
          class="h-8"
          @update:model-value="emit('change', { limit: $event === '' ? undefined : Number($event) })"
        />
      </ExpressionModeField>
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
        <ExpressionModeField
          v-if="!readonly"
          :node-id="nodeId"
          :run-id="runId"
          :input-id="`${nodeId}-database-offset`"
          :model-value="offset"
          label="Offset"
          @update:model-value="emit('change', { offset: $event })"
        >
          <template #default="{ value, update }">
            <Input
              :id="`${nodeId}-database-offset`"
              :model-value="typeof value === 'string' ? value : ''"
              placeholder="0"
              class="h-8"
              @update:model-value="update"
            />
          </template>
        </ExpressionModeField>
        <template v-else>
          <Input
            :id="`${nodeId}-database-offset`"
            :model-value="offset"
            class="h-8"
            readonly
          />
        </template>
      </div>
      <p class="text-xs text-muted-foreground">
        The primary key is added to the sort for stable pages. For a table or view without a primary key, use a unique sort.
      </p>
      <ExpressionModeField
        v-if="sort.length || parameterExpression(config, 'sort') !== undefined"
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${nodeId}-database-unique-sort`"
        label="Unique sort"
        runtime-type="boolean"
        :model-value="config.uniqueSort === true"
        :binding="parameterExpression(config, 'uniqueSort')"
        :readonly="readonly"
        @update:binding="emit('binding', 'uniqueSort', $event)"
      >
        <label class="flex items-center gap-2 text-sm">
          <Switch
            :id="`${nodeId}-database-unique-sort`"
            :model-value="config.uniqueSort === true"
            @update:model-value="emit('change', { uniqueSort: $event })"
          />
          The sort columns uniquely identify each row
        </label>
      </ExpressionModeField>
    </template>
  </div>
</template>
