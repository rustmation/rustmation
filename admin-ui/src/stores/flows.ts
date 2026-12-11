import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

import { flowClient } from '@/api/client'
import type { Flow, NodeType } from '@/gen/rustmation/v1/flow_pb'

export const useFlowStore = defineStore('flows', () => {
  const flows = ref<Flow[]>([])
  const nodeTypes = ref<NodeType[]>([])
  const loading = ref(false)
  const typeMap = computed(() => new Map(nodeTypes.value.map((t) => [t.type, t])))

  async function load() {
    loading.value = true
    try {
      flows.value = (await flowClient.listFlows({})).flows
    } finally {
      loading.value = false
    }
  }

  async function loadNodeTypes() {
    if (nodeTypes.value.length === 0) {
      nodeTypes.value = (await flowClient.listNodeTypes({})).types
    }
  }

  return { flows, nodeTypes, typeMap, loading, load, loadNodeTypes }
})
