<script setup lang="ts">
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'

export type Option = { value: string; label: string }

defineOptions({ inheritAttrs: false })
defineProps<{ options: Option[]; placeholder?: string; id?: string; size?: 'sm' | 'default'; disabled?: boolean }>()
const model = defineModel<string | undefined>()
</script>

<template>
  <Select
    :model-value="model"
    :disabled="disabled"
    @update:model-value="model = $event as string"
  >
    <SelectTrigger
      v-bind="$attrs"
      :id="id"
      :size="size ?? 'sm'"
      class="w-full"
    >
      <SelectValue :placeholder="placeholder ?? 'Select…'" />
    </SelectTrigger>
    <SelectContent>
      <SelectItem
        v-for="o in options"
        :key="o.value"
        :value="o.value"
      >
        {{ o.label }}
      </SelectItem>
    </SelectContent>
  </Select>
</template>
