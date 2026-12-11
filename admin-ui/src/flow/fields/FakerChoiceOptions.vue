<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { Textarea } from '@/components/ui/textarea'

defineProps<{ id: string; readonly?: boolean }>()
const model = defineModel<unknown>()
const draft = ref('')

function parse(text: string): unknown[] | undefined {
  try {
    const value: unknown = JSON.parse(text)
    if (Array.isArray(value) && value.every((item: unknown) => typeof item !== 'number' || Number.isFinite(item))) {
      return value
    }
  } catch {
    // Keep an incomplete draft visible until it becomes valid JSON.
  }
  return undefined
}

const invalid = computed(() => {
  if (!draft.value) return false
  const values = parse(draft.value)
  return !values?.length || values.length > 100
    || values.some((value) => value !== null && typeof value === 'object')
})

watch(model, (value) => {
  const current = parse(draft.value) ?? draft.value
  if (JSON.stringify(value) === JSON.stringify(current)) return
  draft.value = typeof value === 'string' ? value : JSON.stringify(value) ?? ''
}, { immediate: true })

function update(value: string | number) {
  draft.value = String(value)
  // Invalid text remains invalid in the draft config, so saving cannot reuse stale choices.
  model.value = parse(draft.value) ?? draft.value
}
</script>

<template>
  <Textarea
    :id="id"
    :model-value="draft"
    :disabled="readonly"
    :aria-invalid="invalid || undefined"
    :aria-describedby="invalid ? `${id}-error` : undefined"
    placeholder="[&quot;paid&quot;, &quot;pending&quot;, &quot;cancelled&quot;]"
    :rows="2"
    class="font-mono text-xs"
    @update:model-value="update"
  />
  <p
    v-if="invalid"
    :id="`${id}-error`"
    class="text-xs text-destructive"
  >
    Enter a JSON array with 1 to 100 strings, numbers, booleans, or nulls.
  </p>
</template>
