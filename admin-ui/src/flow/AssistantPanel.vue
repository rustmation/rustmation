<script setup lang="ts">
import { equals } from '@bufbuild/protobuf'
import { Sparkles } from '@lucide/vue'
import { computed, onScopeDispose, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import { assistantClient, errorMessage, flowClient } from '@/api/client'
import CredentialPicker from '@/components/CredentialPicker.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from '@/components/ui/sheet'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { AssistantPurpose, type AssistantTraceNode } from '@/gen/rustmation/v1/assistant_pb'
import { ModelListPurpose } from '@/gen/rustmation/v1/credential_pb'
import { type Flow, FlowSchema } from '@/gen/rustmation/v1/flow_pb'
import { useFlowStore } from '@/stores/flows'

import { type AssistantEntry, draftChanges } from './assistant'
import AiModelField from './fields/AiModelField.vue'

type Turn = {
  role: 'user' | 'assistant'
  text: string
  evidence?: { runId: string; nodes: AssistantTraceNode[] }
}
type Proposal = { id: string; base: Flow; preview: Flow }

const props = defineProps<{
  draft: () => Flow
  applyDraft: (draft: Flow) => boolean
  entry?: AssistantEntry
  readonly?: boolean
  runId?: string
}>()
const emit = defineEmits<{ trace: [nodeId: string] }>()
const open = defineModel<boolean>('open', { required: true })
const flows = useFlowStore()
const providerTypes = computed(() => flows.typeMap.get('ai.chat')?.credentials
  .find((field) => field.field === 'credential')?.types ?? [])
const modes = [
  { mode: AssistantPurpose.EDIT, label: 'Build or edit a flow' },
  { mode: AssistantPurpose.EXPLAIN, label: 'Explain an execution' },
  { mode: AssistantPurpose.EXPRESSION, label: 'Write an expression' },
  { mode: AssistantPurpose.CONFIGURE, label: 'Configure from API docs' },
]
const modeOptions = modes.map(({ mode, label }) => ({ value: String(mode), label }))
const purpose = ref(AssistantPurpose.EDIT)
const prompt = ref('')
const docs = ref('')
const turns = ref<Turn[]>([])
const proposal = ref<Proposal>()
const expression = ref('')
const expressionSample = ref('')
const error = ref('')
const status = ref('')
const applying = ref(false)
const editingSettings = ref(false)
const credential = ref<string>()
const model = ref<string>()
const includeRunData = ref(false)
const settingsLoaded = ref(false)
const settingsBusy = ref(false)
const changed = computed(() => proposal.value && draftChanges(proposal.value.base, proposal.value.preview))
let active: AbortController | undefined

watch(() => props.entry, (entry) => {
  if (!entry || status.value) return
  purpose.value = entry.purpose
  prompt.value = entry.prompt ?? ''
}, { immediate: true })

watch(open, (visible) => {
  if (visible && !settingsLoaded.value) void loadSettings()
}, { immediate: true })

onScopeDispose(() => active?.abort())

function selectMode(value?: string) {
  const mode = modes.find((option) => String(option.mode) === value)
  if (mode) purpose.value = mode.mode
}

async function loadSettings() {
  settingsBusy.value = true
  error.value = ''
  try {
    const { settings } = await assistantClient.getAssistantSettings({})
    credential.value = settings?.credentialId || undefined
    model.value = settings?.model || undefined
    includeRunData.value = settings?.includeRunData ?? false
    settingsLoaded.value = true
    if (!credential.value) editingSettings.value = true
  } catch (failure) {
    error.value = errorMessage(failure)
  } finally {
    settingsBusy.value = false
  }
}

async function saveSettings() {
  settingsBusy.value = true
  error.value = ''
  try {
    await assistantClient.saveAssistantSettings({
      settings: { credentialId: credential.value, model: model.value, includeRunData: includeRunData.value },
    })
    editingSettings.value = !credential.value
  } catch (failure) {
    error.value = errorMessage(failure)
  } finally {
    settingsBusy.value = false
  }
}

function toggleSettings() {
  editingSettings.value = !editingSettings.value
  if (!editingSettings.value) void loadSettings()
}

async function ask() {
  const text = prompt.value.trim()
  if (!text || status.value || applying.value || !credential.value) return
  const base = props.draft()
  const history = turns.value.slice(-6).map(({ role, text }) => ({ role, text }))
  const runId = props.runId
  turns.value = [...turns.value.slice(-38), { role: 'user', text }]
  prompt.value = ''
  proposal.value = undefined
  expression.value = ''
  expressionSample.value = ''
  error.value = ''
  status.value = 'Submitting…'
  active = new AbortController()
  const { signal } = active
  try {
    for await (const event of assistantClient.chat({
      draft: base, prompt: text, history, purpose: purpose.value,
      runId, nodeId: props.entry?.nodeId, documentationUrl: docs.value.trim(),
    }, { signal, timeoutMs: 90000 })) {
      if (event.status === 'failed') {
        error.value = event.message || 'The assistant could not finish this request.'
      } else if (event.status === 'succeeded') {
        turns.value.push({
          role: 'assistant',
          text: event.message,
          evidence: runId && event.traceNodes.length ? { runId, nodes: event.traceNodes } : undefined,
        })
        expression.value = event.expression
        if (event.proposal) proposal.value = { id: event.jobId, base, preview: event.proposal }
      } else {
        status.value = event.status === 'running' ? 'Waiting for the model…' : 'Queued…'
      }
    }
  } catch (failure) {
    if (!signal.aborted) error.value = errorMessage(failure)
  } finally {
    status.value = ''
  }
}

async function apply() {
  const current = proposal.value
  if (!current || props.readonly || status.value || applying.value) return
  applying.value = true
  error.value = ''
  active = new AbortController()
  const { signal } = active
  try {
    const base = props.draft()
    const { draft } = await assistantClient.applyProposal({ jobId: current.id, draft: base }, { signal })
    if (signal.aborted) return
    if (!draft) throw new Error('The assistant did not return a draft.')
    if (!equals(FlowSchema, base, props.draft()) || !props.applyDraft(draft)) {
      throw new Error('The draft is no longer available or has changed. Request a fresh proposal.')
    }
    proposal.value = undefined
    turns.value.push({ role: 'assistant', text: 'Applied to the draft. Save the flow to keep these changes.' })
    open.value = false
    toast.success('Changes applied to draft', { description: 'Save the draft to keep them.' })
  } catch (failure) {
    if (!signal.aborted) error.value = errorMessage(failure)
  } finally {
    applying.value = false
  }
}

async function previewExpression() {
  try {
    const nodeId = props.entry?.nodeId
    const result = await flowClient.previewExpression({
      expression: expression.value, nodeId, runId: nodeId ? props.runId : undefined,
    })
    expressionSample.value = result.resultJson
  } catch (failure) {
    expressionSample.value = errorMessage(failure)
  }
}

async function copyExpression() {
  try {
    await navigator.clipboard.writeText(expression.value)
  } catch {
    error.value = 'Could not copy the expression.'
  }
}
</script>

<template>
  <Sheet v-model:open="open">
    <SheetContent class="flex flex-col gap-0 sm:max-w-lg">
      <SheetHeader class="border-b">
        <SheetTitle class="flex items-center gap-2">
          <Sparkles class="size-4 text-primary-text" /> Flow assistant
        </SheetTitle>
        <SheetDescription>Review a proposed change before adding it to your draft.</SheetDescription>
      </SheetHeader>
      <div class="flex items-center justify-between border-b px-4 py-2 text-xs">
        <span>{{ includeRunData ? 'Run samples can be shared' : 'Run samples are private' }}</span>
        <Button
          variant="ghost"
          size="sm"
          :disabled="settingsBusy"
          @click="toggleSettings"
        >
          {{ editingSettings ? 'Back to chat' : 'Assistant settings' }}
        </Button>
      </div>
      <p
        v-if="error"
        role="alert"
        class="mx-4 mt-2 rounded-md border border-destructive/30 bg-destructive/5 p-2 text-sm text-destructive"
      >
        {{ error }}
      </p>
      <form
        v-if="editingSettings"
        class="space-y-3 overflow-auto p-4 text-sm"
        @submit.prevent="saveSettings"
      >
        <div class="space-y-1">
          <label for="assistant-credential">Tenant AI provider</label>
          <CredentialPicker
            v-model="credential"
            input-id="assistant-credential"
            :types="providerTypes"
            :disabled="settingsBusy"
          />
        </div>
        <div class="space-y-1">
          <label for="assistant-model">Assistant model</label>
          <AiModelField
            v-model="model"
            input-id="assistant-model"
            :credential="credential"
            :purpose="ModelListPurpose.CHAT"
            :readonly="settingsBusy"
          />
        </div>
        <div class="flex items-center gap-2">
          <Switch
            id="assistant-run-data"
            v-model="includeRunData"
            :disabled="settingsBusy"
          />
          <label for="assistant-run-data">Share a small run input sample with the model</label>
        </div>
        <p class="text-xs text-muted-foreground">
          The assistant can use selected run statuses, error messages, and timing for context.
        </p>
        <Button
          :disabled="settingsBusy"
          type="submit"
        >
          Save assistant settings
        </Button>
        <Button
          v-if="credential"
          type="button"
          variant="ghost"
          @click="credential = undefined; saveSettings()"
        >
          Disconnect provider
        </Button>
      </form>
      <template v-else>
        <div
          class="min-h-0 flex-1 space-y-3 overflow-auto p-4"
          aria-live="polite"
        >
          <p
            v-if="!turns.length"
            class="text-sm text-muted-foreground"
          >
            Describe the automation you want, or select a run to ask what happened.
          </p>
          <div
            v-for="(turn, index) in turns"
            :key="index"
            class="space-y-2 break-words text-sm"
            :class="turn.role === 'user' ? 'ml-6 rounded-md bg-muted p-3' : 'mr-6'"
          >
            <p class="whitespace-pre-wrap">
              {{ turn.text }}
            </p>
            <ul
              v-if="turn.evidence?.runId === runId && turn.evidence"
              class="flex flex-wrap gap-1"
              aria-label="Trace evidence"
            >
              <li
                v-for="node in turn.evidence.nodes"
                :key="node.nodeId"
              >
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  @click="emit('trace', node.nodeId); open = false"
                >
                  Trace: {{ node.name }}
                </Button>
              </li>
            </ul>
          </div>
          <p
            v-if="status"
            role="status"
            class="text-sm text-muted-foreground"
          >
            {{ status }}
          </p>
          <article
            v-if="proposal && changed"
            class="space-y-2 border-l-2 border-primary bg-muted/40 p-3 text-sm"
          >
            <h3 class="font-semibold">
              Proposed draft
            </h3>
            <p v-if="proposal.base.name !== proposal.preview.name">
              Rename to {{ proposal.preview.name }}
            </p>
            <ul class="space-y-1 font-mono text-xs">
              <li
                v-for="node in changed.added"
                :key="node.id"
              >
                + {{ node.id }} ({{ node.type }})
              </li>
              <li
                v-for="node in changed.changed"
                :key="node.id"
              >
                ~ {{ node.id }} ({{ node.type }})
              </li>
              <li
                v-for="node in changed.removed"
                :key="node.id"
              >
                − {{ node.id }} ({{ node.type }})
              </li>
            </ul>
            <p class="text-xs text-muted-foreground">
              {{ changed.addedConnections }} connections added, {{ changed.removedConnections }} removed
            </p>
            <div class="flex gap-2">
              <Button
                size="sm"
                :disabled="readonly || !!status || applying"
                @click="apply"
              >
                Apply to draft
              </Button>
              <Button
                size="sm"
                variant="ghost"
                :disabled="applying"
                @click="proposal = undefined"
              >
                Discard
              </Button>
            </div>
          </article>
          <article
            v-if="expression"
            class="space-y-2"
          >
            <pre class="whitespace-pre-wrap break-words rounded-md border bg-muted p-2 text-xs">{{ expression }}</pre>
            <p
              v-if="expressionSample"
              class="break-words text-xs text-muted-foreground"
            >
              {{ expressionSample }}
            </p>
            <div class="flex flex-wrap gap-2">
              <Button
                v-if="entry?.useExpression && !readonly"
                size="sm"
                @click="entry.useExpression(expression); open = false"
              >
                Use expression
              </Button>
              <Button
                variant="outline"
                size="sm"
                @click="previewExpression"
              >
                Preview expression
              </Button>
              <Button
                variant="ghost"
                size="sm"
                @click="copyExpression"
              >
                Copy
              </Button>
            </div>
          </article>
        </div>
        <form
          class="space-y-2 border-t p-4"
          @submit.prevent="ask"
        >
          <SimpleSelect
            :options="modeOptions"
            :model-value="String(purpose)"
            :disabled="!!status"
            @update:model-value="selectMode"
          />
          <Input
            v-if="purpose === AssistantPurpose.CONFIGURE"
            v-model="docs"
            type="url"
            placeholder="Public API documentation URL"
            aria-label="Documentation URL"
          />
          <Textarea
            v-model="prompt"
            aria-label="Message to assistant"
            placeholder="Describe what you want to do…"
            maxlength="8000"
            rows="3"
          />
          <Button
            type="submit"
            :disabled="!!status || applying || !prompt.trim() || !credential"
          >
            Ask assistant
          </Button>
        </form>
      </template>
    </SheetContent>
  </Sheet>
</template>
