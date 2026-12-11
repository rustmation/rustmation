<script setup lang="ts">
import { PinOff, Play, Trash2, X } from '@lucide/vue'
import { useStorage } from '@vueuse/core'
import { computed, inject, nextTick, ref, useId, useTemplateRef, watch } from 'vue'

import NodeIcon from '@/components/NodeIcon.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import type { NodeSettings, NodeType } from '@/gen/rustmation/v1/flow_pb'
import type { NodeRunState } from '@/gen/rustmation/v1/run_pb'
import { AssistantPurpose } from '@/gen/rustmation/v1/assistant_pb'

import NodeConfigPanel from './NodeConfigPanel.vue'
import NodeSettingsPanel from './NodeSettingsPanel.vue'
import PanelResizeHandle from './PanelResizeHandle.vue'
import RunDataPanel from './RunDataPanel.vue'
import ExecutionError from './ExecutionError.vue'
import ChildRuns from './ChildRuns.vue'
import AgentTrace from './AgentTrace.vue'
import { duration, formatTime, totalItems } from './runview'
import { editorAssistant } from './assistant'
import { categoryStyle } from './nodeCategories'
import { type Config, ERROR, outputPorts } from './schema'

const props = defineProps<{
  nodeId: string
  nodeType?: NodeType
  config: Config
  maxWidth: number
  settings?: NodeSettings
  runtimePorts?: string[]
  readonly?: boolean
  protectFromDelete?: boolean
  runId?: string
  runDataDiscarded?: boolean
  nodeState?: NodeRunState
  runError?: string
  name?: string
  pinned?: boolean
  busy?: boolean
  canReuse?: boolean
}>()
const emit = defineEmits<{
  'update:config': [Config]; 'update:settings': [NodeSettings]; 'update:name': [string]
  run: [reuse: boolean]; pin: [port: string, items: unknown[]]; unpin: []
  close: []; delete: []
}>()

const tab = ref('params')
const errorPanel = useTemplateRef<InstanceType<typeof ExecutionError>>('errorPanel')
const nodeError = computed(() => props.nodeState?.error.trim() ? props.nodeState.error : props.runError ?? '')
const errorTitle = computed(() => {
  if (props.nodeState?.retryAt) return 'Last attempt failed'
  if (props.nodeState?.status === 'failed') return 'Node failed'
  return 'Node error'
})

function openOutput() {
  if (props.runId) tab.value = 'output'
}

function focusError() {
  errorPanel.value?.focus()
}

defineExpose({ openOutput, focusError })

const assistant = inject(editorAssistant)
const showMapping = ref(false)
const mappingPaneId = useId()
const mappingHeading = useTemplateRef<HTMLHeadingElement>('mappingHeading')
const editorId = useId()
const mappableRunId = computed(() => !props.readonly && !props.nodeType?.trigger ? props.runId : undefined)
const mappingRunId = computed(() => tab.value === 'params' && showMapping.value ? mappableRunId.value : undefined)

const DEFAULT_EDITOR_WIDTH = 420
const MIN_EDITOR_WIDTH = 320
const MAPPING_WIDTH = 280
const preferredWidth = useStorage('rustmation.node-panel.width', DEFAULT_EDITOR_WIDTH)
const mappingWidth = computed(() => mappingRunId.value && props.maxWidth >= MIN_EDITOR_WIDTH + MAPPING_WIDTH
  ? MAPPING_WIDTH
  : 0)
const maxEditorWidth = computed(() => props.maxWidth - mappingWidth.value)
const minEditorWidth = computed(() => Math.min(MIN_EDITOR_WIDTH, maxEditorWidth.value))
const editorWidth = computed(() => {
  const preferred = Number.isFinite(preferredWidth.value) ? preferredWidth.value : DEFAULT_EDITOR_WIDTH
  return Math.round(Math.min(maxEditorWidth.value, Math.max(minEditorWidth.value, preferred)))
})

async function toggleMapping(event: MouseEvent) {
  showMapping.value = !showMapping.value
  if (showMapping.value && event.detail === 0) {
    await nextTick()
    mappingHeading.value?.focus()
  }
}

