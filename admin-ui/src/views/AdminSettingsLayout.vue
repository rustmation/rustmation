<script setup lang="ts">
import { PanelLeft } from '@lucide/vue'
import { useMediaQuery } from '@vueuse/core'
import { ref, useTemplateRef, watch } from 'vue'
import { useRoute } from 'vue-router'

import AdminSettingsNav from '@/components/AdminSettingsNav.vue'
import { Button } from '@/components/ui/button'
import { Sheet, SheetContent, SheetHeader, SheetTitle, SheetTrigger } from '@/components/ui/sheet'

const route = useRoute()
const wide = useMediaQuery('(min-width: 48rem)')
const open = ref(false)
const content = useTemplateRef('content')

function closeOnSelect(event: MouseEvent) {
  if (event.button === 0 && !event.metaKey && !event.ctrlKey && !event.shiftKey && !event.altKey) {
    open.value = false
  }
}

watch(wide, (desktop) => {
  if (desktop) open.value = false
})

watch(() => route.name, () => {
  open.value = false
  if (!content.value) return
  content.value.scrollTop = 0
  if (wide.value) content.value.focus({ preventScroll: true })
}, { flush: 'post' })
</script>

<template>
  <div class="flex h-full flex-col md:flex-row">
    <aside
      v-if="wide"
      class="w-60 shrink-0 overflow-y-auto border-r bg-muted/25 px-3 py-5"
    >
      <p class="px-3 pb-5 text-lg font-semibold">
        Admin settings
      </p>
      <AdminSettingsNav />
    </aside>
    <div
      v-else
      class="shrink-0 border-b bg-muted/25 px-3 py-2"
    >
      <Sheet v-model:open="open">
        <SheetTrigger as-child>
          <Button
            variant="ghost"
            size="sm"
            aria-label="Open admin settings navigation"
          >
            <PanelLeft aria-hidden="true" /> Admin settings
          </Button>
        </SheetTrigger>
        <SheetContent
          side="left"
          class="gap-1 overflow-y-auto motion-reduce:animate-none"
          :aria-describedby="undefined"
        >
          <SheetHeader>
            <SheetTitle>Admin settings</SheetTitle>
          </SheetHeader>
          <AdminSettingsNav
            class="px-3 pb-4"
            @select="closeOnSelect"
          />
        </SheetContent>
      </Sheet>
    </div>
    <div
      ref="content"
      class="min-h-0 min-w-0 flex-1 overflow-y-auto"
      tabindex="-1"
      role="region"
      :aria-label="route.meta.title"
    >
      <div class="mx-auto max-w-6xl">
        <RouterView />
      </div>
    </div>
  </div>
</template>
