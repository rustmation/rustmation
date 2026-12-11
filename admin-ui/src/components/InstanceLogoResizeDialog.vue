<script setup lang="ts">
import { useObjectUrl } from '@vueuse/core'
import { computed, onBeforeUnmount, ref, useTemplateRef } from 'vue'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'

const props = defineProps<{ file: File }>()
const emit = defineEmits<{ apply: [logo: Blob]; close: [] }>()
const source = useObjectUrl(() => props.file)
const image = useTemplateRef<HTMLImageElement>('image')
const original = ref<{ width: number; height: number }>()
const size = ref<number | string>('')
const error = ref('')
const preparing = ref(false)
const longestSide = computed(() => original.value ? Math.max(original.value.width, original.value.height) : 0)
const maxSize = computed(() => Math.min(longestSide.value, 1024))
const dimensions = computed(() => {
  const edge = size.value
  if (!original.value || typeof edge !== 'number' || !Number.isInteger(edge) || edge < 1 || edge > maxSize.value) {
    return undefined
  }
  const scale = edge / longestSide.value
  return {
    width: Math.max(1, Math.round(original.value.width * scale)),
    height: Math.max(1, Math.round(original.value.height * scale)),
  }
})

const maxBytes = 512 * 1024
let closed = false
onBeforeUnmount(() => { closed = true })

function loaded() {
  if (!image.value?.naturalWidth || !image.value.naturalHeight) return
  original.value = { width: image.value.naturalWidth, height: image.value.naturalHeight }
  size.value = maxSize.value
}

function apply() {
  const output = dimensions.value
  const preview = image.value
  if (!output || !preview || preparing.value) return
  if (size.value === longestSide.value && props.file.size <= maxBytes) {
    emit('apply', props.file)
    return
  }
  void resize(preview, output.width, output.height)
}

async function resize(preview: HTMLImageElement, width: number, height: number) {
  preparing.value = true
  error.value = ''
  try {
    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    const context = canvas.getContext('2d')
    if (!context) throw new Error('Canvas is unavailable')
    context.imageSmoothingQuality = 'high'
    context.drawImage(preview, 0, 0, width, height)

    // Keep lossless artwork when it fits. WebP can reduce the size of detailed
    // logos while retaining transparency.
    let logo = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'))
    if (!logo || logo.size > maxBytes) {
      logo = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/webp', 0.75))
    }
    if (!logo) throw new Error('Image encoding failed')
    if (closed) return
    if (logo.size > maxBytes) {
      error.value = 'This image is still over 512 KiB. Choose a smaller size.'
    } else {
      emit('apply', logo)
    }
  } catch {
    if (!closed) error.value = 'Could not resize this image. Try choosing a different file.'
  } finally {
    preparing.value = false
  }
}
</script>

<template>
  <Dialog
    :open="true"
    @update:open="!$event && emit('close')"
  >
    <DialogContent class="max-h-[calc(100dvh-2rem)] overflow-y-auto motion-reduce:animate-none">
      <DialogHeader>
        <DialogTitle>Resize logo</DialogTitle>
        <DialogDescription>
          Set the longest side in pixels. The image keeps its proportions.
        </DialogDescription>
      </DialogHeader>
      <form
        class="grid gap-4"
        @submit.prevent="apply"
      >
        <div class="grid min-h-28 place-items-center rounded-md border bg-background p-4">
          <img
            v-show="original"
            ref="image"
            :src="source"
            :width="dimensions?.width"
            :height="dimensions?.height"
            class="h-auto max-h-52 max-w-full object-contain"
            alt="Logo resize preview"
            @load="loaded"
            @error="error = 'Could not open this image. Choose a PNG, JPEG, or WebP file.'"
          >
          <p
            v-if="!original && !error"
            role="status"
            class="text-sm text-muted-foreground"
          >
            Loading preview…
          </p>
        </div>
        <div
          v-if="original"
          class="flex flex-wrap items-end justify-between gap-3"
        >
          <div class="grid gap-2">
            <Label for="logo-longest-side">Longest side (px)</Label>
            <input
              id="logo-longest-side"
              v-model.number="size"
              type="number"
              required
              min="1"
              :max="maxSize"
              :disabled="preparing"
              class="h-9 w-32 rounded-md border border-input bg-background px-3 text-base focus-visible:outline-2 focus-visible:outline-ring md:text-sm"
              @input="error = ''"
            >
          </div>
          <p class="text-sm text-muted-foreground tabular-nums">
            <span class="block">Original: {{ original.width }} × {{ original.height }} px</span>
            <span role="status">Output: {{ dimensions ? `${dimensions.width} × ${dimensions.height} px` : `Choose 1–${maxSize} px` }}</span>
          </p>
        </div>
        <p
          v-if="error"
          class="text-sm text-destructive"
          role="alert"
        >
          {{ error }}
        </p>
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            @click="emit('close')"
          >
            Cancel
          </Button>
          <Button
            type="submit"
            :disabled="!dimensions || preparing"
          >
            {{ preparing ? 'Preparing…' : 'Use this size' }}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
