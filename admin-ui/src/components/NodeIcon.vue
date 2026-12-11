<script setup lang="ts">
import { computed } from 'vue'

import { nodeIcon } from '@/lib/icons'

const props = defineProps<{ name?: string }>()
const icon = computed(() => nodeIcon(props.name))
</script>

<template>
  <component
    :is="icon"
    aria-hidden="true"
  />
</template>
