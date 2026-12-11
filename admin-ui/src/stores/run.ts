import { defineStore } from 'pinia'
import { computed, ref, shallowRef } from 'vue'

import { runClient } from '@/api/client'
import { isActive, nodeStates } from '@/flow/runview'
import type { RunState } from '@/gen/rustmation/v1/run_pb'

/**
 * The run shown on the canvas. Holds statuses and item counts only; item
 * data is fetched page by page by the data panel when a node is selected.
 */
export const useRunStore = defineStore('run', () => {
  const runId = ref<string>()
  const state = shallowRef<RunState>()
  const watchError = ref<string>()
  let abort: AbortController | undefined

  const nodes = computed(() => nodeStates(state.value))
  const active = computed(() => isActive(state.value))
  const status = computed(() => state.value?.run?.status)

  /** Follows a run until it finishes; reconnects if the stream drops. */
  async function watch(id: string) {
    stop()
    runId.value = id
    state.value = undefined
    watchError.value = undefined
    const controller = new AbortController()
    abort = controller
    let failures = 0
    while (!controller.signal.aborted) {
      try {
        for await (const res of runClient.watchRun({ runId: id }, { signal: controller.signal })) {
          if (controller.signal.aborted) return
          state.value = res.state
          failures = 0
        }
        if (!isActive(state.value)) return
      } catch (err) {
        if (controller.signal.aborted) return
        if (++failures > 5) {
          watchError.value = err instanceof Error ? err.message : String(err)
          return
        }
      }
      await new Promise((r) => setTimeout(r, 1000 * failures))
    }
  }

  /** Shows a finished run without streaming. */
  function show(id: string, s: RunState | undefined) {
    stop()
    runId.value = id
    state.value = s
    watchError.value = undefined
  }

  function stop() {
    abort?.abort()
    abort = undefined
  }

  function clear() {
    stop()
    runId.value = undefined
    state.value = undefined
    watchError.value = undefined
  }

  async function cancel() {
    if (runId.value) await runClient.cancelRun({ runId: runId.value })
  }

  return { runId, state, nodes, active, status, watchError, watch, show, stop, clear, cancel }
})
