<script setup lang="ts">
import { BookOpen } from '@lucide/vue'
import { computed, useTemplateRef, watch } from 'vue'
import { useRoute } from 'vue-router'

import { Button } from '@/components/ui/button'

import { guideDestination } from './topics'
import { useGuide } from './useGuide'

const route = useRoute()
const guide = useGuide()
const launch = useTemplateRef<HTMLButtonElement>('launch')
const destination = computed(() => guideDestination(route.params.topic, route.hash))

function open() {
  if (launch.value) guide.open(destination.value, launch.value)
}

watch([launch, destination], () => {
  if (route.name === 'guide') open()
}, { flush: 'post' })
</script>

<template>
  <section class="mx-auto max-w-lg space-y-4 px-6 py-16">
    <h1 class="text-2xl font-semibold">
      User Guide
    </h1>
    <p class="text-muted-foreground">
      Find out what you can do on each page of the Wormation Admin UI.
    </p>
    <Button as-child>
      <button
        ref="launch"
        type="button"
        aria-haspopup="dialog"
        @click="open"
      >
        <BookOpen aria-hidden="true" /> Open User Guide
      </button>
    </Button>
  </section>
</template>
