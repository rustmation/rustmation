<script setup lang="ts">
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'

import type { Field } from '../schema'
import AssignmentsField from './AssignmentsField.vue'
import ConditionsField from './ConditionsField.vue'
import FakerFields from './FakerFields.vue'
import KeyValueField from './KeyValueField.vue'
import RulesField from './RulesField.vue'

defineProps<{ field: Field; inputId: string; nodeId: string; runId?: string; readonly?: boolean }>()
// Field values are untyped JSON; each widget narrows what it accepts.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const model = defineModel<any>()

function setNumber(v: string | number) {
  const n = typeof v === 'number' ? v : Number.parseFloat(v)
  model.value = v === '' || Number.isNaN(n) ? undefined : n
}
</script>

<template>
  <Input
    v-if="field.type === 'string'"
    :id="inputId"
    v-model="model"
    :placeholder="field.placeholder"
    class="h-8"
  />
  <Textarea
    v-else-if="field.type === 'text' || field.type === 'code'"
    :id="inputId"
    :model-value="field.type === 'code' && typeof model === 'object' && model !== null ? JSON.stringify(model, null, 2) : model"
    :placeholder="field.placeholder"
    :class="{ 'font-mono text-xs': field.type === 'code' }"
    rows="4"
    @update:model-value="model = $event"
  />
  <Input
    v-else-if="field.type === 'number'"
    :id="inputId"
    type="number"
    step="any"
    :model-value="model ?? ''"
    class="h-8"
    @update:model-value="setNumber"
  />
  <Switch
    v-else-if="field.type === 'boolean'"
    :id="inputId"
    :model-value="!!model"
    @update:model-value="model = $event"
  />
  <SimpleSelect
    v-else-if="field.type === 'select'"
    :id="inputId"
    v-model="model"
    :options="field.options ?? []"
  />
  <KeyValueField
    v-else-if="field.type === 'keyValue'"
    v-model="model"
  />
  <ConditionsField
    v-else-if="field.type === 'conditions'"
    v-model="model"
    :input-id="inputId"
    :node-id="nodeId"
    :run-id="runId"
    :readonly="readonly"
  />
  <AssignmentsField
    v-else-if="field.type === 'assignments'"
    v-model="model"
    :node-id="nodeId"
    :run-id="runId"
    :readonly="readonly"
  />
  <FakerFields
    v-else-if="field.type === 'fakerFields'"
    v-model="model"
    :input-id="inputId"
    :generators="field.generators ?? []"
    :max-fields="field.maxFields"
    :readonly="readonly"
  />
  <RulesField
    v-else-if="field.type === 'rules'"
    v-model="model"
    :input-id="inputId"
    :node-id="nodeId"
    :run-id="runId"
    :readonly="readonly"
  />
</template>
