<script setup lang="ts">
import { type Edge, type EdgeProps, EdgeToolbar, SmoothStepEdge, getSmoothStepPath } from '@xyflow/vue'
import { Plus, Trash2 } from '@lucide/vue'
import { computed } from 'vue'

import type { EdgeData } from './convert'
import type { XY } from './quickAdd'

const props = withDefaults(defineProps<EdgeProps<Edge<EdgeData>> & {
  borderRadius?: number
  showActions: boolean
}>(), { borderRadius: undefined })

const emit = defineEmits<{
  insert: [position: XY, button: HTMLButtonElement]
  remove: []
}>()
const midpoint = computed(() => {
  const [, x, y] = getSmoothStepPath(props)
  return { x, y }
})

function insert(event: MouseEvent) {
  if (event.currentTarget instanceof HTMLButtonElement) emit('insert', midpoint.value, event.currentTarget)
}
</script>

<template>
  <SmoothStepEdge v-bind="$props" />
  <EdgeToolbar
    v-if="showActions"
    :edge-id="id"
    :x="midpoint.x"
    :y="midpoint.y"
    is-visible
    :align-y="label ? 'bottom' : 'center'"
    class="nopan nodrag"
    @pointerdown.stop
    @click.stop
    @dblclick.stop
  >
    <div
      role="group"
      aria-label="Connection actions"
      class="flex items-center divide-x overflow-hidden rounded-md border bg-popover text-popover-foreground shadow-sm"
      :class="{ '-translate-y-2': label }"
    >
      <button
        type="button"
        data-insert-node
        aria-label="Insert node"
        title="Insert node"
        class="edge-action"
        @click="insert"
      >
        <Plus aria-hidden="true" />
      </button>
      <button
        type="button"
        aria-label="Remove connection"
        title="Remove connection"
        class="edge-action hover:text-destructive"
        @click="emit('remove')"
      >
        <Trash2 aria-hidden="true" />
      </button>
    </div>
  </EdgeToolbar>
</template>

<style scoped>
.edge-action {
  display: grid;
  width: 2rem;
  height: 2rem;
  cursor: pointer;
  place-items: center;
}
.edge-action:hover,
.edge-action:focus-visible {
  background-color: var(--accent);
}
.edge-action:focus-visible {
  outline: 2px solid var(--ring);
  outline-offset: -2px;
}
.edge-action svg {
  width: 1rem;
  height: 1rem;
}
@media (any-pointer: coarse) {
  .edge-action {
    width: 2.75rem;
    height: 2.75rem;
  }
}
</style>
