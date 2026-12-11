<script setup lang="ts">
import { Code, ConnectError } from '@connectrpc/connect'
import { BookmarkPlus, Trash2 } from '@lucide/vue'
import { computed, ref, useId } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, flowClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { useConfirm } from '@/composables/useConfirm'
import type { FlowListState, SavedFlowListView } from '@/gen/rustmation/v1/flow_pb'

const props = defineProps<{
  views: readonly SavedFlowListView[]
  state: FlowListState
  selected?: SavedFlowListView
}>()
const emit = defineEmits<{
  apply: [view: SavedFlowListView]
  saved: [view: SavedFlowListView]
  deleted: [id: string]
  reloaded: [views: SavedFlowListView[]]
}>()
const confirm = useConfirm()
const options = computed(() => props.views.map((view) => ({ value: view.id, label: view.name })))
const open = ref(false)
const busy = ref(false)
const name = ref('')
const error = ref('')
const nameListId = useId()
const existingView = computed(() => props.views.find((view) => view.name === name.value.trim()))

function choose(id: string | undefined) {
  const view = props.views.find((item) => item.id === id)
  if (view) emit('apply', view)
}

function startSave() {
  name.value = ''
  error.value = ''
  open.value = true
}

async function save() {
  const viewName = name.value.trim()
  if (busy.value || !viewName) return
  const existing = existingView.value
  const state = props.state
  busy.value = true
  error.value = ''
  try {
    if (existing) {
      const accepted = await confirm({
        title: 'Overwrite saved view?',
        message: `Replace the saved filters and layout for “${existing.name}” with your current selection? The previous settings will be lost.`,
        confirmLabel: 'Overwrite view',
        destructive: true,
      })
      if (!accepted) return
    }
    const { view } = existing
      ? await flowClient.updateFlowListView({ id: existing.id, state, expectedState: existing.state })
      : await flowClient.createFlowListView({ name: viewName, state })
    if (view) emit('saved', view)
    open.value = false
  } catch (failure) {
    const code = ConnectError.from(failure).code
    if (code === Code.AlreadyExists || code === Code.FailedPrecondition) {
      try {
        const { views } = await flowClient.getFlowListViews({})
        emit('reloaded', views)
        error.value = 'Your saved views have changed. Review the name and try again.'
      } catch {
        error.value = 'Your saved views have changed. Reopen Flows to refresh them.'
      }
    } else {
      error.value = errorMessage(failure)
    }
  } finally {
    busy.value = false
  }
}

async function remove(view: SavedFlowListView) {
  const accepted = await confirm({
    title: 'Delete saved view',
    message: `Delete your saved view “${view.name}”?`,
    confirmLabel: 'Delete view',
    destructive: true,
  })
  if (!accepted) return
  busy.value = true
  try {
    await flowClient.deleteFlowListView({ id: view.id })
    emit('deleted', view.id)
  } catch (failure) {
    toast.error('Could not delete the saved view', { description: errorMessage(failure) })
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="flex flex-wrap items-center gap-2">
    <div
      v-if="options.length"
      class="w-44"
    >
      <SimpleSelect
        :options="options"
        :model-value="selected?.id"
        :disabled="busy"
        aria-label="Saved views"
        placeholder="Saved views"
        @update:model-value="choose"
      />
    </div>
    <Button
      size="sm"
      variant="outline"
      :disabled="busy"
      @click="startSave"
    >
      <BookmarkPlus /> Save view
    </Button>
    <Button
      v-if="selected"
      size="icon-sm"
      variant="ghost"
      :disabled="busy"
      :aria-label="`Delete saved view ${selected.name}`"
      :title="`Delete saved view ${selected.name}`"
      class="text-muted-foreground"
      @click="remove(selected)"
    >
      <Trash2 />
    </Button>
    <Dialog
      :open="open"
      @update:open="(value) => { if (!busy) open = value }"
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Save flow list view</DialogTitle>
          <DialogDescription>Save the current filters and layout. Choose an existing name to overwrite that view.</DialogDescription>
        </DialogHeader>
        <form
          class="space-y-4"
          @submit.prevent="save"
        >
          <Input
            v-model="name"
            :maxlength="80"
            :disabled="busy"
            :list="nameListId"
            aria-label="View name"
            placeholder="View name"
            required
          />
          <datalist :id="nameListId">
            <option
              v-for="view in views"
              :key="view.id"
              :value="view.name"
            />
          </datalist>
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
              {{ existingView ? 'Review overwrite' : 'Save view' }}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  </div>
</template>
