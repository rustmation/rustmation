<script setup lang="ts">
import { useIntervalFn } from '@vueuse/core'
import { computed, onUnmounted, ref, watch } from 'vue'

import { errorMessage, runClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import type { ListRunTraceResponse, TraceInterval } from '@/gen/wormation/v1/run_pb'

import ChildRuns from './ChildRuns.vue'

const props = defineProps<{
  runId?: string
  active: boolean
  onCanvas: ReadonlySet<string>
  focusNodeId?: string
  canExplain: boolean
}>()
const emit = defineEmits<{
  focus: [nodeId: string]
  inspect: [nodeId: string]
  explain: [nodeId: string]
}>()
const trace = ref<ListRunTraceResponse>()
const cursor = ref('')
const anchor = ref<string>()
const zoom = ref(1)
const focused = ref('')
const error = ref('')
let request: AbortController | undefined

async function load() {
  if (!props.runId) return
  request?.abort()
  const controller = new AbortController()
  request = controller
  try {
    const page = await runClient.listRunTrace({
      runId: props.runId,
      cursor: cursor.value,
      focusNodeId: anchor.value,
      limit: 20,
    }, { signal: controller.signal })
    if (controller.signal.aborted) return
    trace.value = page
    error.value = ''
  } catch (issue) {
    if (!controller.signal.aborted) error.value = errorMessage(issue)
  } finally {
    if (controller === request) request = undefined
  }
}

watch([() => props.runId, () => props.focusNodeId], () => {
  request?.abort()
  trace.value = undefined
  error.value = ''
  focused.value = props.focusNodeId ?? ''
  anchor.value = props.focusNodeId
  cursor.value = ''
  zoom.value = 1
  void load()
}, { immediate: true })
watch(() => props.active, (active) => {
  if (active) return
  void load()
})
useIntervalFn(() => {
  if (props.active && !request) void load()
}, 1500)
onUnmounted(() => request?.abort())

function movePage(next?: string) {
  if (!next || request) return
  anchor.value = undefined
  cursor.value = next
  void load()
}

const elapsed = computed(() => Number(trace.value?.elapsedMs ?? 0n))
const ticks = computed(() => [0, elapsed.value / 2, elapsed.value])
const selected = computed(() => trace.value?.nodes.find((node) => node.nodeId === focused.value))
const rankings = computed(() => [
  { title: 'Slowest measured work', entries: trace.value?.slowest ?? [] },
  { title: 'Longest measured delays', entries: trace.value?.slowestDelays ?? [] },
].filter(({ entries }) => entries.length))
const reasons: Record<string, string> = {
  skipped: 'Skipped',
  disabled: 'Disabled',
  pinned: 'Pinned output',
  reused: 'Reused output',
  outside_partial_run: 'Outside partial run',
  breakpoint: 'Paused at breakpoint',
  unmeasured: 'Timing unavailable',
}
const phases: Record<string, { label: string; color: string }> = {
  elapsed: { label: 'Elapsed', color: 'bg-primary' },
  read_inputs: { label: 'Read inputs', color: 'bg-info' },
  execute: { label: 'Execute', color: 'bg-primary' },
  store_output: { label: 'Store output', color: 'bg-success' },
  ready: { label: 'Ready to start', color: 'bg-warning' },
  wait: { label: 'Wait', color: 'bg-warning' },
  retry: { label: 'Retry delay', color: 'bg-warning' },
  child_run: { label: 'Child run', color: 'bg-warning' },
  breakpoint: { label: 'Breakpoint pause', color: 'bg-warning' },
  interrupted: { label: 'Interrupted (end unknown)', color: 'bg-muted-foreground' },
}

function select(nodeId: string) {
  focused.value = nodeId
  if (props.onCanvas.has(nodeId)) emit('focus', nodeId)
}

function showRank(nodeId: string) {
  select(nodeId)
  if (selected.value) return
  cursor.value = ''
  anchor.value = nodeId
  void load()
}

function time(value: number | bigint) {
  const ms = Number(value)
  return ms >= 1000 ? `${(ms / 1000).toFixed(2)} s` : `${Math.round(ms)} ms`
}

function intervalText(interval: TraceInterval) {
  return interval.endMs === undefined ? 'In progress' : time(interval.endMs - interval.startMs)
}

function position(interval: TraceInterval) {
  const axis = Math.max(elapsed.value, 1)
  const start = Number(interval.startMs)
  const end = interval.endMs === undefined ? elapsed.value : Number(interval.endMs)
  return { left: `${100 * start / axis}%`, width: `${100 * Math.max(end - start, 0) / axis}%` }
}
</script>

<template>
  <div class="min-h-0 flex-1 overflow-auto text-sm">
    <p
      v-if="!runId"
      class="p-3 text-muted-foreground"
    >
      Execute a flow to see its trace.
    </p>
    <div
      v-else-if="error"
      role="alert"
      class="flex items-center gap-3 p-3"
    >
      <p class="text-destructive">
        Could not load the trace: {{ error }}
      </p>
      <Button
        size="sm"
        variant="outline"
        @click="load"
      >
        Retry
      </Button>
    </div>
    <p
      v-else-if="!trace"
      role="status"
      class="p-3 text-muted-foreground"
    >
      Loading trace…
    </p>
    <template v-else>
      <div class="flex flex-wrap items-center gap-2 border-b px-3 py-1 text-xs text-muted-foreground">
        <span>
          {{ time(elapsed) }} elapsed · {{ trace.detailed ? 'Detailed timing' : 'Basic timing' }}
          {{ trace.truncated ? ' · Recording limit reached' : '' }}
          {{ trace.incomplete ? ' · Some timings unavailable' : '' }}
        </span>
        <Button
          variant="ghost"
          size="sm"
          :disabled="zoom === 1"
          @click="zoom = 1"
        >
          Fit run
        </Button>
        <Button
          variant="ghost"
          size="sm"
          :disabled="zoom === 4"
          @click="zoom *= 2"
        >
          Zoom in
        </Button>
        <details
          v-for="{ title, entries } in rankings"
          :key="title"
        >
          <summary class="cursor-pointer">
            {{ title }}
          </summary>
          <ol class="pt-1">
            <li
              v-for="node in entries"
              :key="node.nodeId"
            >
              <button
                type="button"
                class="text-primary-text hover:underline"
                @click="showRank(node.nodeId)"
              >
                {{ node.name }} · {{ time(node.durationMs) }} · {{ phases[node.dominantPhase]?.label }}
              </button>
            </li>
          </ol>
        </details>
      </div>
      <div class="overflow-x-auto">
        <div :style="{ minWidth: `${zoom * 100}%` }">
          <div class="grid min-w-[22rem] grid-cols-[12rem_minmax(10rem,1fr)] items-center gap-3 px-3 py-1 text-xs text-muted-foreground">
            <span>Node order</span>
            <div class="flex justify-between tabular-nums">
              <span
                v-for="(mark, index) in ticks"
                :key="index"
              >{{ time(mark) }}</span>
            </div>
          </div>
          <div
            v-if="trace.queue"
            class="grid min-w-[22rem] grid-cols-[12rem_minmax(10rem,1fr)] items-center gap-3 border-t px-3 py-1"
          >
            <span>Queue · {{ intervalText(trace.queue) }}</span>
            <div
              class="relative h-3 bg-muted"
              aria-hidden="true"
            >
              <div
                class="absolute h-full min-w-px rounded-sm bg-warning"
                :style="position(trace.queue)"
              />
            </div>
          </div>
          <button
            v-for="node in trace.nodes"
            :key="node.nodeId"
            type="button"
            class="grid w-full min-w-[22rem] grid-cols-[12rem_minmax(10rem,1fr)] items-center gap-3 border-t px-3 py-1 text-left hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
            :aria-pressed="focused === node.nodeId"
            @click="select(node.nodeId)"
          >
            <span class="min-w-0">
              <strong class="block truncate font-medium">{{ node.name }}</strong>
              <span class="block truncate text-xs text-muted-foreground">
                {{ node.elapsed ? intervalText(node.elapsed) : (reasons[node.reason] ?? (node.status || 'Not started')) }}
              </span>
            </span>
            <span
              class="relative h-3 bg-muted"
              aria-hidden="true"
            >
              <span
                v-if="node.elapsed"
                class="absolute h-full min-w-px rounded-sm bg-primary"
                :style="position(node.elapsed)"
              />
              <template
                v-for="segment in node.segments"
                :key="segment.sequence"
              >
                <span
                  v-for="(phase, index) in segment.phases"
                  v-show="phase.interval"
                  :key="index"
                  class="absolute h-full min-w-px rounded-sm"
                  :class="phases[phase.phase]?.color ?? 'bg-muted-foreground'"
                  :style="phase.interval ? position(phase.phase === 'interrupted'
                    ? { ...phase.interval, endMs: phase.interval.startMs } : phase.interval) : undefined"
                  :title="phases[phase.phase]?.label"
                />
              </template>
            </span>
          </button>
        </div>
      </div>
      <div
        v-if="selected?.segments.length"
        class="space-y-2 border-t px-3 py-2 text-xs"
      >
        <p v-if="selected.segmentsTruncated">
          Only the first {{ selected.segments.length }} segments are shown for this node.
        </p>
        <details
          v-for="segment in selected.segments"
          :key="segment.sequence"
          open
        >
          <summary class="cursor-pointer font-medium">
            Claim {{ segment.claim }} · Attempt {{ segment.attempt || '—' }} · Segment {{ segment.sequence }}
          </summary>
          <ul class="mt-1 space-y-1 pl-4">
            <li
              v-for="(phase, index) in segment.phases"
              :key="index"
            >
              {{ phases[phase.phase]?.label ?? phase.phase }}
              <template v-if="phase.interval">
                <span v-if="phase.phase !== 'interrupted'"> · {{ intervalText(phase.interval) }}</span>
                · starts at {{ time(phase.interval.startMs) }}
                <span v-if="phase.eligibleMs !== undefined">
                  · eligible at {{ time(phase.eligibleMs) }}
                  <template v-if="phase.interval.endMs !== undefined && phase.interval.endMs > phase.eligibleMs">
                    · {{ time(phase.interval.endMs - phase.eligibleMs) }} after eligibility
                  </template>
                </span>
              </template>
            </li>
          </ul>
        </details>
      </div>
      <ChildRuns
        v-if="runId && selected?.segments.some((segment) => segment.phases.some((phase) => phase.phase === 'child_run'))"
        :run-id="runId"
        :node-id="selected.nodeId"
        :version="selected.status"
      />
      <div
        v-if="selected"
        class="flex flex-wrap items-center gap-3 border-t px-3 py-1 text-xs"
      >
        <strong>{{ selected.name }} ({{ selected.nodeId }})</strong>
        <span>{{ selected.status }}</span>
        <span v-if="selected.reason">{{ reasons[selected.reason] }}</span>
        <span>{{ selected.attempts }} attempt{{ selected.attempts === 1 ? '' : 's' }}</span>
        <span v-if="selected.outputItems !== undefined">{{ selected.outputItems }} output items</span>
        <Button
          v-if="onCanvas.has(selected.nodeId)"
          variant="outline"
          size="sm"
          @click="emit('inspect', selected.nodeId)"
        >
          Inspect data
        </Button>
        <Button
          v-if="canExplain"
          variant="outline"
          size="sm"
          @click="emit('explain', selected.nodeId)"
        >
          Explain timing
        </Button>
      </div>
      <div
        v-if="trace.nextCursor || trace.previousCursor"
        class="flex justify-between border-t px-3 py-1"
      >
        <Button
          size="sm"
          variant="outline"
          :disabled="!trace.previousCursor"
          @click="movePage(trace.previousCursor)"
        >
          Previous nodes
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!trace.nextCursor"
          @click="movePage(trace.nextCursor)"
        >
          Next nodes
        </Button>
      </div>
    </template>
  </div>
</template>
