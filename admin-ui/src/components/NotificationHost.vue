<script setup lang="ts">
import { OctagonX, X } from '@lucide/vue'
import { useElementSize } from '@vueuse/core'
import { computed, nextTick, useTemplateRef, watch } from 'vue'
import 'vue-sonner/style.css'

import ErrorCopyActions from '@/components/ErrorCopyActions.vue'
import { Button } from '@/components/ui/button'
import { Toaster } from '@/components/ui/sonner'
import { clearErrors, dismissError, errorAnnouncement, openErrors } from '@/lib/errorNotifications'
import { errorPreview } from '@/lib/errorText'
import { useAppearanceStore } from '@/stores/appearance'
import { useAuthStore } from '@/stores/auth'

const appearance = useAppearanceStore()
const auth = useAuthStore()
const stack = useTemplateRef<HTMLOListElement>('stack')
const { height } = useElementSize(stack)
const offset = computed(() => height.value ? { bottom: height.value + 24 } : undefined)
const cards = computed(() => openErrors.value.map((error) => ({ ...error, preview: errorPreview(error.message) })))

let previousFocus: HTMLElement | undefined
watch([() => auth.user?.id, () => auth.user?.tenantId], () => {
  clearErrors()
  previousFocus = undefined
}, { flush: 'sync' })

function rememberFocus(event: FocusEvent) {
  const from = event.relatedTarget
  if (from instanceof HTMLElement && !stack.value?.contains(from)) previousFocus = from
}

async function dismiss(id: number, event: MouseEvent) {
  const trigger = event.currentTarget
  const focused = document.activeElement === trigger
  const card = trigger instanceof HTMLElement ? trigger.closest('li') : null
  const neighbor = card?.nextElementSibling ?? card?.previousElementSibling
  dismissError(id)
  if (!focused) return
  await nextTick()
  const nextControl = neighbor?.querySelector<HTMLElement>('[data-dismiss-error]')
  if (nextControl) nextControl.focus()
  else previousFocus?.focus({ preventScroll: true })
}
</script>

<template>
  <Toaster
    :theme="appearance.resolved.mode"
    :offset="offset"
    :mobile-offset="offset"
    rich-colors
    position="bottom-right"
  />
  <p
    class="sr-only"
    role="status"
  >
    <span
      v-if="errorAnnouncement"
      :key="errorAnnouncement.id"
    >{{ errorAnnouncement.text }}</span>
  </p>
  <ol
    v-if="cards.length"
    ref="stack"
    aria-label="Error notifications"
    class="fixed right-2 bottom-2 z-40 grid max-h-[50dvh] w-[min(27rem,calc(100%-1rem))] gap-2 overflow-y-auto overscroll-contain p-1 sm:right-5 sm:bottom-5"
    @focusin="rememberFocus"
  >
    <li
      v-for="card in cards"
      :key="card.id"
      class="min-w-0 rounded-lg border border-destructive/30 border-s-3 border-s-destructive bg-popover text-popover-foreground shadow-sm"
    >
      <div class="grid grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-x-2.5 px-3 pt-2.5">
        <OctagonX
          aria-hidden="true"
          class="mt-1 size-4 text-destructive"
        />
        <h2 class="pt-0.5 text-sm leading-6 font-semibold wrap-anywhere">
          {{ card.title }}
        </h2>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Dismiss error"
          data-dismiss-error
          class="size-7"
          @click="dismiss(card.id, $event)"
        >
          <X />
        </Button>
        <p
          v-if="card.preview.text"
          class="col-span-2 col-start-2 text-sm leading-5 wrap-anywhere select-text"
        >
          {{ card.preview.text }}
        </p>
        <div class="col-span-2 col-start-2 -ml-2 flex flex-wrap items-center gap-x-1 pt-1.5 pb-2">
          <ErrorCopyActions
            :title="card.title"
            :message="card.message"
            :details="card.details"
            :show-details="card.preview.shortened || !!card.details.length"
          />
        </div>
      </div>
    </li>
  </ol>
</template>
