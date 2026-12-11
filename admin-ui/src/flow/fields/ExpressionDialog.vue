<script setup lang="ts">
import { autocompletion, type Completion, type CompletionContext } from '@codemirror/autocomplete'
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands'
import { javascript } from '@codemirror/lang-javascript'
import { bracketMatching, defaultHighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { EditorView, keymap } from '@codemirror/view'
import { inject, onUnmounted, ref, watch } from 'vue'

import JsonView from '@/components/JsonView.vue'
import { errorMessage, flowClient, runClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DataSide } from '@/gen/rustmation/v1/run_pb'
import { editorEnvironment } from '../environment'

const props = defineProps<{ value?: string; nodeId: string; runId?: string; assistantAvailable?: boolean }>()
const environment = inject(editorEnvironment, ref(''))
const emit = defineEmits<{ apply: [value: string]; close: []; ask: [source: string] }>()
const source = ref(props.value?.includes('{{') ? props.value : `{{ ${props.value ? JSON.stringify(props.value) : '$json'} }}`)
const container = ref<HTMLDivElement>()
const completions = ref<Completion[]>([])
const inputFields = ref<Completion[]>([])
const result = ref('')
const error = ref('')
const hint = ref('')
const pending = ref(true)
const controller = new AbortController()
let editor: EditorView | undefined

function complete(context: CompletionContext) {
  const field = context.matchBefore(/\$json\.[\w$]*/)
  if (field && inputFields.value.length) return { from: field.from, options: inputFields.value }
  const word = context.matchBefore(/[\w$]*/)
  if (!word || (!context.explicit && word.from === word.to)) return null
  const method = word.from > 0 && context.state.sliceDoc(word.from - 1, word.from) === '.'
  return {
    from: word.from,
    options: method ? completions.value : [
      ...completions.value, ...inputFields.value,
      ...['$json', '$input', '$run', '$vars', '$now', '$itemIndex'].map((label) => ({ label, type: 'variable' })),
    ],
  }
}

async function loadCompletions() {
  try {
    const { functions } = await flowClient.listExpressionFunctions({}, { signal: controller.signal })
    completions.value = functions.map(({ name, signature, description }) => ({
      label: name, detail: signature, info: description, type: 'function', apply: `${name}(`,
    }))
  } catch (error) {
    if (!controller.signal.aborted) hint.value = errorMessage(error)
  }
}

async function loadFields(runId: string) {
  try {
    const page = await runClient.getNodeData({ runId, nodeId: props.nodeId, side: DataSide.INPUT, limit: 1 }, { signal: controller.signal })
    const items: unknown = JSON.parse(page.itemsJson)
    if (!Array.isArray(items)) return
    const first: unknown = items[0]
    if (!first || typeof first !== 'object' || Array.isArray(first)) return
    inputFields.value = Object.keys(first).slice(0, 100).map((field) => {
      const path = /^[\w$]+$/.test(field) ? `$json.${field}` : `$json[${JSON.stringify(field)}]`
      return { label: path, type: 'property' }
    })
  } catch (error) {
    if (!controller.signal.aborted) hint.value = errorMessage(error)
  }
}

watch(container, (parent) => {
  editor?.destroy()
  editor = undefined
  if (!parent) return
  editor = new EditorView({
    parent,
    doc: source.value,
    extensions: [
      javascript(),
      syntaxHighlighting(defaultHighlightStyle),
      bracketMatching(),
      history(),
      keymap.of([...defaultKeymap, ...historyKeymap]),
      autocompletion({ override: [complete], maxRenderedOptions: 8 }),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({ 'aria-label': 'Expression' }),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) source.value = update.state.doc.toString()
      }),
    ],
  })
})

watch([source, () => props.runId, environment], ([expression, runId, environment], _, cleanup) => {
  const request = new AbortController()
  pending.value = true
  error.value = ''
  const delay = setTimeout(async () => {
    try {
      const response = await flowClient.previewExpression({ expression, runId, nodeId: props.nodeId, environment }, { signal: request.signal })
      if (!request.signal.aborted) {
        const value: unknown = JSON.parse(response.resultJson)
        result.value = JSON.stringify(value, null, 2)
      }
    } catch (err) {
      if (!request.signal.aborted) error.value = errorMessage(err)
    } finally {
      if (!request.signal.aborted) pending.value = false
    }
  }, 250)
  cleanup(() => {
    clearTimeout(delay)
    request.abort()
  })
}, { immediate: true })

void loadCompletions()
if (props.runId) void loadFields(props.runId)
onUnmounted(() => {
  controller.abort()
  editor?.destroy()
})
</script>

<template>
  <Dialog
    :open="true"
    @update:open="!$event && emit('close')"
  >
    <DialogContent class="sm:max-w-2xl">
      <DialogHeader>
        <DialogTitle>Edit expression</DialogTitle>
        <DialogDescription>Preview uses {{ runId ? 'the first input item of the current execution' : 'an empty input item' }}. Use Ctrl+Space to see functions and fields.</DialogDescription>
      </DialogHeader>
      <div
        ref="container"
        class="expression-editor rounded-md border bg-background"
      />
      <div class="space-y-1">
        <h3 class="text-sm font-medium">
          Preview
        </h3>
        <p
          v-if="hint"
          class="text-xs text-muted-foreground"
        >
          {{ hint }}
        </p>
        <p
          v-if="pending || error"
          role="status"
          class="text-sm"
          :class="error ? 'text-destructive' : 'text-muted-foreground'"
        >
          {{ error || 'Evaluating…' }}
        </p>
        <JsonView
          v-else
          class="max-h-48 overflow-auto rounded-md border bg-muted p-2 text-sm"
          :text="result"
        />
      </div>
      <DialogFooter>
        <Button
          v-if="assistantAvailable"
          variant="outline"
          @click="emit('ask', source)"
        >
          Ask AI
        </Button>
        <Button
          variant="ghost"
          @click="emit('close')"
        >
          Cancel
        </Button>
        <Button
          :disabled="!source.trim()"
          @click="emit('apply', source.includes('{{') ? source : `{{ ${source} }}`)"
        >
          Apply expression
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>

<style scoped>
.expression-editor :deep(.cm-content) {
  min-height: 5rem;
  padding: 0.6rem;
  font: inherit;
  font-family: var(--font-mono, monospace);
}
.expression-editor :deep(.cm-editor) {
  max-height: 35vh;
}
.expression-editor :deep(.cm-scroller) {
  overflow: auto;
}
</style>
