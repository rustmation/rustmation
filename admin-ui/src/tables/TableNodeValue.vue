<script setup lang="ts">
import { ref, watch } from 'vue'

import { Input } from '@/components/ui/input'
import type { InternalColumnSpec } from '@/gen/wormation/v1/table_pb'
import TableValueInput from '@/tables/TableValueInput.vue'
import { controlValue, encodeValue } from '@/tables/values'

const props = defineProps<{ spec: InternalColumnSpec; label: string; value: unknown }>()
const emit = defineEmits<{ change: [value: unknown] }>()
const expression = ref(false)
const raw = ref('')
const error = ref('')

watch(() => props.value, (value) => {
  expression.value = typeof value === 'string' && value.includes('{{')
  raw.value = expression.value && typeof value === 'string'
    ? value : controlValue(value === undefined ? undefined : JSON.stringify(value), props.spec.kind)
}, { immediate: true })

function change(value: string) {
  raw.value = value
  error.value = ''
  try {
    if (expression.value) emit('change', value)
    else {
      const literal: unknown = JSON.parse(encodeValue(value, props.spec.kind))
      emit('change', literal)
    }
  } catch (failure) {
    error.value = failure instanceof Error ? failure.message : 'Invalid value'
  }
}
</script>

<template>
  <div class="space-y-1">
    <label class="flex items-center gap-1 text-xs text-muted-foreground">
      <input
        v-model="expression"
        type="checkbox"
        :aria-label="`${label} uses an expression`"
      >
      Expression
    </label>
    <Input
      v-if="expression"
      :model-value="raw"
      :aria-label="label"
      placeholder="&#123;&#123; $json.field &#125;&#125;"
      @update:model-value="change(String($event))"
    />
    <TableValueInput
      v-else
      :model-value="raw"
      :spec="spec"
      :label="label"
      @update:model-value="change"
    />
    <p
      v-if="error"
      role="alert"
      class="text-xs text-destructive"
    >
      {{ error }}
    </p>
  </div>
</template>
