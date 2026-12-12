<script setup lang="ts">
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import type { FlowFolder } from '@/gen/wormation/v1/flow_pb'

import FolderPicker from './FolderPicker.vue'

defineProps<{
  folders: readonly Pick<FlowFolder, 'id' | 'path'>[]
  editing: boolean
  busy: boolean
  error: string
}>()
const open = defineModel<boolean>('open', { required: true })
const name = defineModel<string>('name', { required: true })
const parent = defineModel<string>('parent', { required: true })
const emit = defineEmits<{ save: [] }>()
</script>

<template>
  <Dialog
    :open="open"
    @update:open="(value) => { if (!busy) open = value }"
  >
    <DialogContent>
      <DialogHeader>
        <DialogTitle>{{ editing ? 'Edit folder' : 'New folder' }}</DialogTitle>
        <DialogDescription>Choose a name and a parent folder.</DialogDescription>
      </DialogHeader>
      <form
        class="space-y-4"
        @submit.prevent="emit('save')"
      >
        <Input
          v-model="name"
          aria-label="Folder name"
          :maxlength="120"
          placeholder="Folder name"
          :disabled="busy"
          required
        />
        <FolderPicker
          v-model="parent"
          :folders="folders"
          :disabled="busy"
          empty-label="Top level"
          aria-label="Parent folder"
        />
        <p
          v-if="error"
          role="alert"
          class="text-sm text-destructive"
        >
          {{ error }}
        </p>
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            :disabled="busy"
            @click="open = false"
          >
            Cancel
          </Button>
          <Button
            type="submit"
            :disabled="busy || !name.trim()"
          >
            Save
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
