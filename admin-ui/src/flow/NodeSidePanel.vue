<script setup lang="ts">
import { PinOff, Play, StepForward, Trash2, X } from '@lucide/vue'
import { useStorage } from '@vueuse/core'
import { computed, inject, nextTick, provide, ref, shallowRef, useId, useTemplateRef, watch } from 'vue'

import NodeIcon from '@/components/NodeIcon.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import SimpleSelect, { type Option } from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import type { NodeSettings, NodeType } from '@/gen/wormation/v1/flow_pb'
import type { NodeRunState } from '@/gen/wormation/v1/run_pb'
import { AssistantPurpose } from '@/gen/wormation/v1/assistant_pb'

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
import { expressionInputPage, expressionNodes, mappingTarget, type InputPage } from './dataMapping'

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
  canTest?: boolean
  testPackageFlow?: boolean
  inputSources: { id: string; label: string }[]
  inputTriggers: Option[]
  inputTrigger?: string
  upstreamNodes: Option[]
  inputRun?: boolean
  runFinished?: boolean
  inputError?: string
  canAttachRecorded?: boolean
  recordedRunId?: string
  recordedWiringMatches?: boolean
  paused?: boolean
}>()
const emit = defineEmits<{
  'update:config': [Config]; 'update:settings': [NodeSettings]; 'update:name': [string]
  run: [action: 'input' | 'test']; pin: [port: string, items: unknown[]]; unpin: []
  'update:input-trigger': [id?: string]
  close: []; delete: []; 'attach-recorded': []
}>()

const tab = ref('params')
const errorPanel = useTemplateRef<InstanceType<typeof ExecutionError>>('errorPanel')
const nodeError = computed(() => props.nodeState?.error.trim() ? props.nodeState.error : props.runError ?? '')
const errorTitle = computed(() => {
  if (props.nodeState?.retryAt) return 'Last attempt failed'
  if (props.nodeState?.status === 'failed') return 'Node failed'
  return 'Node error'
})
const errorDetails = computed(() => [
  { label: 'Run ID', value: props.runId ?? '' },
  { label: 'Node', value: props.name?.trim() || props.nodeType?.displayName || props.nodeId },
].filter(({ value }) => value))

function openOutput() {
  if (props.runId) tab.value = 'output'
}

function openInput() {
  tab.value = canMap.value ? 'params' : 'input'
  showMapping.value = true
}

function openRecordedData() {
  if (props.nodeType?.trigger) tab.value = 'recorded-output'
  else if (!props.recordedWiringMatches) tab.value = 'recorded-input'
  else openInput()
}

function focusError() {
  errorPanel.value?.focus()
}

defineExpose({ openOutput, openInput, openRecordedData, focusError })

const assistant = inject(editorAssistant)
const showMapping = ref(true)
const inputPage = shallowRef<InputPage>()
const insertField = shallowRef<(expression: string) => boolean>()
provide(mappingTarget, (insert) => { insertField.value = insert })
provide(expressionInputPage, computed(() => {
  const page = inputPage.value
  return page?.runId === mappingRunId.value && paneVisible.value ? page : undefined
}))
provide(expressionNodes, computed(() => props.upstreamNodes))
const mappingPaneId = useId()
const mappingHeading = useTemplateRef<HTMLHeadingElement>('mappingHeading')
const editorId = useId()
const canMap = computed(() => !props.readonly && !props.nodeType?.trigger && !!props.inputSources.length)
const paneVisible = computed(() => tab.value === 'params' && showMapping.value && canMap.value)
const mappedHistory = computed(() => props.recordedWiringMatches ? props.recordedRunId : undefined)
const mappingRunId = computed(() => paneVisible.value ? mappedHistory.value ?? props.runId : undefined)
watch(mappingRunId, () => { inputPage.value = undefined })
watch(() => props.recordedRunId, (id) => {
  if (!id && tab.value.startsWith('recorded-')) tab.value = 'params'
})

