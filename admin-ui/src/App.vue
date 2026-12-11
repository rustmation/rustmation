<script setup lang="ts">
import 'vue-sonner/style.css'

import AppHeader from '@/components/AppHeader.vue'
import ConfirmHost from '@/components/ConfirmHost.vue'
import { Toaster } from '@/components/ui/sonner'
import { useAppearanceStore } from '@/stores/appearance'

const appearance = useAppearanceStore()
</script>

<template>
  <div class="flex h-full flex-col">
    <AppHeader />
    <main class="min-h-0 flex-1">
      <RouterView />
    </main>
    <Toaster
      :theme="appearance.resolved.mode"
      rich-colors
      position="bottom-right"
    />
    <ConfirmHost />
  </div>
</template>
