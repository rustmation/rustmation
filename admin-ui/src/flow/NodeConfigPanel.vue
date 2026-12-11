<script setup lang="ts">
import { TriangleAlert } from '@lucide/vue'
import { computed, defineAsyncComponent, ref, watch } from 'vue'

import JsonTextarea from '@/components/JsonTextarea.vue'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { ModelListPurpose } from '@/gen/rustmation/v1/credential_pb'
import type { NodeType } from '@/gen/rustmation/v1/flow_pb'

import FieldInput from './fields/FieldInput.vue'
import ExpressionButton from './fields/ExpressionButton.vue'
import SubflowField from './fields/SubflowField.vue'
import AiModelField from './fields/AiModelField.vue'
import CredentialPicker from '@/components/CredentialPicker.vue'
import { type Config, fields, isVisible } from './schema'
import { allowMapping, insertMapping } from './dataMapping'

const JavascriptField = defineAsyncComponent(() => import('./fields/JavascriptField.vue'))
const props = defineProps<{ nodeId: string; nodeType?: NodeType; config: Config; readonly?: boolean; runId?: string }>()
const emit = defineEmits<{ 'update:config': [Config] }>()

const all = computed(() => fields(props.nodeType))
const visible = computed(() => all.value.filter((f) => f.type !== 'subflowMapping' && isVisible(f, props.config, all.value)))

function value(name: string) {
  return props.config[name] ?? all.value.find((f) => f.name === name)?.default
}

function stringValue(name: string): string | undefined {
  const selection = value(name)
  return typeof selection === 'string' ? selection : undefined
}

function set(name: string, v: unknown) {
  emit('update:config', { ...props.config, [name]: v })
}

function map(event: DragEvent, name: string, enabled: boolean) {
  const mapped = insertMapping(event, value(name), enabled && !props.readonly)
  if (mapped !== undefined) set(name, mapped)
}

// Raw JSON view, for anything the form does not cover.
const showJson = ref(false)
const jsonText = ref('')
const jsonError = ref('')
watch(
  [() => props.config, showJson],
  () => {
    if (!jsonError.value) jsonText.value = JSON.stringify(props.config, null, 2)
  },
  { immediate: true },
)
function applyJson() {
  try {
    const parsed: unknown = JSON.parse(jsonText.value || '{}')
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('config must be a JSON object')
    jsonError.value = ''
    emit('update:config', parsed as Config)
  } catch (err) {
    jsonError.value = err instanceof Error ? err.message : String(err)
  }
}
</script>

<template>
  <div class="config">
    <p
      v-if="nodeType?.description"
      class="description"
    >
      {{ nodeType.description }}
    </p>
    <Alert v-if="!nodeType">
      <TriangleAlert />
      <AlertDescription>Unknown or disabled node type.</AlertDescription>
    </Alert>
    <fieldset
      :disabled="readonly"
      class="fields"
    >
      <template v-if="!showJson">
        <p
          v-if="visible.length === 0"
          class="muted"
        >
          This node has no parameters.
        </p>
        <div
          v-for="field in visible"
          :key="field.name"
          class="field"
          :class="{ inline: field.type === 'boolean' }"
          @dragover="allowMapping($event, !!field.expression && !readonly && ['string', 'text', 'code'].includes(field.type))"
          @drop="map($event, field.name, !!field.expression && ['string', 'text', 'code'].includes(field.type))"
        >
          <label :for="`${nodeId}-${field.name}`">{{ field.label }}</label>
          <CredentialPicker
            v-if="field.type === 'credential'"
            :input-id="`${nodeId}-${field.name}`"
            :types="nodeType?.credentials.find((entry) => entry.field === field.name)?.types ?? []"
            :disabled="readonly"
            :model-value="stringValue(field.name)"
            @update:model-value="set(field.name, $event)"
          />
          <SubflowField
            v-else-if="field.type === 'subflow'"
            :input-id="`${nodeId}-${field.name}`"
            :node-id="nodeId"
            :run-id="runId"
            :flow-id="stringValue(field.name)"
            :mapping="config.mapping"
            :readonly="readonly"
            @update:flow-id="emit('update:config', { ...config, [field.name]: $event, mapping: [] })"
            @update:mapping="set('mapping', $event)"
          />
          <AiModelField
            v-else-if="field.type === 'aiModel'"
            :input-id="`${nodeId}-${field.name}`"
            :credential="stringValue('credential')"
            :purpose="nodeType?.type === 'ai.embed' ? ModelListPurpose.EMBEDDING : ModelListPurpose.CHAT"
            :model-value="stringValue(field.name)"
            :readonly="readonly"
            @update:model-value="set(field.name, $event)"
          />
          <JavascriptField
            v-else-if="nodeType?.type === 'core.code' && field.name === 'source'"
            :key="String(readonly)"
            :input-id="`${nodeId}-${field.name}`"
            :readonly="readonly"
            :model-value="stringValue(field.name) || ''"
            @update:model-value="set(field.name, $event)"
          />
          <FieldInput
            v-else
            :field="field"
            :node-id="nodeId"
            :run-id="runId"
            :readonly="readonly"
            :input-id="`${nodeId}-${field.name}`"
            :model-value="value(field.name)"
            @update:model-value="set(field.name, $event)"
          />
          <ExpressionButton
            v-if="!readonly && field.expression"
            class="self-end"
            :value="stringValue(field.name)"
            :node-id="nodeId"
            :run-id="runId"
            @apply="set(field.name, $event)"
          />
        </div>
      </template>
      <template v-else>
        <JsonTextarea
          v-model="jsonText"
          class="h-72"
          aria-label="Node configuration JSON"
          :aria-invalid="!!jsonError"
          @blur="applyJson"
        />
        <small
          v-if="jsonError"
          class="error"
        >{{ jsonError }}</small>
      </template>
    </fieldset>
    <button
      type="button"
      class="link"
      @click="showJson = !showJson"
    >
      {{ showJson ? 'Back to form' : 'Edit as JSON' }}
    </button>
    <p class="hint">
      Text fields accept expressions like <code v-pre>{{ $json.field }}</code>, <code v-pre>{{ $run.input }}</code>
      or <code v-pre>{{ $itemIndex }}</code>.
    </p>
  </div>
</template>

<style scoped>
.config {
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
}
.fields {
  display: flex;
  flex-direction: column;
  gap: 0.9rem;
  border: 0;
  padding: 0;
  margin: 0;
  min-width: 0;
}
.field {
  display: flex;
  flex-direction: column;
  gap: 0.3rem;
}
.field.inline {
  flex-direction: row-reverse;
  justify-content: flex-end;
  align-items: center;
  gap: 0.5rem;
}
label {
  font-size: 0.85rem;
  font-weight: 600;
}
.description,
.muted,
.hint {
  margin: 0;
  font-size: 0.85rem;
  color: var(--muted-foreground);
}
.json {
  font-family: ui-monospace, monospace;
  font-size: 0.8rem;
}
.error {
  color: var(--destructive);
}
.link {
  align-self: flex-start;
  border: 0;
  background: none;
  padding: 0;
  color: var(--primary);
  cursor: pointer;
  font-size: 0.85rem;
}
</style>
