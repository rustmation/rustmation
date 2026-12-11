<script setup lang="ts">
import { computed } from 'vue'

import { statusStyle } from '@/lib/status'
import { cn } from '@/lib/utils'

const props = defineProps<{ status: string; class?: string }>()
const style = computed(() => statusStyle(props.status))
</script>

<template>
  <span
    :class="cn('inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-xs font-medium whitespace-nowrap', style.badge, props.class)"
    data-testid="status"
  >
    <component
      :is="style.icon"
      :class="['size-3', { 'animate-spin': style.spin }]"
    />
    {{ status.replaceAll('_', ' ') }}
  </span>
</template>
