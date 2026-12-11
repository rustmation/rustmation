<script setup lang="ts">
import { TriangleAlert } from '@lucide/vue'
import { computed, ref, useId, useTemplateRef } from 'vue'

import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'

const props = defineProps<{ title: string; message: string }>()
const titleId = useId()
const detailsId = useId()
const heading = useTemplateRef<HTMLHeadingElement>('heading')
const expanded = ref(false)

const PREVIEW_LENGTH = 160
const text = computed(() => props.message.trim())
const firstLine = computed(() => text.value.split(/\r\n?|\n/, 1)[0] ?? '')
const hasDetails = computed(() => firstLine.value.length > PREVIEW_LENGTH || text.value !== firstLine.value)
const preview = computed(() => {
  if (!text.value) return 'No error details were recorded.'
  return hasDetails.value ? `${firstLine.value.slice(0, PREVIEW_LENGTH).trimEnd()}…` : text.value
})

function focus() {
  heading.value?.focus()
}

defineExpose({ focus })
</script>

<template>
  <Alert
    variant="destructive"
    role="region"
    :aria-labelledby="titleId"
    class="w-auto shrink-0 border-destructive/35 bg-destructive/5 py-2"
  >
    <TriangleAlert aria-hidden="true" />
    <div class="col-start-2 min-w-0 space-y-1">
      <h2
        :id="titleId"
        ref="heading"
        class="font-semibold wrap-anywhere focus-visible:rounded-sm focus-visible:outline-2 focus-visible:outline-offset-2"
        tabindex="-1"
      >
        {{ title }}
      </h2>
      <p
        v-if="!hasDetails || !expanded"
        class="text-foreground wrap-anywhere"
      >
        {{ preview }}
      </p>
      <div
        v-if="hasDetails || $slots.actions"
        class="flex flex-wrap items-center gap-x-3 gap-y-1"
      >
        <slot name="actions" />
        <Button
          v-if="hasDetails"
          variant="link"
          size="sm"
          class="h-auto p-0"
          :aria-expanded="expanded"
          :aria-controls="detailsId"
          @click="expanded = !expanded"
        >
          {{ expanded ? 'Hide full error' : 'Show full error' }}
        </Button>
      </div>
      <pre
        v-if="hasDetails"
        v-show="expanded"
        :id="detailsId"
        tabindex="0"
        role="region"
        aria-label="Full error message"
        class="max-h-[min(9rem,25dvh)] select-text overflow-auto overscroll-contain rounded-md border bg-card p-2 text-xs text-foreground wrap-anywhere whitespace-pre-wrap"
      >{{ message }}</pre>
    </div>
  </Alert>
</template>
