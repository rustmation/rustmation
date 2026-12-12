<script setup lang="ts">
import { CircleAlert, Copy, Pin } from '@lucide/vue'
import { computed, inject, onUnmounted, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, runClient } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import DataTypeBadge from '@/components/DataTypeBadge.vue'
import ItemPager from '@/components/ItemPager.vue'
import JsonView from '@/components/JsonView.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { DataSide, type DataSource } from '@/gen/wormation/v1/run_pb'

import { MAIN } from './schema'
import { dataFields, dragDataField, expressionNodes, type InputPage } from './dataMapping'

/**
 * Shows one page of a node's input or output. Nothing is loaded until the
 * panel is visible, and only the current page is kept in memory.
 */
const props = defineProps<{
  runId: string
  nodeId: string
  side: 'input' | 'output'
  /** Changes when the node's status changes, to refresh the page. */
  version: string
  isTrigger?: boolean
  mappingOnly?: boolean
  canPin?: boolean
  insertField?: (expression: string) => boolean
}>()
const emit = defineEmits<{ pin: [port: string, items: unknown[]]; sample: [page?: InputPage] }>()
const highlighted = defineModel<number>('highlighted')
const upstreamNodes = inject(expressionNodes)

const PAGE = 20
const sources = ref<DataSource[]>([])
const selectedKey = ref('')
const offset = ref(0)
const total = ref(0)
const items = ref<unknown[]>([])
const status = ref('')
const nodeDisabled = ref(false)
const loadError = ref('')
const loading = ref(false)
const dataDiscarded = ref(false)
const view = ref<'table' | 'json' | 'schema'>(props.mappingOnly ? 'schema' : 'table')
const tableView = { label: 'Table', value: 'table' }
const jsonView = { label: 'JSON', value: 'json' }
const fieldsView = { label: 'Fields', value: 'schema' }
const viewOptions = computed(() => props.mappingOnly
  ? [fieldsView, jsonView, tableView]
  : [tableView, jsonView, fieldsView])
const showValues = ref(false)
const search = ref('')
const pinning = ref(false)
let activeRequest: AbortController | undefined

onUnmounted(() => activeRequest?.abort())

const key = (s: DataSource) => `${s.nodeId}:${s.port}`
const sourceLabel = (s: DataSource) => {
  const name = upstreamNodes?.value.find(({ value }) => value === s.nodeId)?.label
  const source = name && name !== s.nodeId ? `${name} (${s.nodeId})` : s.nodeId
  const parts = props.side === 'input' ? [source, s.port !== MAIN ? s.port : ''] : [s.port]
  const target = props.side === 'input' && s.toPort !== MAIN ? ` → ${s.toPort}` : ''
  return `${parts.filter(Boolean).join(' · ')}${target} (${s.itemCount} items)`
}

async function load() {
  activeRequest?.abort()
  const request = new AbortController()
  activeRequest = request
  loading.value = true
  loadError.value = ''
  if (props.mappingOnly) emit('sample')
  try {
    const [nodeId, port] = selectedKey.value ? selectedKey.value.split(/:(.*)/s) : ['', '']
    const res = await runClient.getNodeData({
      runId: props.runId,
      nodeId: props.nodeId,
      side: props.side === 'input' ? DataSide.INPUT : DataSide.OUTPUT,
      sourceNodeId: nodeId,
      sourcePort: port,
      offset: BigInt(offset.value),
      limit: PAGE,
    }, { signal: request.signal })
    if (request.signal.aborted) return
    const page: unknown = JSON.parse(res.itemsJson || '[]')
    if (!Array.isArray(page)) throw new Error('Invalid item data')
    sources.value = res.sources
    selectedKey.value = res.selected ? key(res.selected) : ''
    total.value = Number(res.total)
    items.value = page
    status.value = res.status
    nodeDisabled.value = res.nodeDisabled
    dataDiscarded.value = res.dataDiscarded
    if (props.mappingOnly && res.selected && !res.dataDiscarded && page.length) {
      emit('sample', {
        runId: props.runId, nodeId: props.nodeId, sourceNodeId: res.selected.nodeId,
        sourcePort: res.selected.port, offset: offset.value, label: sourceLabel(res.selected), items: page,
      })
    }
  } catch (err) {
    if (!request.signal.aborted) loadError.value = errorMessage(err)
  } finally {
    if (!request.signal.aborted) loading.value = false
  }
}

watch(
  [() => props.runId, () => props.nodeId, () => props.side],
  () => {
    showValues.value = false
    selectedKey.value = ''
    offset.value = Math.floor((highlighted.value ?? 0) / PAGE) * PAGE
    void load()
  },
  { immediate: true },
)
watch(() => props.version, () => void load())