const highlighted = ref<number>()
// Jump to the output once the node has run.
watch(
  () => props.runId,
  (id) => {
    if (id && tab.value === 'params' && props.readonly) tab.value = 'output'
  },
  { immediate: true },
)
const version = computed(
  () => `${props.nodeState?.status ?? ''}:${props.nodeState?.finishedAt ?? ''}:${totalItems(props.nodeState)}:${!!props.runDataDiscarded}:${props.nodeState?.usageJson ?? ''}`,
)
const usage = computed(() => {
  if (!props.nodeState?.usageJson) return undefined
  try {
    const value: unknown = JSON.parse(props.nodeState.usageJson)
    if (
      typeof value === 'object' && value !== null
      && 'input_tokens' in value && typeof value.input_tokens === 'number'
      && 'output_tokens' in value && typeof value.output_tokens === 'number'
    ) {
      const cost = 'cost_micros' in value && typeof value.cost_micros === 'number'
        ? ` · $${(value.cost_micros / 1e6).toFixed(6)} estimated`
        : ''
      return `${value.input_tokens} input · ${value.output_tokens} output tokens${cost}`
    }
  } catch {
    return undefined
  }
  return undefined
})
</script>

<template>
  <div
    class="relative flex min-h-0 min-w-0"
    :class="mappingWidth ? 'flex-row' : 'flex-col'"
    :style="{ width: `${editorWidth + mappingWidth}px` }"
  >
    <PanelResizeHandle
      side="left"
      aria-label="Resize node editor"
      :aria-controls="editorId"
      :width="editorWidth"
      :min-width="minEditorWidth"
      :max-width="maxEditorWidth"
      @resize="preferredWidth = $event"
      @reset="preferredWidth = DEFAULT_EDITOR_WIDTH"
    />
    <section
      v-show="mappingRunId"
      :id="mappingPaneId"
      :aria-labelledby="`${mappingPaneId}-title`"
      class="min-w-0 shrink-0 overflow-auto overscroll-contain border-l bg-card px-4 py-3"
      :class="{ 'max-h-[min(33%,15rem)] border-b': !mappingWidth }"
      :style="{ width: mappingWidth ? `${mappingWidth}px` : undefined }"
    >
      <h2
        :id="`${mappingPaneId}-title`"
        ref="mappingHeading"
        class="text-sm font-semibold"
        tabindex="-1"
      >
        Input fields
      </h2>
      <p class="mt-1 mb-3 text-xs text-muted-foreground">
        Drag a field into a parameter that accepts expressions, or select a field to copy its expression.
      </p>
      <RunDataPanel
        v-if="mappingRunId"
        :key="mappingRunId"
        :run-id="mappingRunId"
        :node-id="nodeId"
        side="input"
        :version="version"
        mapping-only
      />
    </section>
    <aside
      :id="editorId"
      class="flex min-h-0 min-w-0 flex-1 flex-col overflow-auto border-l bg-card"
    >
      <header class="flex items-center gap-2 px-4 pt-3 pb-1">
        <NodeIcon
          :name="nodeType?.icon"
          class="size-5"
          :style="{ color: nodeType ? categoryStyle(nodeType.category).accent : 'var(--primary)' }"
        />
        <div class="flex min-w-0 flex-1 flex-col">
          <strong>{{ name || nodeType?.displayName || 'Unknown node' }}</strong>
          <small class="text-xs text-muted-foreground">{{ nodeId }}</small>
        </div>
        <StatusBadge
          v-if="nodeState"
          :status="nodeState.status === 'succeeded' && nodeState.errorCount ? 'succeeded_with_errors' : nodeState.status"
        />
        <Button
          v-if="!readonly && !protectFromDelete"
          title="Delete node"
          variant="ghost"
          size="icon-sm"
          class="text-destructive"
          aria-label="Delete node"
          @click="emit('delete')"
        >
          <Trash2 />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Close"
          @click="emit('close')"
        >
          <X />
        </Button>
      </header>
      <p
        v-if="nodeState?.finishedAt"
        class="mx-4 text-xs text-muted-foreground"
      >
        {{ totalItems(nodeState) }} items · {{ duration(nodeState.startedAt, nodeState.finishedAt) }}
        <template v-if="nodeState.attempts > 1">
          · {{ nodeState.attempts }} attempts
        </template>
        <template v-if="nodeState.errorCount">
          · {{ nodeState.errorCount }} errors
        </template>
      </p>
      <p
        v-if="nodeState?.retryAt"
        class="mx-4 text-xs text-muted-foreground"
      >
        Attempt {{ nodeState.attempts }} failed. Retrying at {{ formatTime(nodeState.retryAt) }}.
      </p>
      <ExecutionError
        v-if="runId && (nodeError || nodeState?.status === 'failed')"
        :key="runId"
        ref="errorPanel"
        :title="errorTitle"
        :message="nodeError"
        class="mx-4 mt-2"
      >
        <template
          v-if="nodeState?.error && assistant"
          #actions
        >
          <Button
            variant="link"
            size="sm"
            class="h-auto p-0"
            @click="assistant?.({ purpose: AssistantPurpose.EXPLAIN, nodeId, prompt: 'Explain this node error and suggest how to resolve it.' })"
          >
            Explain error
          </Button>
        </template>
      </ExecutionError>
      <ChildRuns
        v-if="runId && (nodeType?.type === 'core.executeFlow' || nodeType?.type === 'ai.agent')"
        :run-id="runId"
        :node-id="nodeId"
        :version="version"
      />
      <p
        v-if="usage"
        class="mx-4 text-xs text-muted-foreground"
      >
        {{ usage }}
      </p>
      <div
        v-if="!readonly && nodeType?.type !== 'core.note'"
        class="mx-4 mt-2 flex flex-wrap gap-1"
      >
        <Button
          size="sm"
          variant="outline"
          :disabled="busy"
          @click="emit('run', false)"
        >
          <Play /> Run through this node
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="busy || !canReuse"
          @click="emit('run', true)"
        >
          Run only this node
        </Button>
        <Button
          v-if="pinned"
          size="sm"
          variant="ghost"
          @click="emit('unpin')"
        >
          <PinOff /> Unpin
        </Button>
      </div>
      <Tabs
        v-model="tab"
        class="px-4 py-3"
      >
        <TabsList class="w-full">
          <TabsTrigger value="params">
            Parameters
          </TabsTrigger>
          <TabsTrigger value="settings">
            Settings
          </TabsTrigger>
          <TabsTrigger
            value="input"
            :disabled="!runId"
          >
            Input
          </TabsTrigger>
          <TabsTrigger
            value="output"
            :disabled="!runId"
          >
            Output
          </TabsTrigger>
          <TabsTrigger
            v-if="runId && nodeType?.type === 'ai.agent'"
            value="trace"
          >
            Trace
          </TabsTrigger>
        </TabsList>
        <TabsContent value="params">
          <div
            v-if="!readonly"
            class="mb-3 space-y-1"
          >
            <label
              :for="`display-name-${nodeId}`"
              class="text-sm font-medium"
            >Display name</label>
            <Input
              :id="`display-name-${nodeId}`"
              :model-value="name ?? ''"
              :placeholder="nodeType?.displayName"
              maxlength="120"
              @update:model-value="emit('update:name', String($event))"
            />
          </div>
          <Button
            v-if="mappableRunId"
            class="mb-3"
            variant="outline"
            size="sm"
            :aria-controls="mappingPaneId"
            :aria-expanded="!!mappingRunId"
            @click="toggleMapping"
          >
            {{ mappingRunId ? 'Hide input fields' : 'Map input fields' }}
          </Button>
          <NodeConfigPanel
            :node-id="nodeId"
            :node-type="nodeType"
            :config="config"
            :readonly="readonly"
            :run-id="runId"
            @update:config="emit('update:config', $event)"
          />
          <slot name="parameters" />
        </TabsContent>
        <TabsContent value="settings">
          <NodeSettingsPanel
            :settings="settings"
            :can-emit-empty-success="!!nodeType && outputPorts(nodeType, config, undefined, runtimePorts).some((port) => port !== ERROR)"
            :readonly="readonly"
            @update="emit('update:settings', $event)"
          />
        </TabsContent>
        <!-- Reka unmounts inactive tabs, so only the visible side loads data. -->
        <TabsContent
          v-if="runId"
          value="input"
        >
          <RunDataPanel
            v-model:highlighted="highlighted"
            :run-id="runId"
            :node-id="nodeId"
            side="input"
            :version="version"
            :is-trigger="nodeType?.trigger"
          />
        </TabsContent>
        <TabsContent
          v-if="runId"
          value="output"
        >
          <RunDataPanel
            v-model:highlighted="highlighted"
            :run-id="runId"
            :node-id="nodeId"
            side="output"
            :version="version"
            :can-pin="!readonly"
            @pin="(port, items) => emit('pin', port, items)"
          />
        </TabsContent>
        <TabsContent
          v-if="runId && nodeType?.type === 'ai.agent'"
          value="trace"
        >
          <AgentTrace
            :run-id="runId"
            :node-id="nodeId"
            :version="version"
          />
        </TabsContent>
      </Tabs>
    </aside>
  </div>
</template>
