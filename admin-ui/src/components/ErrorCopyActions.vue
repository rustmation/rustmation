<script setup lang="ts">
import { Check, Copy } from '@lucide/vue'
import { computed, nextTick, ref, useTemplateRef, watch } from 'vue'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { errorReport, type ErrorDetail } from '@/lib/errorText'

const props = defineProps<{
  title: string
  message: string
  details: readonly ErrorDetail[]
  showDetails?: boolean
}>()
const report = computed(() => errorReport(props.title, props.message, props.details))
const open = ref(false)
const copied = ref(false)
const clipboardDenied = ref(false)
const reportField = useTemplateRef<HTMLTextAreaElement>('reportField')
let trigger: HTMLElement | undefined

watch(report, () => {
  copied.value = false
  clipboardDenied.value = false
  open.value = false
})

function openDetails(event: MouseEvent) {
  if (event.currentTarget instanceof HTMLElement) trigger = event.currentTarget
  open.value = true
}

async function copy(event: MouseEvent) {
  const text = report.value
  const source = event.currentTarget
  try {
    await navigator.clipboard.writeText(text)
    if (text === report.value) {
      clipboardDenied.value = false
      copied.value = true
    }
  } catch {
    if (text !== report.value || !(source instanceof HTMLElement) || !source.isConnected) return
    copied.value = false
    clipboardDenied.value = true
    if (open.value) {
      reportField.value?.focus()
      reportField.value?.select()
    } else {
      trigger = source
      open.value = true
    }
  }
}

async function focusReport(event: Event) {
  event.preventDefault()
  await nextTick()
  reportField.value?.focus()
  if (clipboardDenied.value) reportField.value?.select()
}

function restoreFocus(event: Event) {
  event.preventDefault()
  trigger?.focus({ preventScroll: true })
  trigger = undefined
}
</script>

<template>
  <Button
    type="button"
    variant="ghost"
    size="sm"
    class="h-7 px-2"
    @click="copy"
  >
    <Check v-if="copied" />
    <Copy v-else />
    {{ copied ? 'Copied' : 'Copy error' }}
  </Button>
  <Button
    v-if="showDetails"
    type="button"
    variant="ghost"
    size="sm"
    class="h-7 px-2"
    aria-haspopup="dialog"
    @click="openDetails"
  >
    Show details
  </Button>
  <Dialog v-model:open="open">
    <DialogContent
      class="max-h-[calc(100dvh-2rem)] overflow-y-auto motion-reduce:animate-none sm:max-w-xl"
      @open-auto-focus="focusReport"
      @close-auto-focus="restoreFocus"
    >
      <DialogHeader class="min-w-0 pr-5">
        <DialogTitle class="wrap-anywhere">
          {{ title }}
        </DialogTitle>
        <DialogDescription :role="clipboardDenied ? 'status' : undefined">
          {{ clipboardDenied ? 'Clipboard access is unavailable. Select and copy the text below.' : 'Error details you can copy and share.' }}
        </DialogDescription>
      </DialogHeader>
      <textarea
        ref="reportField"
        :value="report"
        aria-label="Full error report"
        readonly
        spellcheck="false"
        class="h-[min(16rem,40dvh)] w-full min-w-0 resize-none rounded-md border bg-muted/40 p-3 font-mono text-sm leading-relaxed wrap-anywhere whitespace-pre-wrap text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      />
      <div class="flex justify-end">
        <Button
          type="button"
          variant="outline"
          size="sm"
          @click="copy"
        >
          <Check v-if="copied" />
          <Copy v-else />
          {{ copied ? 'Copied' : 'Copy error' }}
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
