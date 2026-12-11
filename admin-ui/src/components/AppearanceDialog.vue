<script setup lang="ts">
import { computed, useId } from 'vue'

import { modePreference } from '@/appearance/preferences'
import { darkSchemes, lightSchemes } from '@/appearance/schemes'
import SchemeSelect from '@/components/SchemeSelect.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { useAppearanceStore } from '@/stores/appearance'

const open = defineModel<boolean>('open', { required: true })
const emit = defineEmits<{ closeAutoFocus: [event: Event] }>()
const appearance = useAppearanceStore()
const modeId = useId()
const modeOptions = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
]

const lightScheme = computed({
  get: () => appearance.preferences.lightScheme,
  set: (value: string | undefined) => appearance.setPreferences({
    ...appearance.preferences,
    lightScheme: lightSchemes.find(({ id }) => id === value)?.id,
  }),
})
const darkScheme = computed({
  get: () => appearance.preferences.darkScheme,
  set: (value: string | undefined) => appearance.setPreferences({
    ...appearance.preferences,
    darkScheme: darkSchemes.find(({ id }) => id === value)?.id,
  }),
})
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      class="max-h-[calc(100dvh-2rem)] overflow-y-auto motion-reduce:animate-none"
      @close-auto-focus="emit('closeAutoFocus', $event)"
    >
      <DialogHeader>
        <DialogTitle>Appearance</DialogTitle>
        <DialogDescription>Changes apply immediately and are saved in this browser.</DialogDescription>
      </DialogHeader>
      <div class="grid gap-4">
        <div class="grid gap-1.5">
          <label
            :for="modeId"
            class="text-sm font-medium"
          >Mode</label>
          <SimpleSelect
            :id="modeId"
            :model-value="appearance.preferences.mode"
            :options="modeOptions"
            @update:model-value="appearance.setPreferences({ ...appearance.preferences, mode: modePreference($event) })"
          />
          <p class="text-xs text-muted-foreground">
            System follows your device’s light or dark setting.
          </p>
        </div>
        <SchemeSelect
          v-model="lightScheme"
          label="Light scheme"
          :schemes="lightSchemes"
          :platform-default="appearance.defaults.light"
        />
        <SchemeSelect
          v-model="darkScheme"
          label="Dark scheme"
          :schemes="darkSchemes"
          :platform-default="appearance.defaults.dark"
        />
      </div>
      <DialogFooter>
        <Button
          variant="outline"
          @click="appearance.setPreferences({ mode: 'system' })"
        >
          Reset to defaults
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
