<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { errorMessage, tableClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import type { InternalRow } from '@/gen/wormation/v1/table_pb'
import { useAuthStore } from '@/stores/auth'

const props = defineProps<{ table: string; labelColumn: string; ariaLabel?: string; disabled?: boolean }>()
const model = defineModel<string>({ required: true })
const auth = useAuthStore()
const open = ref(false)
const search = ref('')
const label = ref('')
const rows = ref<InternalRow[]>([])
const cursors = ref([''])
const next = ref('')
const loading = ref(false)
const error = ref('')
const cursor = computed(() => cursors.value.at(-1) ?? '')

function rowLabel(row: InternalRow) {
  const encoded = row.valuesJson[props.labelColumn]
  if (!encoded) return row.id
  const value: unknown = JSON.parse(encoded)
  return typeof value === 'string' && value.trim() ? value : row.id
}

watch([() => props.table, () => props.labelColumn, model, () => auth.user?.tenantId], async (_, __, onCleanup) => {
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  label.value = ''
  if (!props.table || !props.labelColumn || !model.value) return
  try {
    const { row } = await tableClient.getRow({ tableId: props.table, rowId: model.value }, { signal: abort.signal })
    if (!abort.signal.aborted && row) label.value = rowLabel(row)
  } catch {
    // An old link remains visible by ID when its label is unavailable.
  }
}, { immediate: true })

watch([search, () => props.table, () => props.labelColumn], () => { cursors.value = [''] }, { flush: 'sync' })

watch([open, cursor, search, () => props.table, () => props.labelColumn, () => auth.user?.tenantId], async (_, __, onCleanup) => {
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  if (!open.value || !props.table) return
  loading.value = true
  error.value = ''
  try {
    const response = await tableClient.listRows({
      tableId: props.table, labelColumn: props.labelColumn, limit: 25, cursor: cursor.value, search: search.value,
    }, { signal: abort.signal })
    if (abort.signal.aborted) return
    rows.value = response.rows
    next.value = response.nextCursor
  } catch (failure) {
    if (!abort.signal.aborted) error.value = errorMessage(failure)
  } finally {
    if (!abort.signal.aborted) loading.value = false
  }
})
</script>

<template>
  <Button
    type="button"
    variant="outline"
    class="max-w-full justify-start"
    :aria-label="ariaLabel"
    :disabled="disabled"
    @click="open = true"
  >
    <span class="truncate">{{ label || model || 'Select row' }}</span>
  </Button>
  <Dialog v-model:open="open">
    <DialogContent>
      <DialogHeader>
        <DialogTitle>Select linked row</DialogTitle>
        <DialogDescription>Search the target table by row ID or label.</DialogDescription>
      </DialogHeader>
      <Input
        v-model="search"
        aria-label="Search rows"
        placeholder="Search rows"
        maxlength="100"
      />
      <p
        v-if="error"
        role="alert"
        class="text-sm text-destructive"
      >
        {{ error }}
      </p>
      <p
        v-else-if="loading"
        class="text-sm text-muted-foreground"
      >
        Loading rows…
      </p>
      <p
        v-else-if="!rows.length"
        class="text-sm text-muted-foreground"
      >
        No matching rows.
      </p>
      <div
        v-else
        class="max-h-64 space-y-1 overflow-y-auto"
      >
        <Button
          v-for="row in rows"
          :key="row.id"
          type="button"
          variant="ghost"
          class="flex w-full justify-start"
          :aria-label="`Select ${rowLabel(row)}`"
          @click="model = row.id; open = false"
        >
          <span class="truncate">{{ rowLabel(row) }}</span>
          <span
            v-if="rowLabel(row) !== row.id"
            class="truncate font-mono text-xs text-muted-foreground"
          >{{ row.id }}</span>
        </Button>
      </div>
      <div class="flex justify-end gap-2">
        <Button
          type="button"
          variant="outline"
          :disabled="loading || cursors.length < 2"
          @click="cursors = cursors.slice(0, -1)"
        >
          Previous
        </Button>
        <Button
          type="button"
          variant="outline"
          :disabled="loading || !next"
          @click="cursors = [...cursors, next]"
        >
          Next
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
