<script setup lang="ts">
import { VueFlowProvider } from '@xyflow/vue'

import FlowWorkspace from '@/flow/FlowWorkspace.vue'

// The provider lets the workspace use `useVueFlow()` (drop positions, fit view).
defineProps<{ id: string }>()
</script>

<template>
  <VueFlowProvider>
    <FlowWorkspace
      :id="id"
      :key="id"
    />
  </VueFlowProvider>
</template>