const sourceOptions = computed(() => sources.value.map((s) => ({ value: key(s), label: sourceLabel(s) })))
const forwarded = computed(() => nodeDisabled.value && sources.value.some((source) => source.itemCount > 0n))
const mappingReady = computed(() => !loading.value && !loadError.value && !dataDiscarded.value)

function selectSource(k: string | undefined) {
  if (!k) return
  selectedKey.value = k
  offset.value = 0
  void load()
}

function page(first: number) {
  offset.value = first
  void load()
}

function setView(value: string) {
  if (value === 'table' || value === 'json' || value === 'schema') view.value = value
}

const visibleItems = computed(() => {
  const query = search.value.toLowerCase().trim()
  return items.value.map((item, index) => ({ item, index }))
    .filter(({ item }) => !query || JSON.stringify(item).toLowerCase().includes(query))
})
const previewVisible = computed(() => props.mappingOnly && showValues.value && mappingReady.value)
const fields = computed(() => dataFields(visibleItems.value.map(({ item }) => item), previewVisible.value))

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    toast.success('Copied')
  } catch {
    notifyError('Could not copy to clipboard', { message: 'Check whether this browser allows clipboard access.' })
  }
}

function mapField(path: string) {
  const expression = `{{ ${path} }}`
  if (!props.insertField?.(expression)) void copy(expression)
}

async function pin() {
  const source = sources.value.find((entry) => key(entry) === selectedKey.value)
  if (!source || pinning.value) return
  const { runId, nodeId } = props
  pinning.value = true
  try {
    const response = await runClient.getNodePin({ runId, nodeId, port: source.port })
    const value: unknown = JSON.parse(response.itemsJson)
    if (!Array.isArray(value)) throw new SyntaxError('Invalid pinned items')
    if (props.runId === runId && props.nodeId === nodeId) emit('pin', source.port, value)
  } catch (error) {
    if (props.runId === runId && props.nodeId === nodeId) {
      notifyError('Could not pin output', { error, message: error instanceof SyntaxError ? 'The recorded output is invalid.' : undefined })
    }
  } finally {
    pinning.value = false
  }
}

const columns = computed(() => {
  const cols = new Set<string>()
  for (const item of items.value) {
    if (item && typeof item === 'object' && !Array.isArray(item)) Object.keys(item).forEach((k) => cols.add(k))
  }
  return [...cols].slice(0, 30)
})

function cell(item: unknown, col: string): string {
  const v = (item as Record<string, unknown>)?.[col]
  if (v === undefined) return ''
  if (v === null) return 'null'
  if (typeof v === 'object') {
    const s = JSON.stringify(v)
    return s.length > 120 ? `${s.slice(0, 117)}…` : s
  }
  return String(v)
}
</script>

