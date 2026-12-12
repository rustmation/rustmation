<script setup lang="ts">
import { Handle, type Node, type NodeProps, Position, useVueFlow } from '@xyflow/vue'
import { computed, inject, nextTick, watch } from 'vue'
import { CircleDot, Pin, Plus } from '@lucide/vue'

import NodeIcon from '@/components/NodeIcon.vue'
import { statusStyle } from '@/lib/status'
import { useFlowStore } from '@/stores/flows'
import { useRunStore } from '@/stores/run'

import type { NodeData } from './convert'
import { categoryStyle } from './nodeCategories'
import { outputKey, quickAddKey } from './quickAdd'
import { totalItems } from './runview'
import { ERROR, bypassPort, inputPorts, outputPorts, portLabel } from './schema'

const props = defineProps<NodeProps<Node<NodeData>> & { breakpoint?: boolean; paused?: boolean }>()
const flows = useFlowStore()
const run = useRunStore()
const { updateNodeInternals } = useVueFlow()
const quickAdd = inject(quickAddKey, undefined)
const target = computed(() => quickAdd?.connectTarget.value?.nodeId === props.id ? quickAdd.connectTarget.value : undefined)
const showStub = (port: string) => !!quickAdd?.enabled.value && !quickAdd.connectedOutputs.value.has(outputKey(props.id, port))

const type = computed(() => flows.typeMap.get(props.data.type))
const name = computed(() => props.data.name || type.value?.displayName || props.data.type)
const isNote = computed(() => props.data.type === 'core.note')
// The icon color shows the node's category, the glyph shows its identity.
const accent = computed(() => type.value ? categoryStyle(type.value.category).accent : undefined)
const inputs = computed(() => inputPorts(type.value, props.data.config))
const outputs = computed(() => outputPorts(type.value, props.data.config, props.data.settings, props.data.runtimePorts))
const bypass = computed(() => props.data.disabled
  ? bypassPort(type.value, props.data.config, props.data.runtimePorts) : undefined)
const bypassLabel = computed(() => bypass.value && (portLabel(bypass.value, props.data.config) || bypass.value))
const state = computed(() => run.nodes.get(props.id))
const status = computed(() => state.value?.status === 'succeeded' && state.value.errorCount > 0
  ? 'succeeded_with_errors' : state.value?.status ?? '')
const statusAppearance = computed(() => statusStyle(status.value))
const handleTop = (i: number, n: number) => `${((i + 1) / (n + 1)) * 100}%`
const portHeight = computed(() => `${26 * Math.max(inputs.value.length, outputs.value.length) + 20}px`)

// Port changes require Vue Flow to re-measure the handles.
watch(
  [() => inputs.value.join(','), () => outputs.value.join(',')],
  async () => {
    await nextTick()
    updateNodeInternals([props.id])
  },
)
</script>

