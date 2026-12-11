<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'

import { errorMessage, flowClient } from '@/api/client'
import SimpleSelect, { type Option } from '@/components/SimpleSelect.vue'
import { Input } from '@/components/ui/input'
import ExpressionButton from './ExpressionButton.vue'
import KeyValueField from './KeyValueField.vue'

type Mapping = { name: string; value: string }
type Property = { name: string; type: string; description: string; required: boolean }

const props = defineProps<{
  inputId: string
  nodeId: string
  runId?: string
  flowId?: string
  mapping?: unknown
  hideMapping?: boolean
  readonly?: boolean
}>()
const emit = defineEmits<{ 'update:flowId': [string]; 'update:mapping': [Mapping[]] }>()
const choices = ref<Option[]>([])
const properties = ref<Property[]>([])
const description = ref('')
const error = ref('')
const choicesError = ref('')

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function decode(text: string): unknown {
  return JSON.parse(text || '{}')
}

const mappings = computed(() => {
  const value = props.mapping
  if (!Array.isArray(value)) return []
  return value.filter((row: unknown): row is Mapping =>
    record(row) && typeof row.name === 'string' && typeof row.value === 'string',
  )
})

const options = computed(() => props.flowId && !choices.value.some((entry) => entry.value === props.flowId)
  ? [...choices.value, { value: props.flowId, label: 'Unavailable sub-flow' }]
  : choices.value,
)

onMounted(async () => {
  try {
    const { flows } = await flowClient.listFlows({})
    choices.value = flows.filter((flow) => flow.hasSubflowTrigger).map((flow) => ({ value: flow.id, label: flow.name }))
  } catch (failure) {
    choicesError.value = errorMessage(failure)
  }
})

watch(() => props.flowId, async (id, _, invalidate) => {
  const controller = new AbortController()
  invalidate(() => controller.abort())
  properties.value = []
  description.value = ''
  error.value = ''
  if (!id) return
  try {
    const { flow } = await flowClient.getFlow({ id }, { signal: controller.signal })
    if (controller.signal.aborted) return
    const trigger = flow?.nodes.find((node) => node.type === 'trigger.subflow')
    if (!trigger) throw new Error('The saved flow does not have a Sub-flow trigger.')
    const config = decode(trigger.configJson)
    if (!record(config)) return
    description.value = typeof config.description === 'string' ? config.description : ''
    const schema = typeof config.inputSchema === 'string' ? decode(config.inputSchema) : config.inputSchema
    if (!record(schema) || !record(schema.properties)) return
    const required = Array.isArray(schema.required) ? schema.required : []
    properties.value = Object.entries(schema.properties).flatMap(([name, info]) =>
      record(info) && typeof info.type === 'string'
        ? [{ name, type: info.type, required: required.includes(name), description: typeof info.description === 'string' ? info.description : '' }]
        : [],
    )
  } catch (failure) {
    if (!controller.signal.aborted) error.value = errorMessage(failure)
  }
}, { immediate: true })

function select(id: string | undefined) {
  if (!id || id === props.flowId) return
  emit('update:flowId', id)
}

function update(name: string, value: string) {
  const otherFields = mappings.value.filter((row) => row.name !== name)
  emit('update:mapping', value ? [...otherFields, { name, value }] : otherFields)
}
</script>

<template>
  <SimpleSelect
    :id="inputId"
    :model-value="flowId"
    :options="options"
    :disabled="readonly"
    placeholder="Select a saved sub-flow"
    @update:model-value="select"
  />
  <p
    v-if="error || choicesError"
    class="text-xs text-destructive"
  >
    {{ error || choicesError }}
  </p>
  <p
    v-if="description"
    class="text-xs text-muted-foreground"
  >
    {{ description }}
  </p>
  <div
    v-if="flowId && !hideMapping"
    class="mt-2 space-y-2"
  >
    <p class="text-sm font-semibold">
      Input mapping
    </p>
    <p class="text-xs text-muted-foreground">
      Leave mappings empty to pass items through unchanged.
    </p>
    <template v-if="properties.length">
      <div
        v-for="(property, index) in properties"
        :key="property.name"
        class="space-y-1"
      >
        <label
          :for="`${inputId}-mapping-${index}`"
          class="text-xs"
        >{{ property.name }} ({{ property.type }}{{ property.required ? ', required' : '' }})</label>
        <p
          v-if="property.description"
          class="text-xs text-muted-foreground"
        >
          {{ property.description }}
        </p>
        <div class="flex items-center gap-1">
          <Input
            :id="`${inputId}-mapping-${index}`"
            :model-value="mappings.find((row) => row.name === property.name)?.value ?? ''"
            :placeholder="`{{ $json[${JSON.stringify(property.name)}] }}`"
            class="h-8"
            @update:model-value="update(property.name, String($event))"
          />
          <ExpressionButton
            v-if="!readonly"
            :value="mappings.find((row) => row.name === property.name)?.value"
            :node-id="nodeId"
            :run-id="runId"
            @apply="update(property.name, $event)"
          />
        </div>
      </div>
    </template>
    <KeyValueField
      v-else
      :model-value="mappings"
      @update:model-value="emit('update:mapping', $event ?? [])"
    />
  </div>
</template>
