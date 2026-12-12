<script setup lang="ts">
import { useIntervalFn, useTimeoutPoll } from '@vueuse/core'
import { computed, onUnmounted, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, flowClient } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import { Button } from '@/components/ui/button'
import { EventPollOutcome, type Flow, type GetFlowTriggersResponse } from '@/gen/wormation/v1/flow_pb'

const props = defineProps<{
  flowId: string
  nodeId: string
  kind: 'trigger.webhook' | 'trigger.cron' | 'poll'
  nodeType: string
  savedSnapshot: string
  active: boolean
  publishedVersion: bigint
  buildDraft: () => Flow
}>()
const emit = defineEmits<{ run: [id: string]; preset: [expression: string] }>()
const saved = ref<GetFlowTriggersResponse>()
const infoError = ref('')
const listener = ref<{ id: string; url: string }>()
const starting = ref(false)
const controller = new AbortController()
let statusRequest: AbortController | undefined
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
const health = computed(() =>
  `trigger.${registration.value?.kind}` === props.nodeType ? registration.value?.pollHealth : undefined,
)
const pollOutcome = computed(() => {
  const current = health.value
  switch (current?.outcome) {
    case EventPollOutcome.NO_RUNS: return 'Succeeded · no new runs'
    case EventPollOutcome.RUNS_ENQUEUED: return 'Succeeded · runs enqueued'
    case EventPollOutcome.SOURCE_ERROR: return 'Failed · could not read the event source'
    case EventPollOutcome.TIMED_OUT: return 'Failed · poll timed out'
    default: return current?.previouslyPolled ? 'No outcome reported' : 'No completed poll yet'
  }
})

async function loadStatus() {
  statusRequest?.abort()
  const request = new AbortController()
  statusRequest = request
  try {
    const response = await flowClient.getFlowTriggers({ flowId: props.flowId }, { signal: request.signal })
    if (request.signal.aborted) return
    saved.value = response
    infoError.value = ''
  } catch (error) {
    if (!request.signal.aborted) infoError.value = errorMessage(error)
  } finally {
    if (statusRequest === request) statusRequest = undefined
  }
}

watch(() => [props.savedSnapshot, props.active, props.publishedVersion], () => {
  saved.value = undefined
  void loadStatus()
}, { immediate: true })
useIntervalFn(() => {
  if (!statusRequest) void loadStatus()
}, 5000, { immediate: props.kind !== 'trigger.webhook' })

function displayTime(value: string) {
  return value ? new Date(value).toLocaleString() : '—'
}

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
    if (!controller.signal.aborted) notifyError('Webhook listener ended', { error })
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
    if (!controller.signal.aborted) notifyError('Could not start the webhook listener', { error })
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
    if (!controller.signal.aborted) notifyError('Could not stop the webhook listener', { error })
  }
}

onUnmounted(() => {
  controller.abort()
  statusRequest?.abort()
  void stopListening()
})

async function copy(url: string) {
  try {
    await navigator.clipboard.writeText(url)
    toast.success('URL copied')
  } catch {
    notifyError('Could not copy the URL', { message: 'Check whether this browser allows clipboard access.' })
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
    <template v-else-if="kind === 'trigger.cron'">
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
    <template v-else>
      <p class="font-medium">
        Published trigger health
      </p>
      <template v-if="saved && !infoError">
        <p
          v-if="!saved.active"
          class="text-muted-foreground"
        >
          Polling is disabled while the flow is inactive.
        </p>
        <template v-else-if="health">
          <p
            v-if="health.overdue"
            class="text-destructive"
          >
            Poll overdue
          </p>
          <p v-else-if="health.inProgress">
            Poll in progress
          </p>
          <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
            <dt>Latest completed poll</dt>
            <dd>{{ pollOutcome }}</dd>
            <dt>Last attempt</dt>
            <dd>{{ displayTime(health.lastAttemptAt) }}</dd>
            <dt>Last success</dt>
            <dd>{{ displayTime(health.lastSuccessAt) }}</dd>
            <dt>Next poll</dt>
            <dd>{{ displayTime(health.nextPollAt) }}</dd>
          </dl>
        </template>
        <p
          v-else
          class="text-muted-foreground"
        >
          No matching poll is registered on the published flow.
        </p>
      </template>
    </template>
  </section>
</template>
