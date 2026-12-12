<script setup lang="ts">
import { ListFilterPlus, Plus, X } from '@lucide/vue'
import { computed, useId } from 'vue'

import SegmentedControl from '@/components/SegmentedControl.vue'
import SimpleSelect, { type Option } from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { countFilters, type FilterCondition, type FilterGroup, type FilterLimits, type FilterOperandsSlot } from './filterBuilder'

const props = withDefaults(defineProps<{
  fields: Option[]
  operators: (field: string) => Option[]
  limits: FilterLimits
  title?: string
  emptyText?: string
  readonly?: boolean
  path?: number[]
  counts?: ReturnType<typeof countFilters>
  defaults?: Partial<Pick<FilterCondition, 'field' | 'operator' | 'operands'>>
  keepOperandsOnOperatorChange?: boolean
  boundCombinator?: string
}>(), {
  title: 'Filters',
  emptyText: 'Without conditions, everything matches.',
  path: () => [],
  counts: undefined,
  defaults: undefined,
  boundCombinator: undefined,
})

const slots = defineSlots<{
  default?(): unknown
  field?(props: { condition: FilterCondition; label: string; update: (field: string) => void }): unknown
  operands(props: FilterOperandsSlot): unknown
}>()
const group = defineModel<FilterGroup>({ required: true })
const id = useId()
let added = 0

const options = [{ value: 'and', label: 'All (AND)' }, { value: 'or', label: 'Any (OR)' }]
const label = computed(() => props.path.length ? `Filter group ${props.path.join('.')}` : props.title)
const counts = computed(() => props.counts ?? countFilters(group.value))
const canAddCondition = computed(() => counts.value.conditions < props.limits.conditions)
const canAddGroup = computed(() => counts.value.groups < props.limits.groups
  && props.path.length + 1 < props.limits.depth)

function setCombinator(value: string) {
  if (value === 'and' || value === 'or') group.value = { ...group.value, combinator: value }
}

function update(index: number, entry: FilterGroup | FilterCondition | undefined) {
  const children = [...group.value.children]
  if (entry) children.splice(index, 1, entry)
  else children.splice(index, 1)
  group.value = { ...group.value, children }
}

function add(kind: 'condition' | 'group') {
  const childId = `${id}-added-${++added}`
  update(group.value.children.length, kind === 'group'
    ? { id: childId, kind, combinator: 'and', children: [] }
    : { id: childId, kind, ...props.defaults })
}

function conditionLabel(index: number) {
  return `Condition ${[...props.path, index + 1].join('.')}`
}

function available(options: Option[], value: string | undefined, unavailableLabel: string): Option[] {
  if (!value || options.some((option) => option.value === value)) return options
  return [...options, { value, label: unavailableLabel }]
}
</script>

<template>
  <div
    role="group"
    :aria-labelledby="`${id}-label`"
    class="min-w-0 space-y-3"
    :class="path.length ? 'border-l-2 border-primary/30 pl-2 sm:pl-3' : 'border-t pt-3'"
  >
    <div class="space-y-1.5">
      <div class="flex min-h-7 items-center justify-between gap-1">
        <h3
          :id="`${id}-label`"
          class="text-sm font-medium"
        >
          {{ label }}
        </h3>
        <slot />
      </div>
      <SegmentedControl
        v-if="!boundCombinator"
        :aria-label="`Match ${label.toLowerCase()}`"
        :model-value="group.combinator"
        :options="options"
        :disabled="readonly"
        @update:model-value="setCombinator"
      />
      <p
        v-else
        class="break-words text-xs text-muted-foreground"
      >
        Match filters: {{ boundCombinator }}
      </p>
    </div>

    <p
      v-if="!group.children.length"
      class="text-xs text-muted-foreground"
      :class="{ 'text-destructive': path.length }"
    >
      {{ path.length ? 'Add a condition or remove this empty group.' : emptyText }}
    </p>

    <template
      v-for="(entry, index) in group.children"
      :key="entry.id"
    >
      <FilterBuilder
        v-if="entry.kind === 'group'"
        :model-value="entry"
        :fields="fields"
        :operators="operators"
        :limits="limits"
        :counts="counts"
        :path="[...path, index + 1]"
        :readonly="readonly"
        :defaults="defaults"
        :keep-operands-on-operator-change="keepOperandsOnOperatorChange"
        @update:model-value="update(index, $event)"
      >
        <Button
          v-if="!readonly"
          type="button"
          variant="ghost"
          size="icon-sm"
          :aria-label="`Remove filter group ${[...path, index + 1].join('.')}`"
          @click="update(index, undefined)"
        >
          <X />
        </Button>
        <template
          v-if="slots.field"
          #field="slotProps"
        >
          <slot
            name="field"
            v-bind="slotProps"
          />
        </template>
        <template #operands="slotProps">
          <slot
            name="operands"
            v-bind="slotProps"
          />
        </template>
      </FilterBuilder>
      <div
        v-else
        :data-filter-field="entry.field"
        class="space-y-1.5 rounded-md bg-muted/45 px-2 py-1.5"
      >
        <div class="flex min-h-7 items-center justify-between gap-1">
          <span class="text-xs font-medium text-muted-foreground">{{ conditionLabel(index) }}</span>
          <Button
            v-if="!readonly"
            type="button"
            variant="ghost"
            size="icon-sm"
            :aria-label="`Remove ${conditionLabel(index).toLowerCase()}`"
            @click="update(index, undefined)"
          >
            <X />
          </Button>
        </div>
        <div class="grid grid-cols-[repeat(auto-fit,minmax(min(8rem,100%),1fr))] gap-1.5">
          <slot
            name="field"
            :condition="entry"
            :label="conditionLabel(index)"
            :update="(field: string) => update(index, { ...entry, field })"
          >
            <SimpleSelect
              :model-value="entry.field"
              :options="available(fields, entry.field, 'Unavailable field')"
              :aria-label="`${conditionLabel(index)} field`"
              placeholder="Choose field"
              :disabled="readonly"
              @update:model-value="update(index, { id: entry.id, kind: 'condition', field: $event })"
            />
          </slot>
          <SimpleSelect
            :model-value="entry.operator"
            :options="available(entry.field || slots.field ? operators(entry.field ?? '') : [], entry.operator, 'Unavailable operator')"
            :aria-label="`${conditionLabel(index)} operator`"
            placeholder="Choose operator"
            :disabled="readonly || (!slots.field && !fields.some((field) => field.value === entry.field))"
            @update:model-value="update(index, { ...entry, operator: $event, operands: keepOperandsOnOperatorChange ? entry.operands : undefined })"
          />
        </div>
        <slot
          name="operands"
          :condition="entry"
          :label="conditionLabel(index)"
          :update="(operands: unknown) => update(index, { ...entry, operands })"
        />
      </div>
    </template>

    <div
      v-if="!readonly"
      class="flex flex-wrap gap-1"
    >
      <Button
        type="button"
        variant="outline"
        size="sm"
        :disabled="!canAddCondition || (!fields.length && !slots.field)"
        @click="add('condition')"
      >
        <Plus /> Add condition
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        :disabled="!canAddGroup || (!fields.length && !slots.field)"
        @click="add('group')"
      >
        <ListFilterPlus /> Add group
      </Button>
    </div>
  </div>
</template>
