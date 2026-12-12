<script lang="ts">
import { flowClient } from '@/api/client'
import type { ExpressionFunction } from '@/gen/wormation/v1/flow_pb'

let catalog: Promise<ExpressionFunction[]> | undefined

function expressionCatalog() {
  catalog ??= flowClient.listExpressionFunctions({}).then(({ functions }) => functions).catch((error: unknown) => {
    catalog = undefined
    throw error
  })
  return catalog
}
</script>

<script setup lang="ts">
import { autocompletion, closeCompletion } from '@codemirror/autocomplete'
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands'
import { bracketMatching } from '@codemirror/language'
import { EditorView, keymap, placeholder } from '@codemirror/view'
import { computed, inject, onBeforeUnmount, useTemplateRef, watch } from 'vue'

import { errorMessage } from '@/api/client'
import { DATA_FIELD, dataFields, expressionInputPage, expressionNodes } from '../dataMapping'
import { codeAppearance, expressionAppearance } from './codeAppearance'
import { activeExpression, expressionCompletion, expressionLanguage } from './expressionLanguage'

const props = defineProps<{ label: string; inputId?: string; expanded?: boolean }>()
const model = defineModel<string>({ required: true })
const emit = defineEmits<{ focus: []; catalogError: [message: string] }>()
const input = inject(expressionInputPage)
const nodes = inject(expressionNodes)
const fields = computed(() => dataFields(input?.value?.items ?? []))
const container = useTemplateRef('container')
let editor: EditorView | undefined
let functions: ExpressionFunction[] = []

function insert(expression: string) {
  if (!editor) return false
  const { from, to } = editor.state.selection.main
  const inside = activeExpression(editor.state.sliceDoc(0, from))
  const source = inside && !inside.quote ? expression.slice(2, -2).trim() : expression
  editor.dispatch({ changes: { from, to, insert: source }, selection: { anchor: from + source.length } })
  editor.focus()
  return true
}

function insertPlaceholder() {
  if (!editor) return
  const { from, to } = editor.state.selection.main
  editor.dispatch({ changes: { from, to, insert: '{{  }}' }, selection: { anchor: from + 3 } })
  editor.focus()
}

defineExpose({ insert, insertPlaceholder })

watch(container, (parent) => {
  if (!parent) return
  editor = new EditorView({
    parent,
    doc: model.value,
    extensions: [
      expressionLanguage, codeAppearance, expressionAppearance, bracketMatching(), history(),
      keymap.of([...defaultKeymap, ...historyKeymap]),
      autocompletion({
        override: [(context) => expressionCompletion(context, functions, fields.value, nodes?.value ?? [])],
        maxRenderedOptions: 8,
        activateOnTypingDelay: 20,
        interactionDelay: 0,
      }),
      placeholder('Text or {{ $json.field }}'),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({ 'aria-label': props.label, ...(props.inputId ? { id: props.inputId } : {}) }),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) model.value = update.state.doc.toString()
      }),
      EditorView.domEventHandlers({
        focus: () => { emit('focus') },
        dragover: (event) => {
          if (!event.dataTransfer?.types.includes(DATA_FIELD)) return false
          event.preventDefault()
          return true
        },
        drop: (event, view) => {
          const expression = event.dataTransfer?.getData(DATA_FIELD)
          if (!expression) return false
          event.stopPropagation()
          const position = view.posAtCoords({ x: event.clientX, y: event.clientY })
          if (position !== null) view.dispatch({ selection: { anchor: position } })
          return insert(expression)
        },
      }),
    ],
  })
  void expressionCatalog().then((value) => { functions = value }).catch((error: unknown) => {
    if (editor) emit('catalogError', errorMessage(error))
  })
})

watch(model, (value) => {
  if (!editor || editor.state.doc.toString() === value) return
  editor.dispatch({ changes: { from: 0, to: editor.state.doc.length, insert: value } })
})
watch([() => input?.value, () => nodes?.value], () => {
  if (editor) closeCompletion(editor)
})

onBeforeUnmount(() => {
  editor?.destroy()
  editor = undefined
})
</script>

<template>
  <div
    ref="container"
    class="expression-editor rounded-md border bg-background"
    :class="{ expanded }"
  />
</template>

<style scoped>
.expression-editor :deep(.cm-content) {
  padding: 0.4rem 0.55rem;
  font: inherit;
  font-family: var(--font-mono, monospace);
  font-size: 0.8rem;
}
.expression-editor :deep(.cm-editor) {
  max-height: 9rem;
}
.expression-editor.expanded :deep(.cm-editor) {
  min-height: 7rem;
  max-height: 35vh;
}
.expression-editor :deep(.cm-scroller) {
  overflow: auto;
}
</style>
