<script setup lang="ts">
import { ref, watch } from 'vue'

import JsonView from '@/components/JsonView.vue'
import { errorMessage, runClient } from '@/api/client'
import ItemPager from '@/components/ItemPager.vue'
import type { AgentStep } from '@/gen/rustmation/v1/run_pb'
import { formatTime } from './runview'

const props = defineProps<{ runId: string; nodeId: string; version: string }>()
const rows = ref<AgentStep[]>([])
const total = ref(0)
const first = ref(0)
const error = ref('')
const pageSize = 10

watch(() => [props.runId, props.nodeId], () => {
  first.value = 0
  rows.value = []
  total.value = 0
})

watch([() => props.runId, () => props.nodeId, () => props.version, first], async (_, __, invalidate) => {
  const controller = new AbortController()
  invalidate(() => controller.abort())
  try {
    const result = await runClient.listAgentSteps({
      runId: props.runId, nodeId: props.nodeId, offset: first.value, limit: pageSize,
    }, { signal: controller.signal })
    if (controller.signal.aborted) return
    rows.value = result.steps
    total.value = Number(result.total)
    error.value = ''
  } catch (failure) {
    if (!controller.signal.aborted) error.value = errorMessage(failure)
  }
}, { immediate: true })

function formatted(step: string) {
  try {
    const value: unknown = JSON.parse(step)
    return JSON.stringify(value, null, 2)
  } catch {
    return step
  }
}
</script>

<template>
  <section class="space-y-2 text-sm">
    <p
      v-if="error"
      class="text-destructive"
    >
      {{ error }}
    </p>
    <p
      v-else-if="!rows.length"
      class="text-muted-foreground"
    >
      No retained agent steps.
    </p>
    <details
      v-for="row in rows"
      :key="`${row.attempt}/${row.itemIndex}/${row.ordinal}`"
      class="rounded-md border p-2"
    >
      <summary class="cursor-pointer">
        Item {{ row.itemIndex + 1 }} · Attempt {{ row.attempt }} · Step {{ row.ordinal + 1 }}
      </summary>
      <time class="text-xs text-muted-foreground">{{ formatTime(row.recordedAt) }}</time>
      <JsonView
        class="mt-1 whitespace-pre-wrap [overflow-wrap:anywhere] text-xs"
        :text="formatted(row.stepJson)"
      />
    </details>
    <ItemPager
      v-if="total > pageSize"
      v-model:first="first"
      :rows="pageSize"
      :total="total"
    />
  </section>
</template>
