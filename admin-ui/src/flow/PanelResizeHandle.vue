<script setup lang="ts">
import { shallowRef } from 'vue'

const props = defineProps<{
  side: 'left' | 'right'
  width: number
  minWidth: number
  maxWidth: number
}>()
const emit = defineEmits<{ resize: [width: number]; reset: [] }>()
const drag = shallowRef<{ pointerId: number; x: number; width: number }>()

function resize(width: number) {
  emit('resize', Math.round(Math.min(props.maxWidth, Math.max(props.minWidth, width))))
}

function startResize(event: PointerEvent) {
  const handle = event.currentTarget
  if (event.button !== 0 || drag.value || !(handle instanceof HTMLElement)) return
  event.preventDefault()
  handle.focus({ preventScroll: true })
  handle.setPointerCapture(event.pointerId)
  drag.value = { pointerId: event.pointerId, x: event.clientX, width: props.width }
}

function moveResize(event: PointerEvent) {
  const start = drag.value
  if (!start || start.pointerId !== event.pointerId) return
  const delta = event.clientX - start.x
  resize(start.width + (props.side === 'left' ? -delta : delta))
}

function stopResize(event: PointerEvent) {
  if (drag.value?.pointerId === event.pointerId) drag.value = undefined
}

function resizeByKey(event: KeyboardEvent) {
  const step = event.shiftKey ? 48 : 16
  const rightStep = props.side === 'left' ? -step : step
  if (event.key === 'ArrowLeft') resize(props.width - rightStep)
  else if (event.key === 'ArrowRight') resize(props.width + rightStep)
  else if (event.key === 'Home') resize(props.minWidth)
  else if (event.key === 'End') resize(props.maxWidth)
  else return
  event.preventDefault()
}
</script>

<template>
  <div
    class="resize-handle"
    :class="{ resizing: drag }"
    :data-side="side"
    role="separator"
    aria-orientation="vertical"
    :aria-valuenow="width"
    :aria-valuemin="minWidth"
    :aria-valuemax="maxWidth"
    tabindex="0"
    title="Drag to resize, double-click to reset"
    @pointerdown="startResize"
    @pointermove="moveResize"
    @lostpointercapture="stopResize"
    @dblclick="emit('reset')"
    @keydown="resizeByKey"
  />
</template>

<style scoped>
.resize-handle {
  position: absolute;
  inset-block: 0;
  z-index: 10;
  width: 8px;
  cursor: col-resize;
  touch-action: none;
}
.resize-handle[data-side='left'] {
  left: -4px;
}
.resize-handle[data-side='right'] {
  right: -4px;
}
.resize-handle::after {
  position: absolute;
  inset: 0 3px;
  background: transparent;
  content: '';
}
.resize-handle:hover::after,
.resize-handle:focus-visible::after,
.resize-handle.resizing::after {
  background: var(--primary);
}
.resize-handle:focus-visible {
  outline: none;
}
</style>
