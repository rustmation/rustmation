<script setup lang="ts">
import { PinOff, Play, Trash2, X } from '@lucide/vue'
import { computed, inject, ref, watch } from 'vue'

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
import RunDataPanel from './RunDataPanel.vue'
import ChildRuns from './ChildRuns.vue'
import AgentTrace from './AgentTrace.vue'
import { duration, formatTime, totalItems } from './runview'
import { editorAssistant } from './assistant'
import { categoryStyle } from './nodeCategories'
import type { Config } from './schema'

const props = defineProps<{
  nodeId: string
  nodeType?: NodeType
  config: Config
  settings?: NodeSettings
  readonly?: boolean
  protectFromDelete?: boolean
  runId?: string
  runDataDiscarded?: boolean
  nodeState?: NodeRunState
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
const assistant = inject(editorAssistant)
const showMapping = ref(false)
const highlighted = ref<number>()
// Jump to the output once the node has run, like n8n.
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
  <aside class="flex w-[420px] min-w-0 flex-col overflow-auto border-l bg-card">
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
    <Button
      v-if="runId && nodeState?.error && assistant"
      variant="ghost"
      size="sm"
      class="mx-4 mt-1 self-start"
      @click="assistant({ purpose: AssistantPurpose.EXPLAIN, nodeId, prompt: 'Explain this node error and suggest how to resolve it.' })"
    >
      Explain error
    </Button>
    <p
      v-if="nodeState?.retryAt"
      class="mx-4 text-xs text-muted-foreground"
    >
      Attempt {{ nodeState.attempts }} failed. Retrying at {{ formatTime(nodeState.retryAt) }}.
    </p>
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
        <Play /> Execute up to here
      </Button>
      <Button
        size="sm"
        variant="outline"
        :disabled="busy || !canReuse"
        @click="emit('run', true)"
      >
        Execute step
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
        <div
          v-if="runId && !readonly && !nodeType?.trigger"
          class="mb-3 rounded-md border p-2"
        >
          <Button
            variant="ghost"
            size="sm"
            :aria-expanded="showMapping"
            @click="showMapping = !showMapping"
          >
            {{ showMapping ? 'Hide input fields' : 'Map input fields' }}
          </Button>
          <RunDataPanel
            v-if="showMapping"
            :run-id="runId"
            :node-id="nodeId"
            side="input"
            :version="version"
            mapping-only
          />
        </div>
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
</template>
