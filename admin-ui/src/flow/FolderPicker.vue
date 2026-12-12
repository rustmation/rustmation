<script setup lang="ts">
import { computed } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import type { FlowFolder } from '@/gen/wormation/v1/flow_pb'
import { folderPath } from './directory'

const props = defineProps<{
  folders: readonly Pick<FlowFolder, 'id' | 'path'>[]
  emptyLabel?: string
  disabled?: boolean
}>()
const folder = defineModel<string>({ required: true })
const options = computed(() => [
  { value: 'root', label: props.emptyLabel ?? 'Unfiled' },
  ...props.folders
    .map((item) => ({ value: item.id, label: folderPath(item.path) }))
    .sort((a, b) => a.label.localeCompare(b.label)),
])
</script>

<template>
  <SimpleSelect
    :options="options"
    :disabled="disabled"
    :model-value="folder || 'root'"
    @update:model-value="(value) => folder = value && value !== 'root' ? value : ''"
  />
</template>
