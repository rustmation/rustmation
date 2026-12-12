<script setup lang="ts">
import { TriangleAlert } from '@lucide/vue'
import { computed, defineAsyncComponent, ref, watch } from 'vue'

import JsonTextarea from '@/components/JsonTextarea.vue'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { ModelListPurpose } from '@/gen/wormation/v1/credential_pb'
import type { NodeType } from '@/gen/wormation/v1/flow_pb'
import InternalTableNodeConfig from '@/tables/InternalTableNodeConfig.vue'

import FieldInput from './fields/FieldInput.vue'
import PackageEntryField from './fields/PackageEntryField.vue'
import ExpressionButton from './fields/ExpressionButton.vue'
import ExpressionModeField from './fields/ExpressionModeField.vue'
import SubflowField from './fields/SubflowField.vue'
import SubflowInputSchemaField from './fields/SubflowInputSchemaField.vue'
import AiModelField from './fields/AiModelField.vue'
import DatabaseCatalogPicker from './fields/DatabaseCatalogPicker.vue'
import DatabaseSelectField from './fields/DatabaseSelectField.vue'
import CredentialPicker from '@/components/CredentialPicker.vue'
import { type Config, type Field, fields, inputPorts, isVisible, parameterExpression, setParameterExpression } from './schema'

const JavascriptField = defineAsyncComponent(() => import('./fields/JavascriptField.vue'))
const props = defineProps<{ nodeId: string; nodeType?: NodeType; config: Config; readonly?: boolean; runId?: string }>()
const emit = defineEmits<{ 'update:config': [Config] }>()

const all = computed(() => fields(props.nodeType))
const isMerge = computed(() => props.nodeType?.type === 'core.merge')
const visibilityConfig = computed(() => isMerge.value
  ? { ...props.config, combineInputCount: inputPorts(props.nodeType, props.config).length }
  : props.config)
const visible = computed(() => all.value
  .filter((f) => f.type !== 'subflowMapping' && isVisible(f, visibilityConfig.value, all.value))
  .map((field) => isMerge.value && field.name === 'branch'
    ? { ...field, options: field.options?.slice(0, inputPorts(props.nodeType, props.config).length) }
    : field))

function value(name: string) {
  const configured = props.config[name] ?? all.value.find((f) => f.name === name)?.default
  if (isMerge.value && (name === 'inputCount' || name === 'combineInputCount' || name === 'branch')
    && (typeof configured === 'number' || (typeof configured === 'string' && /^\d+$/.test(configured)))) {
    return String(Number(configured))
  }
  return configured
}

function stringValue(name: string): string | undefined {
  const selection = value(name)
  return typeof selection === 'string' ? selection : undefined
}

function set(name: string, v: unknown) {
  emit('update:config', { ...props.config, [name]: v })
}

function change(patch: Partial<Config>) {
  emit('update:config', { ...props.config, ...patch })
}

const database = computed(() => all.value.some((field) => field.type === 'databaseTarget'))
const clearedColumns = { columns: undefined, filters: undefined, sort: undefined, uniqueSort: undefined, offset: undefined }
const relationParameter = computed(() => {
  const config = props.config
  if (stringValue('operation') === 'select' || parameterExpression(config, 'relation') !== undefined) return 'relation'
  if (parameterExpression(config, 'table') !== undefined) return 'table'
  return !stringValue('namespace') && !stringValue('relation')
    && parameterExpression(config, 'namespace') === undefined && typeof config.table === 'string'
    ? 'table' : 'relation'
})

function setCredential(name: string, id: string | undefined) {
  if (database.value && stringValue(name) && stringValue(name) !== id) {
    change({ ...clearedColumns, [name]: id, namespace: undefined, relation: undefined, table: undefined })
  } else {
    set(name, id)
  }
}

function setRelation(relation: string | undefined, fromPicker: boolean) {
  const useLegacy = !fromPicker && stringValue('operation') !== 'select' && !stringValue('namespace') && typeof props.config.table === 'string'
  change({ ...clearedColumns, table: useLegacy ? relation : undefined, relation: useLegacy ? undefined : relation })
}

