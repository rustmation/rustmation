<script setup lang="ts">
import { GripVertical } from '@lucide/vue'

defineProps<{ label: string; enabled: boolean }>()
</script>

<template>
  <span
    :draggable="enabled"
    :title="label"
    aria-hidden="true"
    class="inline-flex cursor-grab select-none items-center rounded p-1 text-muted-foreground hover:bg-muted active:cursor-grabbing"
  >
    <GripVertical class="pointer-events-none size-4" />
  </span>
</template>