<template>
  <div
    class="rm-node canvas-node-colors group/canvas-node"
    :style="{ '--node-accent': accent }"
    :class="[status && `is-${status}`, { selected, trigger: type?.trigger, unknown: !type, note: isNote, 'is-disabled': data.disabled, 'connect-target': target?.valid, 'connect-invalid': target && !target.valid }]"
  >
    <div
      class="node-tile"
      :style="{ '--port-height': portHeight }"
    >
      <template
        v-for="(port, i) in inputs"
        :key="`in-${port}`"
      >
        <Handle
          :id="port"
          :title="portLabel(port, data.config) || undefined"
          type="target"
          :position="Position.Left"
          :style="{ top: handleTop(i, inputs.length) }"
        />
        <span
          v-if="portLabel(port, data.config)"
          class="port-label in"
          :style="{ top: handleTop(i, inputs.length) }"
        >{{ portLabel(port, data.config) }}</span>
      </template>

      <NodeIcon
        :name="type?.icon"
        class="icon"
      />
      <div
        v-if="isNote"
        class="note-content"
      >
        <div class="name">
          {{ name }}
        </div>
        <p
          v-if="typeof data.config.text === 'string'"
          class="my-1 whitespace-pre-wrap text-xs"
        >
          {{ data.config.text }}
        </p>
        <div class="node-id">
          {{ id }}
        </div>
      </div>

      <Pin
        v-if="data.pinData"
        class="pin"
        role="img"
        aria-label="Pinned data"
      />
      <CircleDot
        v-if="breakpoint || paused"
        class="absolute left-1 top-1 size-4 text-destructive"
        role="img"
        :aria-label="paused ? 'Paused at breakpoint' : 'Breakpoint set'"
      />
      <div
        v-if="paused || status"
        :title="status === 'failed' ? undefined : status.replaceAll('_', ' ')"
        class="run-badge"
      >
        <span v-if="paused">Paused</span>
        <component
          :is="statusAppearance.icon"
          v-else
          :class="['size-3.5', { 'motion-safe:animate-spin': statusAppearance.spin }]"
          role="img"
          :aria-label="status.replaceAll('_', ' ')"
          :aria-hidden="status === 'failed' || undefined"
        />
        <span v-if="status === 'failed'">Failed</span>
        <span v-else-if="!paused && (state?.status === 'succeeded' || (state?.status === 'skipped' && totalItems(state) > 0))">{{ totalItems(state) }}</span>
      </div>

      <slot name="actions" />

      <template
        v-for="(port, i) in outputs"
        :key="`out-${port}`"
      >
        <Handle
          :id="port"
          :title="port === bypass ? `Pass-through output: ${bypassLabel}` : portLabel(port, data.config) || undefined"
          type="source"
          :class="{ 'error-port': port === ERROR, 'bypass-port': port === bypass }"
          :position="Position.Right"
          :style="{ top: handleTop(i, outputs.length) }"
        />
        <span
          v-if="portLabel(port, data.config)"
          class="port-label out"
          :class="{ 'error-port': port === ERROR, below: port === ERROR && i === outputs.length - 1 }"
          :style="{ top: handleTop(i, outputs.length) }"
        >{{ portLabel(port, data.config) }}</span>
        <button
          v-if="showStub(port)"
          type="button"
          class="add-stub nodrag nopan"
          :class="{ 'error-port': port === ERROR }"
          :style="{ top: handleTop(i, outputs.length) }"
          :aria-label="`Add a node after ${name}${portLabel(port, data.config) ? ` (${portLabel(port, data.config)})` : ''}`"
          title="Add a connected node"
          @pointerdown.stop
          @mousedown.stop
          @dblclick.stop
          @click.stop="quickAdd?.open(id, port, $event.currentTarget as HTMLElement)"
        >
          <Plus />
        </button>
      </template>
    </div>
    <div
      v-if="!isNote"
      class="caption"
    >
      <div
        class="name"
        :title="name"
      >
        {{ name }}
      </div>
      <div
        class="node-id"
        :title="id"
      >
        {{ id }}
      </div>
      <div
        v-if="data.disabled"
        class="bypass-badge"
        :title="bypassLabel ? `Disabled — forwards to ${bypassLabel}` : 'Disabled'"
      >
        {{ bypassLabel ? `Disabled → ${bypassLabel}` : 'Disabled' }}
      </div>
    </div>
  </div>
</template>

<style scoped>
.rm-node {
  --node-outline: color-mix(in srgb, var(--foreground) 52%, var(--card));
  --node-warning: color-mix(in srgb, var(--warning) 72%, var(--foreground));
  width: 108px;
  color: var(--foreground);
}
.node-tile {
  position: relative;
  display: grid;
  place-items: center;
  min-height: max(88px, var(--port-height));
  border: 2px solid var(--node-status, var(--canvas-node-border, var(--node-outline)));
  border-radius: 12px;
  background: var(--card);
  box-shadow: 0 2px 3px rgb(0 0 0 / 10%);
}
.trigger .node-tile {
  border-radius: 36px 12px 12px 36px;
}
.rm-node:hover .node-tile {
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--foreground) 12%, transparent);
}
.rm-node.selected .node-tile {
  box-shadow: 0 0 0 4px color-mix(in srgb, var(--canvas-node-highlight) 48%, transparent);
}
/* Highlight while a connection is dragged onto this node. */
.rm-node.connect-target .node-tile {
  border-color: var(--canvas-node-highlight);
  background: color-mix(in srgb, var(--primary) 10%, var(--card));
  box-shadow: 0 0 0 5px color-mix(in srgb, var(--canvas-node-highlight) 35%, transparent);
}
.rm-node.connect-invalid .node-tile {
  border-color: var(--destructive);
  border-style: dashed;
  box-shadow: 0 0 0 4px color-mix(in srgb, var(--destructive) 22%, transparent);
  cursor: not-allowed;
}
:global(.vue-flow__node:focus-visible .rm-node > .node-tile) {
  outline: 2px solid var(--canvas-node-focus);
  outline-offset: 3px;
}
.unknown {
  --node-status: var(--node-warning);
}
.is-running {
  --node-status: var(--info);
}
.is-waiting,
.is-succeeded_with_errors {
  --node-status: var(--node-warning);
}
.is-succeeded {
  --node-status: var(--success);
}
.is-failed {
  --node-status: var(--destructive);
}
.is-failed .node-tile::after {
  position: absolute;
  inset: -2px;
  border: 4px solid var(--destructive);
  border-radius: inherit;
  pointer-events: none;
  content: '';
}
.is-skipped .node-tile,
.is-disabled .node-tile {
  border-style: dashed;
}
.icon {
  width: 2rem;
  height: 2rem;
  color: var(--node-accent, var(--primary));
  stroke-width: 1.75;
}
.unknown .icon {
  color: var(--node-warning);
}
.is-skipped .icon,
.is-disabled .icon {
  color: var(--muted-foreground);
}
.caption {
  width: fit-content;
  max-width: 100%;
  margin: 4px auto 0;
  padding: 2px 4px;
  border-radius: 4px;
  background: var(--background);
  text-align: center;
}
.name {
  font-size: 13px;
  font-weight: 600;
  line-height: 1.2;
  overflow-wrap: anywhere;
}
.caption .name {
  display: -webkit-box;
  overflow: hidden;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}
