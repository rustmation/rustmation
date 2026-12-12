<script setup lang="ts">
import { computed } from 'vue'

import { Input } from '@/components/ui/input'
import ExpressionModeField from './ExpressionModeField.vue'
import KeyValueField from './KeyValueField.vue'

type Mapping = { name: string; value: string }

const props = defineProps<{
  inputId: string
  nodeId: string
  runId?: string
  schema?: unknown
  mapping?: unknown
  readonly?: boolean
}>()
const emit = defineEmits<{ 'update:mapping': [Mapping[]] }>()

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

const properties = computed(() => {
  const schema = props.schema
  if (!record(schema) || !record(schema.properties)) return []
  const required = Array.isArray(schema.required) ? schema.required : []
  return Object.entries(schema.properties).flatMap(([name, info]) =>
    record(info) && typeof info.type === 'string'
      ? [{ name, type: info.type, required: required.includes(name), description: typeof info.description === 'string' ? info.description : '' }]
      : [],
  )
})

const mappings = computed(() => {
  if (!Array.isArray(props.mapping)) return []
  return props.mapping.filter((row: unknown): row is Mapping =>
    record(row) && typeof row.name === 'string' && typeof row.value === 'string',
  )
})
const extraMappings = computed(() => mappings.value.filter((row) => !properties.value.some((field) => field.name === row.name)))

function update(name: string, value: string) {
  const otherFields = mappings.value.filter((row) => row.name !== name)
  emit('update:mapping', value ? [...otherFields, { name, value }] : otherFields)
}
</script>

<template>
  <div class="mt-2 space-y-2">
    <p class="text-sm font-semibold">
      Input mapping
    </p>
    <p class="text-xs text-muted-foreground">
      Leave mappings empty to pass items through unchanged.
    </p>
    <template v-if="properties.length">
      <div
        v-for="(field, index) in properties"
        :key="field.name"
        class="space-y-1"
      >
        <label
          :for="`${inputId}-mapping-${index}`"
          class="text-xs"
        >{{ field.name }} ({{ field.type }}{{ field.required ? ', required' : '' }})</label>
        <p
          v-if="field.description"
          class="text-xs text-muted-foreground"
        >
          {{ field.description }}
        </p>
        <ExpressionModeField
          v-if="!readonly"
          :model-value="mappings.find((row) => row.name === field.name)?.value ?? ''"
          :node-id="nodeId"
          :run-id="runId"
          :input-id="`${inputId}-mapping-${index}`"
          :label="field.name"
          @update:model-value="update(field.name, String($event))"
        />
        <Input
          v-else
          :id="`${inputId}-mapping-${index}`"
          :model-value="mappings.find((row) => row.name === field.name)?.value ?? ''"
          class="h-8"
          readonly
        />
      </div>
      <div
        v-if="extraMappings.length"
        class="space-y-1"
      >
        <p class="text-xs text-muted-foreground">
          Mappings for fields outside the selected contract:
        </p>
        <div
          v-for="field in extraMappings"
          :key="field.name"
          class="flex items-center justify-between gap-2 text-xs"
        >
          <span>{{ field.name }}</span>
          <button
            v-if="!readonly"
            type="button"
            class="text-primary-text hover:underline"
            @click="update(field.name, '')"
          >
            Remove
          </button>
        </div>
      </div>
    </template>
    <fieldset
      v-else
      :disabled="readonly"
    >
      <KeyValueField
        :model-value="mappings"
        @update:model-value="emit('update:mapping', $event ?? [])"
      />
    </fieldset>
  </div>
</template>