const DEFAULT_EDITOR_WIDTH = 420
const MIN_EDITOR_WIDTH = 320
const MAX_EDITOR_WIDTH = 900
const DEFAULT_MAPPING_WIDTH = 280
const MIN_MAPPING_WIDTH = 240
const preferredEditorWidth = useStorage('rustmation.node-panel.width', DEFAULT_EDITOR_WIDTH)
const preferredMappingWidth = useStorage('rustmation.node-panel.input-width', DEFAULT_MAPPING_WIDTH)
const sideBySide = computed(() => paneVisible.value && props.maxWidth >= MIN_EDITOR_WIDTH + DEFAULT_MAPPING_WIDTH)
// Size the editor first so resizing Input cannot squeeze the Parameters pane.
const editorWidthLimit = computed(() => Math.min(MAX_EDITOR_WIDTH, props.maxWidth - (sideBySide.value ? MIN_MAPPING_WIDTH : 0)))
const minEditorWidth = computed(() => Math.min(MIN_EDITOR_WIDTH, editorWidthLimit.value))
const editorWidth = computed(() => {
  const preferred = Number.isFinite(preferredEditorWidth.value) ? preferredEditorWidth.value : DEFAULT_EDITOR_WIDTH
  return Math.round(Math.min(editorWidthLimit.value, Math.max(minEditorWidth.value, preferred)))
})
const maxMappingWidth = computed(() => props.maxWidth - editorWidth.value)
const mappingWidth = computed(() => {
  if (!sideBySide.value) return 0
  const preferred = Number.isFinite(preferredMappingWidth.value) ? preferredMappingWidth.value : DEFAULT_MAPPING_WIDTH
  return Math.round(Math.min(maxMappingWidth.value, Math.max(MIN_MAPPING_WIDTH, preferred)))
})
const maxEditorWidth = computed(() => Math.min(MAX_EDITOR_WIDTH, props.maxWidth - mappingWidth.value))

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
const inputVersion = computed(() => `${props.runFinished}:${props.runDataDiscarded}`)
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
      v-if="mappingWidth"
      side="left"
      aria-label="Resize input pane"
      :aria-controls="mappingPaneId"
      :width="mappingWidth"
      :min-width="MIN_MAPPING_WIDTH"
      :max-width="maxMappingWidth"
      @resize="preferredMappingWidth = $event"
      @reset="preferredMappingWidth = DEFAULT_MAPPING_WIDTH"
    />
    <section
      v-show="paneVisible"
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
        Input
      </h2>
      <p class="mt-1 mb-3 text-xs text-muted-foreground">
        Select a field to insert it into the last focused parameter, or drag it to a parameter.
      </p>
      <div class="mb-3 space-y-2 border-b pb-3">
        <SimpleSelect
          v-if="inputTriggers.length > 1"
          :options="inputTriggers"
          :model-value="inputTrigger"
          aria-label="Trigger to load input from"
          @update:model-value="emit('update:input-trigger', $event)"
        />
        <Button
          size="sm"
          variant="outline"
          :disabled="busy || !inputTrigger"
          @click="emit('run', 'input')"
        >
          <StepForward /> {{ inputRun && busy ? 'Loading input…' : 'Load input' }}
        </Button>
        <p class="text-xs text-muted-foreground">
          Runs upstream steps and stops before this node.
        </p>
        <p
          v-if="!inputTriggers.length"
          class="text-xs text-muted-foreground"
        >
          Connect the upstream steps to a trigger.
        </p>
      </div>
      <ul
        v-if="!mappingRunId"
        class="space-y-1 text-xs text-muted-foreground"
      >
        <li
          v-for="source in inputSources"
          :key="source.id"
        >
          {{ source.label }}
        </li>
      </ul>
      <p
        v-if="inputRun && inputError"
        class="text-xs text-destructive"
        role="status"
      >
        Upstream run failed: {{ inputError }}
      </p>
      <RunDataPanel
        v-if="mappingRunId && (mappedHistory || !inputRun || runFinished)"
        :key="mappingRunId"
        :run-id="mappingRunId"
        :node-id="nodeId"
        side="input"
        :version="mappedHistory ? 'recorded' : inputVersion"
        :insert-field="insertField"
        mapping-only
        @sample="inputPage = $event"
      />
    </section>
    <PanelResizeHandle
      side="left"
      aria-label="Resize node editor"
      :aria-controls="editorId"
      :width="editorWidth"
      :min-width="minEditorWidth"
      :max-width="maxEditorWidth"
      :style="{ marginLeft: `${mappingWidth}px` }"
      @resize="preferredEditorWidth = $event"
      @reset="preferredEditorWidth = DEFAULT_EDITOR_WIDTH"
    />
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
        <span
          v-else-if="inputRun && runFinished"
          class="text-xs text-muted-foreground"
        >Not run</span>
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
        {{ totalItems(nodeState) }} items
        <template v-if="nodeState.reusedFrom">
          · Reused from an earlier execution
        </template>
        <template v-else>
          · {{ duration(nodeState.startedAt, nodeState.finishedAt) }}
          <template v-if="nodeState.attempts > 1">
            · {{ nodeState.attempts }} attempts
          </template>
          <template v-if="nodeState.errorCount">
            · {{ nodeState.errorCount }} errors
          </template>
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
        :key="`${runId}:${nodeId}`"
        ref="errorPanel"
        :title="errorTitle"
        :message="nodeError"
        :details="errorDetails"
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
        v-if="!readonly && (canMap || nodeType?.trigger || pinned)"
        class="mx-4 mt-2 flex flex-wrap gap-1"
      >
        <Button
          v-if="canMap || nodeType?.trigger"
          size="sm"
          :disabled="busy || !canTest"
          @click="emit('run', 'test')"
        >
          <Play /> {{ testPackageFlow ? 'Test flow from here' : 'Test this node' }}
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
      <p
        v-if="canMap && !canTest && !busy && !recordedRunId"
        class="mx-4 mt-2 text-xs text-muted-foreground"
      >
        {{ runDataDiscarded ? 'The last run discarded its data.' : 'No reusable input is available.' }} Use Load input to get items for this node.
      </p>
      <p
        v-if="recordedRunId && !paused"
        class="mx-4 mt-2 text-xs text-muted-foreground"
      >
        <template v-if="!recordedWiringMatches">
          Input wiring changed. Recorded input is available for inspection.
        </template>
        <template v-else-if="canTest && !nodeType?.trigger">
          Test this node uses recorded input and can perform external actions.
        </template>
        <template v-else-if="!nodeType?.trigger">
          Testing requires recorded input items and an enabled, unpinned node.
        </template>
      </p>
      <div
        v-if="canAttachRecorded"
        class="mx-4 mt-2"
      >
        <Button
          size="sm"
          variant="secondary"
          @click="emit('attach-recorded')"
        >
          Use execution data in editor
        </Button>
      </div>
      <Tabs
        v-model="tab"
        class="px-4 py-3"
      >
        <TabsList class="h-auto w-full flex-wrap">
          <TabsTrigger value="params">
            Parameters
          </TabsTrigger>
          <TabsTrigger value="settings">
            Settings
          </TabsTrigger>
          <TabsTrigger
            v-if="!canMap"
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
            v-if="recordedRunId && !recordedWiringMatches"
            value="recorded-input"
          >
            Recorded input
          </TabsTrigger>
          <TabsTrigger
            v-if="recordedRunId"
            value="recorded-output"
          >
            Recorded output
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
            v-if="canMap"
            class="mb-3"
            variant="outline"
            size="sm"
            :aria-controls="mappingPaneId"
            :aria-expanded="paneVisible"
            @click="toggleMapping"
          >
            {{ paneVisible ? 'Hide input' : 'Show input' }}
          </Button>
          <NodeConfigPanel
            :node-id="nodeId"
            :node-type="nodeType"
            :config="config"
            :readonly="readonly"
            :run-id="mappedHistory ?? runId"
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
          v-if="runId && !canMap"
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
          v-if="recordedRunId && !recordedWiringMatches"
          value="recorded-input"
        >
          <RunDataPanel
            :run-id="recordedRunId"
            :node-id="nodeId"
            side="input"
            version="recorded"
          />
        </TabsContent>
        <TabsContent
          v-if="recordedRunId"
          value="recorded-output"
        >
          <RunDataPanel
            :run-id="recordedRunId"
            :node-id="nodeId"
            side="output"
            version="recorded"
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
