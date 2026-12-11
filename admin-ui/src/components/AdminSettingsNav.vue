<script setup lang="ts">
import { computed } from 'vue'

import { visibleAdminSettings } from '@/lib/navigation'
import { useAuthStore } from '@/stores/auth'

defineEmits<{ select: [event: MouseEvent] }>()

const auth = useAuthStore()
const groups = computed(() => {
  const sections = visibleAdminSettings(auth)
  return [
    { label: 'Current tenant', name: auth.activeTenant?.name, sections: sections.filter(({ access }) => access === 'administrator') },
    { label: 'Installation', name: undefined, sections: sections.filter(({ access }) => access === 'installationAdmin') },
  ].filter((group) => group.sections.length)
})
</script>

<template>
  <nav
    aria-label="Admin settings navigation"
    class="space-y-5"
  >
    <div
      v-for="group in groups"
      :key="group.label"
      role="group"
      :aria-label="group.label"
      class="space-y-1"
    >
      <div class="px-3 pb-1 text-xs font-medium text-muted-foreground">
        {{ group.label }}
        <p
          v-if="group.name"
          class="mt-0.5 text-sm wrap-anywhere text-foreground"
        >
          {{ group.name }}
        </p>
      </div>
      <RouterLink
        v-for="section in group.sections"
        :key="section.path"
        :to="{ name: section.path }"
        class="flex items-center gap-2.5 rounded-md px-3 py-2 text-sm text-muted-foreground hover:bg-accent hover:text-accent-foreground focus-visible:outline-2 focus-visible:outline-ring aria-[current=page]:bg-accent aria-[current=page]:font-medium aria-[current=page]:text-accent-foreground"
        @click="$emit('select', $event)"
      >
        <component
          :is="section.icon"
          class="size-4 shrink-0"
          aria-hidden="true"
        />
        {{ section.label }}
      </RouterLink>
    </div>
  </nav>
</template>
