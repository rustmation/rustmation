<script setup lang="ts">
import { Code, ConnectError } from '@connectrpc/connect'
import { ArrowLeft, Ellipsis, Plus, RotateCw, X } from '@lucide/vue'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger } from 'reka-ui'
import { computed, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { toast } from 'vue-sonner'

import { errorMessage, tableClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { useConfirm } from '@/composables/useConfirm'
import type { EditTableRequest, InternalColumn, InternalRow, InternalRowFilter, InternalTableSchema } from '@/gen/wormation/v1/table_pb'
import { useAuthStore } from '@/stores/auth'
import TableQuickFilter from '@/tables/TableQuickFilter.vue'
import TableRowDialog from '@/tables/TableRowDialog.vue'
import TableSchemaDialog from '@/tables/TableSchemaDialog.vue'
import { controlValue, Kind, kindLabels } from '@/tables/values'

const props = defineProps<{ id: string }>()
const auth = useAuthStore()
const route = useRoute()
const confirm = useConfirm()
type SchemaAction = { kind: 'add' } | { kind: 'table' } | { kind: 'column'; id: string; name: string }
const schemaAction = ref<SchemaAction>()
const rowAction = ref<{ row?: InternalRow }>()
const schema = ref<InternalTableSchema>()
const filters = ref<Record<string, InternalRowFilter>>({})
const cursors = ref([''])
const size = ref('50')
const sizeOptions = ['25', '50', '100'].map((value) => ({ value, label: `${value} rows` }))
const cursor = computed(() => cursors.value.at(-1) ?? '')
const rows = ref<InternalRow[]>([])
const next = ref('')
const loadingSchema = ref(false)
const loadingRows = ref(false)
const schemaError = ref('')
const rowsError = ref('')
const staleCursor = ref(false)
const deleting = ref(false)
const changed = ref(0)
const reloadSchema = ref(0)

watch([() => props.id, () => auth.user?.tenantId, reloadSchema], async (_, __, onCleanup) => {
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  schema.value = undefined
  schemaAction.value = undefined
  rowAction.value = undefined
  rows.value = []
  filters.value = {}
  cursors.value = ['']
  loadingSchema.value = true
  schemaError.value = ''
  try {
    const response = await tableClient.getTable({ tableId: props.id }, { signal: abort.signal })
    if (!abort.signal.aborted) schema.value = response.schema
  } catch (failure) {
    if (!abort.signal.aborted) schemaError.value = errorMessage(failure)
  } finally {
    if (!abort.signal.aborted) loadingSchema.value = false
  }
}, { immediate: true })

watch([filters, size], () => { cursors.value = [''] }, { flush: 'sync' })

watch([schema, cursor, filters, size, changed], async (_, __, onCleanup) => {
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  const table = schema.value?.table
  if (!table || table.id !== props.id) return
  loadingRows.value = true
  rowsError.value = ''
  staleCursor.value = false
  try {
    const response = await tableClient.listRows({
      tableId: table.id, limit: Number(size.value), cursor: cursor.value, filters: Object.values(filters.value),
    }, { signal: abort.signal })
    if (abort.signal.aborted) return
    if (response.rows.length === 0 && cursors.value.length > 1) {
      cursors.value = cursors.value.slice(0, -1)
      return
    }
    rows.value = response.rows
    next.value = response.nextCursor
  } catch (failure) {
    if (abort.signal.aborted) return
    const code = ConnectError.from(failure).code
    if (code === Code.NotFound) {
      schema.value = undefined
      schemaError.value = 'This table is unavailable.'
    } else {
      staleCursor.value = code === Code.FailedPrecondition && !!cursor.value
      rowsError.value = errorMessage(failure)
    }
  } finally {
    if (!abort.signal.aborted) loadingRows.value = false
  }
})

watch([() => route.query.row, schema], async ([row, current], _, onCleanup) => {
  if (typeof row !== 'string' || !row || !current?.table) return
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  try {
    const response = await tableClient.getRow({ tableId: current.table.id, rowId: row }, { signal: abort.signal })
    if (!abort.signal.aborted && response.row) rowAction.value = { row: response.row }
  } catch (failure) {
    if (!abort.signal.aborted) toast.error(errorMessage(failure))
  }
})

function applyFilter(id: string, filter: InternalRowFilter | undefined) {
  const update = { ...filters.value }
  if (filter) update[id] = filter
  else delete update[id]
  filters.value = update
}

function cell(row: InternalRow, column: InternalColumn) {
  const value = row.valuesJson[column.id]
  if (value === undefined) return '—'
  if (row.linkLabels[column.id]) return row.linkLabels[column.id]
  return controlValue(value, column.spec?.kind ?? Kind.UNSPECIFIED)
}

function updateSchema(saved: InternalTableSchema) {
  if (saved.table?.id !== props.id) return
  schemaAction.value = undefined
  const ids = new Set(saved.columns.map((column) => column.id))
  filters.value = Object.fromEntries(Object.entries(filters.value).filter(([id]) => ids.has(id)))
  schema.value = saved
}

async function removeSchema(column?: InternalColumn) {
  const table = schema.value?.table
  if (!table) return
  const accepted = await confirm({
    title: column ? 'Delete column' : 'Delete table',
    message: column
      ? `Delete “${column.spec?.name}” and its values in every row? Flows using this column will need updating.`
      : `Delete “${table.name}”, all its rows and columns? Flows using this table will need updating.`,
    confirmLabel: 'Delete',
    destructive: true,
  })
  if (!accepted || table.id !== props.id) return
  const change: EditTableRequest['change'] = column ? { case: 'deleteColumnId', value: column.id } : { case: 'deleteTable', value: true }
  try {
    const response = await tableClient.editTable({ tableId: table.id, revision: table.revision, change })
    if (response.schema) updateSchema(response.schema)
    else if (table.id === props.id) {
      schema.value = undefined
      schemaError.value = 'This table is unavailable.'
    }
  } catch (failure) {
    toast.error(errorMessage(failure))
  }
}

async function removeRow(row: InternalRow) {
  const table = props.id
  const accepted = await confirm({
    title: 'Delete row',
    message: 'Delete this row and all of its cell values?',
    confirmLabel: 'Delete',
    destructive: true,
  })
  if (!accepted || props.id !== table) return
  deleting.value = true
  try {
    await tableClient.editRow({
      tableId: table, rowId: row.id, revision: row.revision, change: { case: 'delete', value: true },
    })
    changed.value++
  } catch (failure) {
    toast.error(errorMessage(failure))
    if (ConnectError.from(failure).code === Code.FailedPrecondition) {
      rowsError.value = 'The row could not be deleted. Refresh to see the current rows and links.'
    }
  } finally {
    deleting.value = false
  }
}
</script>

<template>
  <section class="space-y-4 p-5">
    <RouterLink
      :to="{ name: 'tables' }"
      class="inline-flex items-center gap-1 text-sm text-muted-foreground hover:underline"
    >
      <ArrowLeft class="size-4" /> Tables
    </RouterLink>
    <p
      v-if="loadingSchema"
      class="text-sm text-muted-foreground"
    >
      Loading table…
    </p>
    <div
      v-else-if="schemaError"
      role="alert"
      class="space-y-2"
    >
      <h1 class="text-2xl font-semibold">
        Table unavailable
      </h1>
      <p class="text-sm text-destructive">
        {{ schemaError }}
      </p>
      <Button
        variant="outline"
        @click="reloadSchema++"
      >
        Reload
      </Button>
    </div>
    <template v-else-if="schema?.table">
      <header class="flex flex-wrap items-start justify-between gap-3">
        <h1 class="text-2xl font-semibold">
          {{ schema.table.name }}
        </h1>
        <div class="flex flex-wrap items-center gap-2">
          <Button
            v-if="auth.editor"
            @click="rowAction = {}"
          >
            <Plus /> Add row
          </Button>
          <Button
            v-if="auth.administrator"
            variant="outline"
            @click="schemaAction = { kind: 'add' }"
          >
            <Plus /> Add column
          </Button>
          <DropdownMenuRoot v-if="auth.administrator">
            <DropdownMenuTrigger as-child>
              <Button
                variant="outline"
                size="icon"
                aria-label="Table actions"
              >
                <Ellipsis />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuPortal>
              <DropdownMenuContent
                align="end"
                class="z-50 min-w-32 rounded-md border bg-popover p-1 text-popover-foreground shadow-md"
              >
                <DropdownMenuItem
                  class="cursor-default rounded-sm px-2 py-1.5 text-sm outline-none data-highlighted:bg-muted"
                  @select="schemaAction = { kind: 'table' }"
                >
                  Rename table
                </DropdownMenuItem>
                <DropdownMenuItem
                  class="cursor-default rounded-sm px-2 py-1.5 text-sm outline-none data-highlighted:bg-muted"
                  @select="removeSchema()"
                >
                  Delete table
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenuPortal>
          </DropdownMenuRoot>
        </div>
      </header>
      <div class="flex flex-wrap items-center justify-between gap-2">
        <Button
          v-if="Object.keys(filters).length"
          variant="ghost"
          size="sm"
          @click="filters = {}"
        >
          <X /> Clear filters
        </Button>
        <span
          v-else
          class="text-sm text-muted-foreground"
        >{{ schema.columns.length }} columns</span>
        <div class="flex items-center gap-2">
          <SimpleSelect
            :model-value="size"
            :options="sizeOptions"
            aria-label="Rows per page"
            @update:model-value="size = $event ?? '50'"
          />
          <Button
            variant="outline"
            size="icon-sm"
            aria-label="Refresh table"
            @click="changed++"
          >
            <RotateCw />
          </Button>
        </div>
      </div>
      <div class="rounded-md border">
        <Table>
          <TableHeader>
            <TableRow class="align-top">
              <TableHead>Row ID</TableHead>
              <TableHead
                v-for="column in schema.columns"
                :key="column.id"
                class="min-w-32"
              >
                <div class="flex items-center gap-2 whitespace-nowrap">
                  <span>{{ column.spec?.name }}</span>
                  <DropdownMenuRoot v-if="auth.administrator && column.spec">
                    <DropdownMenuTrigger as-child>
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        :aria-label="`Actions for ${column.spec.name}`"
                      >
                        <Ellipsis />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuPortal>
                      <DropdownMenuContent
                        align="start"
                        class="z-50 min-w-32 rounded-md border bg-popover p-1 text-popover-foreground shadow-md"
                      >
                        <DropdownMenuItem
                          class="cursor-default rounded-sm px-2 py-1.5 text-sm outline-none data-highlighted:bg-muted"
                          @select="schemaAction = { kind: 'column', id: column.id, name: column.spec?.name ?? '' }"
                        >
                          Rename column
                        </DropdownMenuItem>
                        <DropdownMenuItem
                          class="cursor-default rounded-sm px-2 py-1.5 text-sm outline-none data-highlighted:bg-muted"
                          @select="removeSchema(column)"
                        >
                          Delete column
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenuPortal>
                  </DropdownMenuRoot>
                </div>
                <div class="flex items-start gap-1 text-xs text-muted-foreground">
                  <span class="pt-1.5">{{ kindLabels[column.spec?.kind ?? Kind.UNSPECIFIED] }}</span>
                  <TableQuickFilter
                    :column="column"
                    :active="filters[column.id]"
                    @apply="applyFilter(column.id, $event)"
                  />
                </div>
              </TableHead>
              <TableHead
                v-if="auth.editor"
                class="text-right"
              >
                Actions
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody v-if="!rowsError">
            <TableRow
              v-for="row in rows"
              :key="row.id"
            >
              <TableCell class="font-mono text-xs">
                {{ row.id }}
              </TableCell>
              <TableCell
                v-for="column in schema.columns"
                :key="column.id"
              >
                <RouterLink
                  v-if="column.spec?.targetTable && row.valuesJson[column.id]"
                  class="block max-w-56 truncate underline"
                  :to="{ name: 'internal-table', params: { id: column.spec.targetTable }, query: { row: controlValue(row.valuesJson[column.id], Kind.LINK) } }"
                >{{ cell(row, column) }}</RouterLink>
                <span
                  v-else
                  class="block max-w-56 truncate"
                >{{ cell(row, column) }}</span>
              </TableCell>
              <TableCell
                v-if="auth.editor"
                class="space-x-1 whitespace-nowrap text-right"
              >
                <Button
                  variant="ghost"
                  size="sm"
                  :disabled="loadingRows"
                  @click="rowAction = { row }"
                >
                  Edit
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  :disabled="loadingRows || deleting"
                  @click="removeRow(row)"
                >
                  Delete
                </Button>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
        <div
          v-if="rowsError"
          role="alert"
          class="p-3 text-sm text-destructive"
        >
          {{ rowsError }}
          <Button
            v-if="staleCursor"
            size="sm"
            variant="outline"
            @click="reloadSchema++"
          >
            Restart paging
          </Button>
        </div>
        <p
          v-else-if="loadingRows && !rows.length"
          class="p-3 text-sm text-muted-foreground"
        >
          Loading rows…
        </p>
        <p
          v-else-if="!rows.length"
          class="p-3 text-sm text-muted-foreground"
        >
          {{ Object.keys(filters).length ? 'No matching rows.' : 'This table has no rows.' }}
        </p>
      </div>
      <footer class="flex justify-end gap-2">
        <Button
          variant="outline"
          size="sm"
          :disabled="loadingRows || cursors.length < 2"
          @click="cursors = cursors.slice(0, -1)"
        >
          Previous
        </Button>
        <Button
          variant="outline"
          size="sm"
          :disabled="loadingRows || !next"
          @click="cursors = [...cursors, next]"
        >
          Next
        </Button>
      </footer>
      <TableRowDialog
        v-if="rowAction"
        :key="rowAction.row?.id ?? 'new'"
        :table="id"
        :row="rowAction.row"
        :columns="schema.columns"
        :read-only="!auth.editor"
        @close="rowAction = undefined"
        @saved="rowAction = undefined; changed++"
      />
      <TableSchemaDialog
        v-if="schemaAction"
        :table="schema.table"
        :action="schemaAction"
        @close="schemaAction = undefined"
        @saved="updateSchema"
        @reload="reloadSchema++"
      />
    </template>
  </section>
</template>
