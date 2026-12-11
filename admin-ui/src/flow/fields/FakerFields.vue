<script setup lang="ts">
import { Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Select, SelectContent, SelectGroup, SelectItem, SelectLabel, SelectTrigger, SelectValue,
} from '@/components/ui/select'

import type { FakerGenerator, FakerParameter } from '../schema'
import FakerChoiceOptions from './FakerChoiceOptions.vue'

const props = defineProps<{
  inputId: string
  generators: FakerGenerator[]
  maxFields?: number
  readonly?: boolean
}>()
const model = defineModel<unknown>()

type FieldRow = Record<string, unknown>

function isRow(value: unknown): value is FieldRow {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

const rows = computed(() => Array.isArray(model.value)
  ? model.value.map((row: unknown) => isRow(row) ? row : {})
  : [])
const groups = computed(() => {
  const grouped = new Map<string, FakerGenerator[]>()
  for (const generator of props.generators) {
    const items = grouped.get(generator.category)
    if (items) items.push(generator)
    else grouped.set(generator.category, [generator])
  }
  return grouped
})
const byId = computed(() => new Map(props.generators.map((generator) => [generator.value, generator])))
const canAdd = computed(() => !props.readonly && props.generators.length > 0
  && (props.maxFields === undefined || rows.value.length < props.maxFields))

function inputValue(value: unknown) {
  return typeof value === 'string' || typeof value === 'number' ? value : ''
}

function generatorId(row: FieldRow) {
  return typeof row.generator === 'string' ? row.generator : undefined
}

function parameters(row: FieldRow) {
  const id = generatorId(row)
  return id === undefined ? [] : byId.value.get(id)?.parameters ?? []
}

function fieldId(index: number) {
  return index === 0 ? props.inputId : `${props.inputId}-${index}`
}

function replace(index: number, row: FieldRow) {
  if (!props.readonly) model.value = rows.value.map((item, i) => i === index ? row : item)
}

function changeGenerator(index: number, row: FieldRow, value: unknown) {
  if (typeof value !== 'string' || value === row.generator || !byId.value.has(value)) return
  // Options belong to the old generator. The new one starts with its descriptor defaults.
  replace(index, { name: row.name, generator: value })
}

function changeParameter(index: number, row: FieldRow, parameter: FakerParameter, value: string | number) {
  const next = { ...row }
  const text = String(value)
  const integer = /^-?\d+$/.test(text) ? Number(text) : Number.NaN
  if (text === '') {
    delete next[parameter.name]
  } else {
    next[parameter.name] = parameter.type === 'number' && Number.isSafeInteger(integer) ? integer : text
  }
  replace(index, next)
}

function addField() {
  const first = props.generators[0]
  if (first && canAdd.value) model.value = [...rows.value, { name: '', generator: first.value }]
}

function removeField(index: number) {
  if (!props.readonly && rows.value.length > 1) model.value = rows.value.filter((_, i) => i !== index)
}
</script>

<template>
  <div class="flex flex-col items-start gap-2">
    <div
      v-for="(row, index) in rows"
      :key="index"
      class="flex w-full min-w-0 flex-col gap-2 rounded-md border border-dashed p-2"
    >
      <div class="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-1.5">
        <div class="grid min-w-0 gap-1">
          <label
            :for="fieldId(index)"
            class="text-xs"
          >Field path</label>
          <Input
            :id="fieldId(index)"
            :model-value="inputValue(row.name)"
            :disabled="readonly"
            placeholder="customer.name"
            class="h-8"
            @update:model-value="replace(index, { ...row, name: String($event) })"
          />
        </div>
        <Button
          variant="ghost"
          size="icon-sm"
          :aria-label="`Remove field ${index + 1}`"
          :disabled="readonly || rows.length === 1"
          @click="removeField(index)"
        >
          <X />
        </Button>
      </div>
      <div class="grid min-w-0 gap-1">
        <label
          :for="`${inputId}-generator-${index}`"
          class="text-xs"
        >Generator</label>
        <Select
          :model-value="generatorId(row)"
          :disabled="readonly"
          @update:model-value="changeGenerator(index, row, $event)"
        >
          <SelectTrigger
            :id="`${inputId}-generator-${index}`"
            size="sm"
            class="w-full"
          >
            <SelectValue placeholder="Choose a generator" />
          </SelectTrigger>
          <SelectContent>
            <SelectGroup
              v-for="[category, items] in groups"
              :key="category"
            >
              <SelectLabel>{{ category }}</SelectLabel>
              <SelectItem
                v-for="item in items"
                :key="item.value"
                :value="item.value"
              >
                {{ item.label }}
              </SelectItem>
            </SelectGroup>
          </SelectContent>
        </Select>
      </div>
      <div
        v-for="parameter in parameters(row)"
        :key="`${row.generator}-${parameter.name}`"
        class="grid min-w-0 gap-1"
      >
        <label
          :for="`${inputId}-option-${index}-${parameter.name}`"
          class="text-xs"
        >{{ parameter.label }}</label>
        <FakerChoiceOptions
          v-if="parameter.type === 'choices'"
          :id="`${inputId}-option-${index}-${parameter.name}`"
          :model-value="row[parameter.name]"
          :readonly="readonly"
          @update:model-value="replace(index, { ...row, [parameter.name]: $event })"
        />
        <Input
          v-else
          :id="`${inputId}-option-${index}-${parameter.name}`"
          :model-value="inputValue(row[parameter.name])"
          :inputmode="parameter.type === 'number' ? 'numeric' : undefined"
          :placeholder="String(parameter.default)"
          :disabled="readonly"
          class="h-8"
          @update:model-value="changeParameter(index, row, parameter, $event)"
        />
      </div>
    </div>
    <Button
      variant="ghost"
      size="sm"
      class="text-primary-text"
      :disabled="!canAdd"
      @click="addField"
    >
      <Plus /> Add field
    </Button>
  </div>
</template>
