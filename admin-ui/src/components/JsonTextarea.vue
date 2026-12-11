<script setup lang="ts">
import { computed, ref } from 'vue'

import { jsonTokens } from '@/lib/jsonHighlight'
import { cn } from '@/lib/utils'

/**
 * Textarea with JSON highlighting: the text is drawn by a highlighted layer behind a
 * transparent textarea, so editing, selection and undo stay native.
 */
const props = defineProps<{ id?: string; class?: string; placeholder?: string; ariaLabel?: string; ariaInvalid?: boolean; maxlength?: number | string; required?: boolean }>()
const emit = defineEmits<{ blur: [event: FocusEvent] }>()
const model = defineModel<string>({ default: '' })
const layer = ref<HTMLElement>()
// A trailing newline needs a character after it to take up a line in the layer.
const tokens = computed(() => jsonTokens(model.value.endsWith('\n') ? `${model.value} ` : model.value))

function syncScroll(event: Event) {
  const area = event.target as HTMLTextAreaElement
  if (!layer.value) return
  layer.value.scrollTop = area.scrollTop
  layer.value.scrollLeft = area.scrollLeft
}
</script>

<template>
  <div :class="cn('json-textarea relative min-h-32 rounded-md border border-input bg-transparent shadow-xs focus-within:border-ring focus-within:ring-[3px] focus-within:ring-ring/50 aria-invalid:border-destructive', props.class)">
    <pre
      ref="layer"
      class="layer"
      aria-hidden="true"
    ><span
      v-for="(token, i) in tokens"
      :key="i"
      :class="`json-${token.kind}`"
    >{{ token.text }}</span></pre>
    <textarea
      :id="id"
      v-model="model"
      class="editor"
      :placeholder="placeholder"
      :aria-label="ariaLabel"
      :aria-invalid="ariaInvalid || undefined"
      :maxlength="maxlength"
      :required="required"
      spellcheck="false"
      autocomplete="off"
      autocapitalize="off"
      @scroll="syncScroll"
      @blur="emit('blur', $event)"
    />
  </div>
</template>

<style scoped>
.layer,
.editor {
  position: absolute;
  inset: 0;
  box-sizing: border-box;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0.5rem 0.75rem;
  border: 0;
  font: 0.8rem/1.5 ui-monospace, SFMono-Regular, Menlo, monospace;
  letter-spacing: normal;
  tab-size: 2;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  overflow: auto;
}
.layer {
  pointer-events: none;
  scrollbar-width: none;
}
.layer::-webkit-scrollbar {
  display: none;
}
.editor {
  resize: none;
  background: transparent;
  color: transparent;
  caret-color: var(--foreground);
  outline: none;
}
.editor::placeholder {
  color: var(--muted-foreground);
}
.editor::selection {
  background: color-mix(in srgb, var(--primary) 28%, transparent);
  color: transparent;
}
</style>
