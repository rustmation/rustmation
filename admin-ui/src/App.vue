<script setup lang="ts">
import AppHeader from '@/components/AppHeader.vue'
import ConfirmHost from '@/components/ConfirmHost.vue'
import NotificationHost from '@/components/NotificationHost.vue'
</script>

<template>
  <div class="flex h-full flex-col">
    <AppHeader />
    <main class="min-h-0 flex-1">
      <RouterView />
    </main>
    <NotificationHost />
    <ConfirmHost />
  </div>
</template>
