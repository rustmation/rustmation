<script setup lang="ts">
import { useIntervalFn, useTimeoutPoll } from '@vueuse/core'
import { computed, onUnmounted, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, flowClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import type { Flow, GetFlowTriggersResponse } from '@/gen/rustmation/v1/flow_pb'

const props = defineProps<{
  flowId: string
  nodeId: string
  kind: 'trigger.webhook' | 'trigger.cron'
  savedSnapshot: string
  buildDraft: () => Flow
}>()
const emit = defineEmits<{ run: [id: string]; preset: [expression: string] }>()
const saved = ref<GetFlowTriggersResponse>()
const infoError = ref('')
const listener = ref<{ id: string; url: string }>()
const starting = ref(false)
const controller = new AbortController()
const registration = computed(() => saved.value?.registrations.find(({ nodeId }) => nodeId === props.nodeId))
const productionUrl = computed(() => {
  const active = registration.value
  if (!saved.value || !active?.path) return ''
  return new URL(`/webhook/${saved.value.tenantSlug}/${active.path}`, window.location.origin).href
})
const nextFire = computed(() => {
  const time = registration.value?.nextFireAt
  return time ? new Date(time).toLocaleString() : ''
})

async function loadStatus() {
  try {
    saved.value = await flowClient.getFlowTriggers({ flowId: props.flowId }, { signal: controller.signal })
    infoError.value = ''
  } catch (error) {
    if (!controller.signal.aborted) infoError.value = errorMessage(error)
  }
}

watch(() => props.savedSnapshot, loadStatus, { immediate: true })
useIntervalFn(loadStatus, 5000, { immediate: props.kind === 'trigger.cron' })

const poll = useTimeoutPoll(async () => {
  const active = listener.value
  if (!active) return
  try {
    const { runId } = await flowClient.getWebhookListener({ listenerId: active.id }, { signal: controller.signal })
    if (listener.value !== active || !runId) return
    listener.value = undefined
    poll.pause()
    emit('run', runId)
  } catch (error) {
    if (listener.value !== active) return
    listener.value = undefined
    poll.pause()
    if (!controller.signal.aborted) toast.error('Webhook listener ended', { description: errorMessage(error) })
  }
}, 750, { immediate: false })

async function startListening() {
  starting.value = true
  try {
    const { listenerId, path } = await flowClient.listenForWebhook({
      flowId: props.flowId,
      nodeId: props.nodeId,
      draft: props.buildDraft(),
    }, { signal: controller.signal })
    if (controller.signal.aborted) {
      await flowClient.cancelWebhookListener({ listenerId })
      return
    }
    listener.value = { id: listenerId, url: new URL(path, window.location.origin).href }
    poll.resume()
  } catch (error) {
    if (!controller.signal.aborted) toast.error('Could not listen', { description: errorMessage(error) })
  } finally {
    starting.value = false
  }
}

async function stopListening() {
  const active = listener.value
  listener.value = undefined
  poll.pause()
  if (!active) return
  try {
    await flowClient.cancelWebhookListener({ listenerId: active.id })
  } catch (error) {
    if (!controller.signal.aborted) toast.error('Could not stop listening', { description: errorMessage(error) })
  }
}

onUnmounted(() => {
  controller.abort()
  void stopListening()
})

async function copy(url: string) {
  try {
    await navigator.clipboard.writeText(url)
    toast.success('URL copied')
  } catch {
    toast.error('Could not copy the URL')
  }
}

const presets = [
  { label: 'Every 15 min', expression: '*/15 * * * *' },
  { label: 'Hourly', expression: '0 * * * *' },
  { label: 'Daily at 09:00', expression: '0 9 * * *' },
]
</script>

<template>
  <section class="mt-4 space-y-3 border-t pt-3 text-sm">
    <p
      v-if="infoError"
      class="text-destructive"
    >
      {{ infoError }}
    </p>
    <template v-if="kind === 'trigger.webhook'">
      <div v-if="productionUrl">
        <p class="font-medium">
          Production URL
        </p>
        <p class="break-all text-muted-foreground">
          {{ productionUrl }}
        </p>
        <Button
          variant="outline"
          size="sm"
          class="mt-1"
          @click="copy(productionUrl)"
        >
          Copy production URL
        </Button>
      </div>
      <p
        v-else
        class="text-muted-foreground"
      >
        Save this trigger in an active flow to register a production URL.
      </p>
      <div v-if="listener">
        <p class="font-medium">
          Listening for one request (up to 2 minutes)
        </p>
        <p class="break-all text-muted-foreground">
          {{ listener.url }}
        </p>
        <div class="mt-1 flex gap-2">
          <Button
            variant="outline"
            size="sm"
            @click="copy(listener.url)"
          >
            Copy test URL
          </Button>
          <Button
            variant="ghost"
            size="sm"
            @click="stopListening"
          >
            Stop listening
          </Button>
        </div>
      </div>
      <Button
        v-else
        size="sm"
        :disabled="starting"
        @click="startListening"
      >
        Listen for test event
      </Button>
    </template>
    <template v-else>
      <p class="text-muted-foreground">
        {{ nextFire ? `Next saved run: ${nextFire}` : 'No upcoming run on the saved schedule.' }}
      </p>
      <div class="flex flex-wrap gap-2">
        <Button
          v-for="preset in presets"
          :key="preset.expression"
          size="sm"
          variant="outline"
          @click="emit('preset', preset.expression)"
        >
          {{ preset.label }}
        </Button>
      </div>
    </template>
  </section>
</template>