.node-id {
  overflow: hidden;
  color: var(--muted-foreground);
  font-size: 11px;
  line-height: 1.4;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.bypass-badge {
  margin-top: 2px;
  padding: 1px 5px;
  overflow: hidden;
  border-radius: 4px;
  background: var(--muted);
  color: var(--muted-foreground);
  font-size: 10px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.bypass-port {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}
.note {
  width: 200px;
}
.note .node-tile {
  grid-template-columns: auto minmax(0, 1fr);
  place-items: start;
  gap: 8px;
  min-height: 64px;
  padding: 10px 36px 10px 12px;
  border-color: var(--node-status, var(--canvas-node-border, var(--node-warning)));
  background: color-mix(in srgb, var(--warning) 14%, var(--card));
}
.note .icon {
  width: 16px;
  height: 16px;
  color: var(--node-warning);
}
.note-content {
  width: 100%;
  overflow-wrap: anywhere;
}
.pin {
  position: absolute;
  top: 6px;
  right: 36px;
  width: 14px;
  height: 14px;
  color: var(--primary);
}
.run-badge {
  position: absolute;
  right: 5px;
  bottom: 5px;
  display: flex;
  align-items: center;
  gap: 3px;
  padding: 2px 4px;
  border-radius: 5px;
  background: var(--muted);
  color: var(--node-status, var(--muted-foreground));
  font-size: 10px;
  font-weight: 600;
  line-height: 1;
  font-variant-numeric: tabular-nums;
}
.run-badge span {
  color: var(--foreground);
}
.is-failed .run-badge {
  background: color-mix(in srgb, var(--destructive) 12%, var(--card));
}
.port-label {
  position: absolute;
  transform: translateY(calc(-100% - 3px));
  color: var(--muted-foreground);
  font-size: 11px;
  line-height: 1;
  pointer-events: none;
  overflow: hidden;
  max-width: 100px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.port-label.in {
  right: calc(100% + 10px);
}
.port-label.out {
  left: calc(100% + 10px);
}
:deep(.vue-flow__handle) {
  width: 12px;
  height: 12px;
  background: var(--card);
  border: 2px solid currentColor;
  color: var(--node-outline);
}
:deep(.vue-flow__handle-left) {
  left: -1px;
  border-radius: 3px;
}
:deep(.vue-flow__handle-right) {
  right: -1px;
}
.port-label.error-port,
:deep(.vue-flow__handle.error-port) {
  color: var(--destructive);
}
.port-label.out.below {
  transform: translateY(3px);
}
:deep(.vue-flow__handle.connectionindicator:hover),
:deep(.vue-flow__handle.valid) {
  background: currentColor;
}
/* "+" after an unconnected output: shown on selection, hover, focus and touch devices. */
.add-stub {
  position: absolute;
  left: calc(100% + 24px);
  display: grid;
  place-items: center;
  width: 18px;
  height: 18px;
  padding: 0;
  border: 1.5px solid currentColor;
  border-radius: 5px;
  background: var(--card);
  color: var(--node-outline);
  opacity: 0;
  transform: translateY(-50%);
  cursor: pointer;
  transition: opacity 120ms ease;
}
.add-stub::before {
  position: absolute;
  right: 100%;
  width: 19px;
  border-top: 1.5px solid currentColor;
  pointer-events: none;
  content: '';
}
.add-stub svg {
  width: 12px;
  height: 12px;
}
.add-stub.error-port {
  color: var(--destructive);
}
.rm-node:hover .add-stub,
.rm-node.selected .add-stub,
.rm-node:focus-within .add-stub,
:global(.vue-flow__node:focus-visible) .add-stub,
.add-stub:focus-visible {
  opacity: 1;
}
.add-stub:hover,
.add-stub:focus-visible {
  border-color: var(--primary);
  color: var(--primary);
  outline: none;
}
@media (any-pointer: coarse) {
  .add-stub {
    opacity: 1;
  }
}
</style>
