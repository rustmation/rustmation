<script setup lang="ts">
import { computed } from 'vue'

import { formatJson, jsonTokens } from '@/lib/jsonHighlight'

/** Read-only, syntax-highlighted JSON. Pass `text` for preformatted text or `value` to pretty-print. */
const props = defineProps<{ text?: string; value?: unknown; inline?: boolean }>()
const tokens = computed(() => jsonTokens(props.text ?? formatJson(props.value)))
</script>

<template>
  <code
    v-if="inline"
    class="json-view"
  ><span
    v-for="(token, i) in tokens"
    :key="i"
    :class="`json-${token.kind}`"
  >{{ token.text }}</span></code>
  <pre
    v-else
    class="json-view"
  ><span
    v-for="(token, i) in tokens"
    :key="i"
    :class="`json-${token.kind}`"
  >{{ token.text }}</span></pre>
</template>

<style scoped>
.json-view {
  margin: 0;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  tab-size: 2;
}
</style>