<template>
  <div class="data">
    <Alert
      v-if="loadError"
      variant="destructive"
    >
      <CircleAlert />
      <AlertDescription>{{ loadError }}</AlertDescription>
    </Alert>
    <p
      v-if="mappingOnly && loading"
      class="muted"
      role="status"
    >
      Loading input fields…
    </p>

    <p
      v-if="side === 'input' && isTrigger"
      class="muted"
    >
      Trigger nodes have no input; their output is the run input.
    </p>
    <p
      v-else-if="!mappingOnly && !status && !loading"
      class="muted"
    >
      This node has not run (yet).
    </p>
    <p
      v-else-if="status === 'skipped'"
      class="muted"
    >
      {{ forwarded ? 'Disabled: items passed through unchanged.' : nodeDisabled ? 'Disabled: no items reached this node.' : 'Skipped: no items reached this node.' }}
    </p>

    <p
      v-if="dataDiscarded"
      class="muted"
    >
      Node data was discarded by the execution’s storage policy.
    </p>

    <div
      v-if="sources.length && !dataDiscarded"
      class="bar"
    >
      <div
        v-if="sources.length > 1"
        class="flex-1"
        :class="mappingOnly ? 'min-w-0' : 'min-w-48'"
      >
        <SimpleSelect
          :model-value="selectedKey"
          :options="sourceOptions"
          :aria-label="side === 'input' ? 'Input source' : 'Output port'"
          @update:model-value="selectSource"
        />
      </div>
      <span
        v-else
        class="muted"
      >{{ sourceLabel(sources[0]) }}</span>
      <Button
        v-if="mappingOnly && view === 'schema' && (fields.length || showValues)"
        type="button"
        size="sm"
        variant="outline"
        class="ml-auto"
        @click="showValues = !showValues"
      >
        {{ showValues ? 'Hide values' : 'Show values' }}
      </Button>
      <SegmentedControl
        v-if="!mappingOnly || items.length"
        :aria-label="mappingOnly ? 'Input data view' : 'Run data view'"
        :model-value="view"
        :options="viewOptions"
        @update:model-value="setView"
      />
    </div>

    <p
      v-if="previewVisible && fields.length"
      class="text-xs text-muted-foreground"
    >
      Each field shows its first available value on this page. Samples may come from different items.
    </p>
    <p
      v-if="mappingOnly && mappingReady && view === 'schema' && items.length && !fields.length"
      class="muted"
    >
      No input fields on this page.
    </p>
    <p
      v-if="mappingOnly && mappingReady && sources.length && !items.length"
      class="muted"
    >
      No items on this input branch.
    </p>
    <template v-if="items.length && (!mappingOnly || mappingReady)">
      <div
        v-if="!mappingOnly"
        class="flex items-center gap-1"
      >
        <Input
          v-model="search"
          placeholder="Search this page"
          aria-label="Search data"
          class="h-8"
        />
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label="Copy current page"
          @click="copy(JSON.stringify(visibleItems.map(({ item }) => item), null, 2))"
        >
          <Copy />
        </Button>
        <Button
          v-if="side === 'output' && canPin"
          size="icon-sm"
          variant="ghost"
          aria-label="Pin output"
          :disabled="pinning"
          @click="pin"
        >
          <Pin />
        </Button>
      </div>
      <ul
        v-if="view === 'schema' && (!mappingOnly || fields.length)"
        class="rounded-md border p-1"
        :class="{ 'max-h-60 overflow-auto': !mappingOnly }"
      >
        <li
          v-for="field in fields"
          :key="field.path"
        >
          <button
            type="button"
            :draggable="!mappingOnly || mappingReady"
            :disabled="mappingOnly && !mappingReady"
            class="block w-full cursor-grab rounded-sm py-1 pr-1 text-left font-mono text-xs hover:bg-muted disabled:cursor-default disabled:opacity-50"
            :style="{ paddingLeft: `${field.depth + 0.25}rem` }"
            :title="`Insert, drag or copy ${field.path}`"
            @dragstart="dragDataField($event, field)"
            @click="mapField(field.path)"
          >
            <span class="flex items-center justify-between gap-2">
              <span class="truncate">{{ field.label }}</span>
              <DataTypeBadge
                :type="field.type"
                class="font-sans"
              />
            </span>
            <span
              v-if="field.preview !== undefined"
              class="mt-0.5 block wrap-anywhere whitespace-pre-wrap text-muted-foreground"
            >{{ field.preview }}</span>
          </button>
        </li>
      </ul>
      <div
        v-else-if="view === 'table' && columns.length"
        class="table-wrap"
      >
        <table>
          <thead>
            <tr>
              <th>#</th>
              <th
                v-for="col in columns"
                :key="col"
              >
                {{ col }}
              </th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="{ item, index } in visibleItems"
              :key="index"
              :class="{ 'bg-primary/10': highlighted === offset + index }"
            >
              <td class="muted">
                <button
                  type="button"
                  :aria-pressed="highlighted === offset + index"
                  @click="highlighted = offset + index"
                >
                  {{ offset + index + 1 }}
                </button>
              </td>
              <td
                v-for="col in columns"
                :key="col"
              >
                <button
                  type="button"
                  class="text-left hover:underline"
                  :title="`Copy ${col}`"
                  @click="copy(cell(item, col))"
                >
                  {{ cell(item, col) }}
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
      <JsonView
        v-else
        class="json"
        :value="visibleItems.map(({ item }) => item)"
      />
      <ItemPager
        v-if="total > PAGE"
        :first="offset"
        :rows="PAGE"
        :total="total"
        @update:first="page"
      />
    </template>
    <p
      v-else-if="!mappingOnly && sources.length && !loading && !dataDiscarded && (status !== 'skipped' || forwarded)"
      class="muted"
    >
      No items.
    </p>
  </div>
</template>

<style scoped>
.data {
  display: flex;
  flex-direction: column;
  gap: 0.6rem;
  min-width: 0;
}
.bar {
  display: flex;
  gap: 0.5rem;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
}
.muted {
  margin: 0;
  font-size: 0.85rem;
  color: var(--muted-foreground);
}
.table-wrap {
  overflow: auto;
  max-height: 55vh;
  border: 1px solid var(--border);
  border-radius: 6px;
}
table {
  border-collapse: collapse;
  font-size: 0.8rem;
  width: max-content;
  min-width: 100%;
}
th,
td {
  padding: 0.3rem 0.5rem;
  border-bottom: 1px solid var(--border);
  text-align: left;
  vertical-align: top;
  max-width: 22rem;
  overflow-wrap: anywhere;
}
th {
  position: sticky;
  top: 0;
  background: var(--card);
}
.json {
  margin: 0;
  max-height: 55vh;
  overflow: auto;
  padding: 0.6rem;
  font-size: 0.78rem;
  border: 1px solid var(--border);
  border-radius: 6px;
}
</style>
