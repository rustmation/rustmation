<script setup lang="ts">
import { defineAsyncComponent, ref, watch } from 'vue'
import { useRoute } from 'vue-router'

import AppHeader from '@/components/AppHeader.vue'
import ConfirmHost from '@/components/ConfirmHost.vue'
import NotificationHost from '@/components/NotificationHost.vue'
import { provideGuide } from '@/help/useGuide'

const GuideDialog = defineAsyncComponent(() => import('@/help/GuideDialog.vue'))
const route = useRoute()
const { current, close } = provideGuide()
const guideUsed = ref(false)
watch(current, () => { guideUsed.value = true }, { once: true })
watch(() => route.path, () => {
  if (route.name !== 'guide') close()
}, { flush: 'sync' })
</script>

<template>
  <div class="flex h-full flex-col">
    <AppHeader />
    <main class="min-h-0 flex-1">
      <RouterView />
    </main>
    <NotificationHost />
    <ConfirmHost />
    <GuideDialog v-if="guideUsed" />
  </div>
</template>
