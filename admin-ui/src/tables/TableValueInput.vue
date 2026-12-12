<script setup lang="ts">
import { computed } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import { Input } from '@/components/ui/input'
import TableLinkPicker from '@/tables/TableLinkPicker.vue'
import { Kind } from '@/tables/values'
import type { InternalColumnSpec } from '@/gen/wormation/v1/table_pb'

const props = defineProps<{ spec: InternalColumnSpec; label: string; id?: string; disabled?: boolean; linkLabel?: string }>()
const model = defineModel<string>({ required: true })
const inputType = computed(() => {
  switch (props.spec.kind) {
    case Kind.INT:
    case Kind.FLOAT: return 'number'
    case Kind.DATE: return 'date'
    case Kind.DATETIME: return 'datetime-local'
    case Kind.TIME: return 'time'
    default: return 'text'
  }
})
const booleans = [{ value: 'false', label: 'No' }, { value: 'true', label: 'Yes' }]
</script>

<template>
  <TableLinkPicker
    v-if="spec.kind === Kind.LINK"
    v-model="model"
    :table="spec.targetTable"
    :label-column="spec.labelColumn"
    :aria-label="linkLabel"
    :disabled="disabled"
  />
  <SimpleSelect
    v-else-if="spec.kind === Kind.BOOLEAN"
    :id="id"
    :model-value="model || undefined"
    :options="booleans"
    placeholder="Choose yes or no"
    :aria-label="label"
    :disabled="disabled"
    @update:model-value="model = $event ?? ''"
  />
  <textarea
    v-else-if="spec.kind === Kind.TEXT || spec.kind === Kind.JSON"
    :id="id"
    v-model="model"
    class="min-h-16 w-full rounded-md border bg-background px-3 py-2 text-sm"
    :class="{ 'font-mono': spec.kind === Kind.JSON }"
    :aria-label="label"
    :disabled="disabled"
    :placeholder="spec.kind === Kind.JSON ? 'JSON, including null' : undefined"
  />
  <Input
    v-else
    :id="id"
    :model-value="model"
    :type="inputType"
    :step="spec.kind === Kind.INT ? '1' : 'any'"
    :aria-label="label"
    :disabled="disabled"
    :maxlength="spec.kind === Kind.VARCHAR ? spec.length : undefined"
    :placeholder="spec.kind === Kind.TIMESTAMP ? '2028-02-29T12:31:45+01:00' : undefined"
    @update:model-value="model = String($event)"
  />
</template>
