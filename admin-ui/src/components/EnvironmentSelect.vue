<script setup lang="ts">
import { computed, watch } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { useEnvironmentStore } from '@/stores/environments'

defineOptions({ inheritAttrs: false })
const props = defineProps<{ disabled?: boolean; emptyIsDefault?: boolean }>()
const model = defineModel<string>({ required: true })
const store = useEnvironmentStore()
const selected = computed(() => model.value || 'default')
const options = computed(() => {
  const names = store.catalog.status === 'ready' ? store.catalog.names : []
  const result = names.map((value) => ({ value, label: value }))
  if (!names.includes(selected.value)) {
    const label = store.catalog.status === 'ready' ? `${selected.value} (unavailable)` : selected.value
    result.push({ value: selected.value, label })
  }
  return result
})

watch(() => store.tenantId, () => store.load(), { immediate: true })

function choose(name: string | undefined) {
  if (!name || store.catalog.status !== 'ready' || !store.catalog.names.includes(name)) return
  model.value = props.emptyIsDefault && name === 'default' ? '' : name
}
</script>

<template>
  <div class="space-y-1">
    <SimpleSelect
      v-bind="$attrs"
      :model-value="selected"
      :options="options"
      :disabled="disabled || store.catalog.status !== 'ready'"
      size="default"
      @update:model-value="choose"
    />
    <p
      v-if="store.catalog.status === 'loading'"
      class="text-xs text-muted-foreground"
      role="status"
    >
      Loading environments…
    </p>
    <div
      v-else-if="store.catalog.status === 'error'"
      class="flex flex-wrap items-center gap-2"
    >
      <p
        class="text-xs text-destructive"
        role="alert"
      >
        Could not load environments. {{ store.catalog.message }}
      </p>
      <Button
        type="button"
        variant="outline"
        size="sm"
        :disabled="disabled"
        @click="store.load()"
      >
        Retry
      </Button>
    </div>
  </div>
</template>