function hasValueMode(field: Field) {
  return !!field.runtimeType || (!!field.expression && ['string', 'text', 'code'].includes(field.type))
}

function isSubflowInputSchema(field: Field) {
  return props.nodeType?.type === 'trigger.subflow' && field.name === 'inputSchema'
}

function setBinding(name: string, expression?: string) {
  emit('update:config', setParameterExpression(props.config, name, expression))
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
      <InternalTableNodeConfig
        v-if="!showJson && nodeType?.type === 'core.internal_table'"
        :model-value="config"
        :readonly="readonly"
        @update:model-value="emit('update:config', $event)"
      />
      <template v-else-if="!showJson">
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
          :class="{ inline: field.type === 'boolean' && !field.runtimeType }"
        >
          <label
            v-if="field.type !== 'databaseTarget' && field.type !== 'databaseSelect' && !isSubflowInputSchema(field)"
            :for="`${nodeId}-${field.name}`"
          >{{ field.label }}</label>
          <CredentialPicker
            v-if="field.type === 'credential'"
            :input-id="`${nodeId}-${field.name}`"
            :types="nodeType?.credentials.find((entry) => entry.field === field.name)?.types ?? []"
            :disabled="readonly"
            :model-value="stringValue(field.name)"
            @update:model-value="setCredential(field.name, $event)"
          />
          <SubflowField
            v-else-if="field.type === 'subflow'"
            :input-id="`${nodeId}-${field.name}`"
            :node-id="nodeId"
            :run-id="runId"
            :flow-id="stringValue(field.name)"
            :mapping="config.mapping"
            :hide-mapping="config.mode === 'batches'"
            :readonly="readonly"
            @update:flow-id="emit('update:config', { ...config, [field.name]: $event, mapping: [] })"
            @update:mapping="set('mapping', $event)"
          />
          <SubflowInputSchemaField
            v-else-if="isSubflowInputSchema(field)"
            :key="nodeId"
            :input-id="`${nodeId}-${field.name}`"
            :readonly="readonly"
            :model-value="config[field.name]"
            @update:model-value="set(field.name, $event)"
          />
          <PackageEntryField
            v-else-if="field.type === 'packageEntry'"
            :input-id="`${nodeId}-${field.name}`"
            :node-id="nodeId"
            :run-id="runId"
            :target="value(field.name)"
            :mapping="config.mapping"
            :readonly="readonly"
            @update:target="set(field.name, $event)"
            @update:mapping="set('mapping', $event)"
          />
          <AiModelField
            v-else-if="field.type === 'aiModel' && !field.runtimeType"
            :input-id="`${nodeId}-${field.name}`"
            :credential="stringValue('credential')"
            :purpose="nodeType?.type === 'ai.embed' ? ModelListPurpose.EMBEDDING : ModelListPurpose.CHAT"
            :model-value="stringValue(field.name)"
            :readonly="readonly"
            @update:model-value="set(field.name, $event)"
          />
          <template v-else-if="field.type === 'databaseTarget'">
            <label :for="`${nodeId}-database-namespace`">{{ field.namespaceLabel }}</label>
            <ExpressionModeField
              :input-id="`${nodeId}-database-namespace`"
              :label="field.namespaceLabel ?? 'Schema'"
              :node-id="nodeId"
              :run-id="runId"
              runtime-type="string"
              :model-value="stringValue('namespace')"
              :binding="parameterExpression(config, 'namespace')"
              :readonly="readonly"
              @update:binding="setBinding('namespace', $event)"
            >
              <DatabaseCatalogPicker
                :input-id="`${nodeId}-database-namespace`"
                :label="field.namespaceLabel ?? 'Schema'"
                :model-value="stringValue('namespace')"
                :credential="stringValue('credential')"
                :readonly="readonly"
                @update:model-value="change({ ...clearedColumns, namespace: $event, relation: undefined, table: undefined })"
              />
            </ExpressionModeField>
            <label :for="`${nodeId}-database-relation`">Table or view</label>
            <ExpressionModeField
              :input-id="`${nodeId}-database-relation`"
              label="Table or view"
              :node-id="nodeId"
              :run-id="runId"
              runtime-type="string"
              :model-value="stringValue('relation') ?? stringValue('table')"
              :binding="parameterExpression(config, relationParameter)"
              :readonly="readonly"
              @update:binding="setBinding(relationParameter, $event)"
            >
              <DatabaseCatalogPicker
                :input-id="`${nodeId}-database-relation`"
                label="Table or view"
                :model-value="stringValue('relation') ?? stringValue('table')"
                :credential="stringValue('namespace') ? stringValue('credential') : undefined"
                :namespace="stringValue('namespace')"
                :readonly="readonly"
                @update:model-value="setRelation($event, !!stringValue('namespace'))"
              />
            </ExpressionModeField>
          </template>
          <DatabaseSelectField
            v-else-if="field.type === 'databaseSelect'"
            :node-id="nodeId"
            :run-id="runId"
            :readonly="readonly"
            :config="config"
            :credential="stringValue('credential')"
            :namespace="stringValue('namespace')"
            :relation="stringValue('relation')"
            @binding="setBinding"
            @change="change"
          />
          <JavascriptField
            v-else-if="nodeType?.type === 'core.code' && field.name === 'source'"
            :key="String(readonly)"
            :input-id="`${nodeId}-${field.name}`"
            :readonly="readonly"
            :model-value="stringValue(field.name) || ''"
            @update:model-value="set(field.name, $event)"
          />
          <ExpressionModeField
            v-else-if="hasValueMode(field) && (!readonly || field.runtimeType)"
            :node-id="nodeId"
            :run-id="runId"
            :input-id="`${nodeId}-${field.name}`"
            :label="field.label"
            :model-value="value(field.name)"
            :runtime-type="field.runtimeType"
            :binding="parameterExpression(config, field.name)"
            :readonly="readonly"
            @update:model-value="set(field.name, $event)"
            @update:binding="setBinding(field.name, $event)"
          >
            <template #default="{ value: plainValue, update }">
              <AiModelField
                v-if="field.type === 'aiModel'"
                :input-id="`${nodeId}-${field.name}`"
                :credential="stringValue('credential')"
                :purpose="nodeType?.type === 'ai.embed' ? ModelListPurpose.EMBEDDING : ModelListPurpose.CHAT"
                :model-value="typeof plainValue === 'string' ? plainValue : undefined"
                :readonly="readonly"
                @update:model-value="update"
              />
              <FieldInput
                v-else
                :field="field"
                :node-id="nodeId"
                :run-id="runId"
                :input-id="`${nodeId}-${field.name}`"
                :model-value="plainValue"
                :readonly="readonly"
                @update:model-value="update"
              />
            </template>
          </ExpressionModeField>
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
          <p
            v-if="isMerge && field.name === 'branch' && !parameterExpression(config, field.name) && !field.options?.some((option) => option.value === value(field.name))"
            class="text-xs text-destructive"
          >
            Choose one of the configured inputs.
          </p>
          <div
            v-if="database && field.name === 'sql' && props.config.sqlVersion !== 1 && !readonly"
            class="grid justify-items-start gap-1"
          >
            <p class="text-xs text-muted-foreground">
              This node uses legacy SQL execution. Turning on direct SQL can change how some column types are returned.
            </p>
            <Button
              type="button"
              size="sm"
              variant="outline"
              @click="change({ sqlVersion: 1, sqlMode: 'each' })"
            >
              Enable direct SQL
            </Button>
          </div>
          <ExpressionButton
            v-if="!readonly && field.expression && !hasValueMode(field)"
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
      Use Expression mode to enter values such as <code v-pre>{{ $json.field }}</code>, <code v-pre>{{ $run.input }}</code>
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
