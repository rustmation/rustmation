<script setup lang="ts">
import { Braces } from '@lucide/vue'
import { defineAsyncComponent, inject, ref } from 'vue'

import { Button } from '@/components/ui/button'
import { AssistantPurpose } from '@/gen/wormation/v1/assistant_pb'
import { editorAssistant } from '../assistant'

const ExpressionDialog = defineAsyncComponent(() => import('./ExpressionDialog.vue'))
const props = defineProps<{ value?: string; nodeId: string; runId?: string; disabled?: boolean; templateMode?: boolean }>()
const emit = defineEmits<{ apply: [value: string] }>()
const open = ref(false)
const assistant = inject(editorAssistant)

function ask(expression: string) {
  open.value = false
  assistant?.({
    purpose: AssistantPurpose.EXPRESSION,
    nodeId: props.nodeId,
    prompt: `Help me write a Wormation expression for this field. Current expression: ${expression}`,
    useExpression: (value) => emit('apply', value.includes('{{') ? value : `{{ ${value} }}`),
  })
}
</script>

<template>
  <Button
    :title="templateMode ? 'Expand expression and preview' : 'Edit expression'"
    :aria-label="templateMode ? 'Expand expression and preview' : 'Edit expression'"
    variant="ghost"
    size="icon-sm"
    :disabled="disabled"
    @click="open = true"
  >
    <Braces />
  </Button>
  <ExpressionDialog
    v-if="open"
    :value="value"
    :run-id="runId"
    :node-id="nodeId"
    :assistant-available="!!assistant"
    :template-mode="templateMode"
    @apply="emit('apply', $event); open = false"
    @close="open = false"
    @ask="ask"
  />
</template>
