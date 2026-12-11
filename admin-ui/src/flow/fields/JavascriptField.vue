<script setup lang="ts">
import { autocompletion, completeFromList } from '@codemirror/autocomplete'
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands'
import { javascript } from '@codemirror/lang-javascript'
import { bracketMatching, defaultHighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { EditorView, keymap } from '@codemirror/view'
import { onMounted, onUnmounted, ref, watch } from 'vue'

const props = defineProps<{ inputId: string; readonly?: boolean }>()
const model = defineModel<string>({ default: '' })
const element = ref<HTMLElement>()
let editor: EditorView | undefined

onMounted(() => {
  editor = new EditorView({
    doc: model.value,
    parent: element.value,
    extensions: [
      javascript(), history(), bracketMatching(), syntaxHighlighting(defaultHighlightStyle),
      keymap.of(props.readonly ? [] : [...defaultKeymap, ...historyKeymap]),
      autocompletion({ override: [completeFromList([
        { label: 'items', detail: 'array of input objects', type: 'variable' },
        { label: '$json', detail: 'current item in each-item mode', type: 'variable' },
        { label: '$index', detail: 'zero-based index in each-item mode', type: 'variable' },
        { label: 'fetch', detail: '(url) → { status, body }', type: 'function' },
        { label: 'expr', detail: '(name, ...args) → Rustmation expression function', type: 'function' },
      ])] }),
      EditorView.editable.of(!props.readonly),
      EditorView.contentAttributes.of({ id: props.inputId, 'aria-label': 'JavaScript' }),
      EditorView.lineWrapping,
      EditorView.updateListener.of((update) => {
        if (update.docChanged) model.value = update.state.doc.toString()
      }),
    ],
  })
})

watch(model, (source) => {
  if (editor && source !== editor.state.doc.toString()) {
    editor.dispatch({ changes: { from: 0, to: editor.state.doc.length, insert: source } })
  }
})
onUnmounted(() => editor?.destroy())
</script>

<template>
  <div
    ref="element"
    class="min-w-0 overflow-hidden rounded-md border bg-background text-xs [&_.cm-content]:min-h-32 [&_.cm-scroller]:max-h-96"
  />
</template>
