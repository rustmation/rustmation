<script setup lang="ts">
import { create, fromJsonString, toJsonString } from '@bufbuild/protobuf'
import { Code, ConnectError } from '@connectrpc/connect'
import { ChevronRight, Copy, Download, FolderClosed, FolderInput, FolderPlus, GripVertical, ListTree, Pencil, Plus, Tags, Trash2, Upload, X } from '@lucide/vue'
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter, type LocationQueryRaw } from 'vue-router'
import { toast } from 'vue-sonner'

import { errorMessage, flowClient } from '@/api/client'
import SegmentedControl from '@/components/SegmentedControl.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableEmpty, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { useConfirm } from '@/composables/useConfirm'
import FlowRowMenu, { type RowAction } from '@/flow/FlowRowMenu.vue'
import FlowSubflowRows from '@/flow/FlowSubflowRows.vue'
import FolderPicker from '@/flow/FolderPicker.vue'
import SavedFlowViews from '@/flow/SavedFlowViews.vue'
import TagPicker from '@/flow/TagPicker.vue'
import { folderPath, groupBy, type SubflowPage } from '@/flow/directory'
import { flowListQuery, hasFlowListQuery } from '@/flow/listViewState'
import { formatTime } from '@/flow/runview'
import { FlowActivityFilter, FlowListStateSchema, FlowSchema, FlowVersionView, SubflowRole, type Flow, type FlowFolder, type FlowListState, type SavedFlowListView } from '@/gen/rustmation/v1/flow_pb'
import { useAuthStore } from '@/stores/auth'

type FolderRow = { kind: 'folder'; id: string; folder?: FlowFolder; depth: number }
type ListRow =
  | FolderRow
  | { kind: 'flow'; id: string; flow: Flow; depth: number }

type DraggedItem =
  | { kind: 'folder'; folder: FlowFolder }
  | { kind: 'flow'; flow: Flow }

type ListDialog =
  | { kind: 'folder'; folder?: FlowFolder }
  | { kind: 'move'; flow: Flow }
  | { kind: 'tags'; flow: Flow }
  | { kind: 'filter-tags' }

const auth = useAuthStore()
const route = useRoute()
const router = useRouter()
const confirm = useConfirm()
const creating = ref(false)
const transferBusy = ref(false)
const importFile = ref<HTMLInputElement>()
const flows = ref<Flow[]>([])
const folders = ref<FlowFolder[]>([])
const knownTags = ref<string[]>([])
const loading = ref(true)
const listError = ref('')
const catalogueError = ref('')
const refreshNumber = ref(0)
const collapsedFolders = reactive(new Set<string>())
const expandedFlows = reactive(new Set<string>())
const pages = ref(new Map<string, SubflowPage>())
let branchRequest = new AbortController()
const dialog = ref<ListDialog>()
const dialogBusy = ref(false)
const dialogError = ref('')
const selectedFolder = ref('')
const folderName = ref('')
const selectedTags = ref<string[]>([])
const selectUntagged = ref(false)
const draggedItem = ref<DraggedItem>()
const hoveredFolder = ref<string>()
const movingItem = ref(false)
const prefsReady = ref(false)
const savedViews = ref<SavedFlowListView[]>([])
const preferredView = ref<string>()
const prefsRequest = new AbortController()
let changedOnMount = false
let pendingState: FlowListState | undefined
let remembering = false
let expandFolderTimer: ReturnType<typeof setTimeout> | undefined
const directoryDragType = 'application/x-rustmation-directory-item'
const unfiledGroup = 'unfiled'

const viewOptions = [{ value: 'folders', label: 'Folders' }, { value: 'flat', label: 'Flat list' }]
const versionOptions = [{ value: 'draft', label: 'Draft' }, { value: 'published', label: 'Published' }]
const statusOptions = [{ value: 'all', label: 'Any status' }, { value: 'active', label: 'Active' }, { value: 'inactive', label: 'Inactive' }]
const roleOptions = [{ value: 'all', label: 'Any sub-flow role' }, { value: 'caller', label: 'Calls sub-flows' }, { value: 'callable', label: 'Can be called' }]
const activityOptions = [{ value: 'off', label: 'Any execution activity' }, { value: 'all', label: 'Show activity' }, { value: 'never', label: 'Never run' }, { value: 'idle', label: 'No runs in the last…' }]
const daysOptions = [30, 90, 180].map((days) => ({ value: String(days), label: `${days} days` }))
const modeOptions = [{ value: 'all', label: 'All executions' }, { value: 'production', label: 'Production only' }]

function queryText(key: string): string {
  const value = route.query[key]
  return typeof value === 'string' ? value : ''
}

async function setQuery(changes: LocationQueryRaw, replace = false) {
  if (!prefsReady.value) changedOnMount = true
  const query = { ...route.query, ...changes }
  await (replace ? router.replace({ query }) : router.push({ query }))
  if (prefsReady.value && route.name === 'flows') void rememberState(listState.value)
}

function setFilter(key: string, value: string | undefined, defaultValue = 'all') {
  return setQuery({ [key]: value && value !== defaultValue ? value : undefined })
}

const view = computed({
  get: () => queryText('view') === 'flat' ? 'flat' : 'folders',
  set: (value) => { void setFilter('view', value, 'folders') },
})
const version = computed({
  get: () => queryText('version') === 'published' ? 'published' : 'draft',
  set: (value) => { void setFilter('version', value, 'draft') },
})
const versionValue = computed(() => version.value === 'published' ? FlowVersionView.PUBLISHED : FlowVersionView.DRAFT)
const searchInput = ref(queryText('q'))
watch(() => queryText('q'), (value) => { searchInput.value = value })
watch(searchInput, (value, _, onCleanup) => {
  if (value === queryText('q')) return
  const timer = setTimeout(() => { void setQuery({ q: value || undefined }, true) }, 200)
  onCleanup(() => clearTimeout(timer))
})
const folderValue = computed(() => queryText('folder') || 'all')
const folderId = computed(() =>
  /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(folderValue.value) ? folderValue.value : '',
)
const includeSubfolders = computed(() => queryText('subfolders') !== 'no')
const status = computed(() => queryText('status') || 'all')
const role = computed(() => queryText('role') || 'all')
const activity = computed(() => auth.operator ? queryText('activity') || 'off' : 'off')
const days = computed(() => ['30', '180'].includes(queryText('days')) ? queryText('days') : '90')
const mode = computed(() => queryText('mode') === 'production' ? 'production' : 'all')
const tags = computed(() => {
  const values = route.query.tag
  return (Array.isArray(values) ? values : [values]).filter((value): value is string => typeof value === 'string' && value !== '')
})
const untagged = computed(() => queryText('untagged') === 'yes' && !tags.value.length)

const filters = computed(() => ({
  search: queryText('q'),
  folderId: folderId.value,
  includeSubfolders: includeSubfolders.value,
  unfiled: folderValue.value === 'unfiled',
  active: status.value === 'active' ? true : status.value === 'inactive' ? false : undefined,
  tags: tags.value,
  untagged: untagged.value,
  subflowRole: role.value === 'caller' ? SubflowRole.CALLER : role.value === 'callable' ? SubflowRole.CALLABLE : SubflowRole.UNSPECIFIED,
  version: versionValue.value,
  activity: activity.value === 'idle' ? FlowActivityFilter.IDLE : activity.value === 'never' ? FlowActivityFilter.NEVER : FlowActivityFilter.UNSPECIFIED,
  idleDays: Number(days.value),
  productionOnly: mode.value === 'production',
  includeActivity: activity.value !== 'off',
}))
const listState = computed(() => create(FlowListStateSchema, { flat: view.value === 'flat', filters: filters.value }))
const viewSignature = computed(() => JSON.stringify(flowListQuery(listState.value, auth.operator)))
const activeSavedView = computed(() => {
  const matches = savedViews.value.filter((saved) =>
    saved.state && JSON.stringify(flowListQuery(saved.state, auth.operator)) === viewSignature.value,
  )
  return matches.find((saved) => saved.id === preferredView.value) ?? matches[0]
})

async function rememberState(state: FlowListState) {
  pendingState = state
  if (remembering) return
  const owner = auth.user
  remembering = true
  try {
    while (pendingState && owner?.id === auth.user?.id && owner?.tenantId === auth.user?.tenantId) {
      const current = pendingState
      pendingState = undefined
      try {
        await flowClient.rememberFlowListView({ state: current }, { timeoutMs: 3000 })
      } catch (error) {
        if (route.name === 'flows') toast.error('Could not remember the flow filters', { description: errorMessage(error) })
      }
    }
  } finally {
    pendingState = undefined
    remembering = false
  }
}

onMounted(async () => {
  const initialQuery = hasFlowListQuery(route.query)
  try {
    const { views, last } = await flowClient.getFlowListViews({}, { timeoutMs: 3000, signal: prefsRequest.signal })
    if (prefsRequest.signal.aborted || route.name !== 'flows') return
    savedViews.value = views
    if (last && !initialQuery && !changedOnMount && !hasFlowListQuery(route.query)) {
      await router.replace({ query: { ...route.query, ...flowListQuery(last, auth.operator) } })
    }
  } catch (error) {
    if (!prefsRequest.signal.aborted && route.name === 'flows') {
      toast.error('Could not load saved views', { description: errorMessage(error) })
    }
  } finally {
    prefsReady.value = true
    if (changedOnMount && !prefsRequest.signal.aborted && route.name === 'flows') void rememberState(listState.value)
  }
})

function applySavedView(saved: SavedFlowListView) {
  if (!saved.state) return
  preferredView.value = saved.id
  void setQuery(flowListQuery(saved.state, auth.operator))
}

function storeSavedView(saved: SavedFlowListView) {
  preferredView.value = saved.id
  savedViews.value = [...savedViews.value.filter((view) => view.id !== saved.id), saved]
    .sort((a, b) => a.name.localeCompare(b.name))
}

const folderFilters = computed(() => [
  { value: 'all', label: 'All folders' },
  { value: 'unfiled', label: 'Unfiled' },
  ...folders.value.map((folder) => ({ value: folder.id, label: folderPath(folder.path) }))
    .sort((a, b) => a.label.localeCompare(b.label)),
])
const chips = computed<{ label: string; clear: LocationQueryRaw }[]>(() => {
  const result = tags.value.map((tag) => ({ label: tag, clear: { tag: tags.value.filter((item) => item !== tag) } }))
  const choices: { label?: string; clear: LocationQueryRaw }[] = [
    { label: filters.value.search.trim() ? `Search: ${filters.value.search.trim()}` : undefined, clear: { q: undefined } },
    { label: folderValue.value !== 'all' ? folderFilters.value.find(({ value }) => value === folderValue.value)?.label ?? 'Selected folder' : undefined, clear: { folder: undefined, subfolders: undefined } },
    { label: status.value !== 'all' ? statusOptions.find(({ value }) => value === status.value)?.label : undefined, clear: { status: undefined } },
    { label: role.value !== 'all' ? roleOptions.find(({ value }) => value === role.value)?.label : undefined, clear: { role: undefined } },
    { label: untagged.value ? 'Untagged' : undefined, clear: { untagged: undefined } },
    { label: activity.value === 'never' ? 'Never run' : activity.value === 'idle' ? `No runs in ${days.value} days` : undefined, clear: { activity: undefined, mode: undefined, days: undefined } },
    { label: activity.value !== 'off' && mode.value === 'production' ? 'Production only' : undefined, clear: { mode: undefined } },
  ]
  return [...result, ...choices.flatMap(({ label, clear }) => label ? [{ label, clear }] : [])]
})
const filtering = computed(() => chips.value.some(({ clear }) => Object.keys(clear)[0] !== 'mode'))
const foldersById = computed(() => new Map(folders.value.map((folder) => [folder.id, folder])))

function isWithinFolder(id: string, ancestor: string) {
  let folder = foldersById.value.get(id)
  while (folder) {
    if (folder.id === ancestor) return true
    folder = foldersById.value.get(folder.parentId)
  }
  return false
}

const dialogFolders = computed(() => {
  if (dialog.value?.kind !== 'folder' || !dialog.value.folder) return folders.value
  const excluded = dialog.value.folder.id
  return folders.value.filter((folder) => !isWithinFolder(folder.id, excluded))
})
const rows = computed<ListRow[]>(() => {
  if (view.value === 'flat') return flows.value.map((flow) => ({ kind: 'flow', id: flow.id, flow, depth: 0 }))

  const visible = new Set<string>()
  for (const flow of flows.value) {
    let id = flow.folderId
    while (id && !visible.has(id)) {
      visible.add(id)
      id = foldersById.value.get(id)?.parentId ?? ''
    }
  }
  const folderChildren = groupBy(folders.value.filter((folder) => !filtering.value || visible.has(folder.id)), (folder) => folder.parentId)
  const flowChildren = groupBy(flows.value, (flow) => foldersById.value.has(flow.folderId) ? flow.folderId : '')
  const entries: ListRow[] = []
  function appendFlows(id: string, depth: number) {
    for (const flow of flowChildren.get(id) ?? []) entries.push({ kind: 'flow', id: flow.id, flow, depth })
  }
  function appendFolders(parent: string, depth: number) {
    for (const folder of folderChildren.get(parent) ?? []) {
      entries.push({ kind: 'folder', id: folder.id, folder, depth })
      if (collapsedFolders.has(folder.id)) continue
      appendFolders(folder.id, depth + 1)
      appendFlows(folder.id, depth + 1)
    }
  }
  appendFolders('', 0)
  if (!filtering.value || flowChildren.has('') || draggedItem.value) {
    entries.push({ kind: 'folder', id: unfiledGroup, depth: 0 })
    if (!collapsedFolders.has(unfiledGroup)) appendFlows('', 1)
  }
  return entries
})

function invalidateBranches() {
  branchRequest.abort()
  branchRequest = new AbortController()
  pages.value = new Map()
}

watch(versionValue, () => {
  expandedFlows.clear()
  invalidateBranches()
})
watch(() => JSON.stringify(filters.value), () => collapsedFolders.clear())
watch([() => JSON.stringify(filters.value), refreshNumber, prefsReady], async (_, __, onCleanup) => {
  if (!prefsReady.value) return
  const request = new AbortController()
  onCleanup(() => request.abort())
  loading.value = true
  listError.value = ''
  try {
    const result = await flowClient.listFlows({ filters: filters.value }, { signal: request.signal })
    if (!request.signal.aborted) flows.value = result.flows
  } catch (error) {
    if (!request.signal.aborted) listError.value = errorMessage(error)
  } finally {
    if (!request.signal.aborted) loading.value = false
  }
}, { immediate: true })

watch(refreshNumber, async (_, __, onCleanup) => {
  const request = new AbortController()
  onCleanup(() => request.abort())
  catalogueError.value = ''
  try {
    const result = await flowClient.listFlowFolders({}, { signal: request.signal })
    if (!request.signal.aborted) {
      folders.value = result.folders
      knownTags.value = result.tags
    }
  } catch (error) {
    if (!request.signal.aborted) catalogueError.value = errorMessage(error)
  }
}, { immediate: true })
watch([view, () => auth.editor], endDrag)
onBeforeUnmount(() => {
  prefsRequest.abort()
  branchRequest.abort()
  endDrag()
})

function refresh() {
  invalidateBranches()
  refreshNumber.value++
}

async function loadBranch(id: string, offset?: number) {
  const page = pages.value.get(id)
  if (page?.loading || (offset === undefined && page && !page.error)) return
  const signal = branchRequest.signal
  const rows = page?.rows ?? []
  pages.value.set(id, { rows, nextOffset: offset, loading: true })
  try {
    const result = await flowClient.listFlowSubflows({ id, version: versionValue.value, offset }, { signal })
    if (!signal.aborted) pages.value.set(id, {
      rows: [...rows, ...result.subflows], nextOffset: result.nextOffset, loading: false,
    })
  } catch (error) {
    if (!signal.aborted) pages.value.set(id, { rows, nextOffset: offset, loading: false, error: errorMessage(error) })
  }
}

function toggle(set: Set<string>, value: string) {
  if (!set.delete(value)) set.add(value)
}

function startDrag(event: DragEvent, item: DraggedItem) {
  if (!auth.editor || view.value !== 'folders' || movingItem.value || loading.value || !event.dataTransfer) {
    event.preventDefault()
    return
  }
  const source = item.kind === 'flow' ? item.flow : item.folder
  event.dataTransfer.setData(directoryDragType, source.id)
  event.dataTransfer.effectAllowed = 'move'
  draggedItem.value = item
}

function clearHoveredFolder() {
  clearTimeout(expandFolderTimer)
  hoveredFolder.value = undefined
}

function endDrag() {
  clearHoveredFolder()
  draggedItem.value = undefined
}

function canDrop(item: DraggedItem, row: FolderRow) {
  const destination = row.folder?.id ?? ''
  if (item.kind === 'flow') return item.flow.folderId !== destination
  return item.folder.parentId !== destination && !isWithinFolder(destination, item.folder.id)
}

function hoverFolder(event: DragEvent, row: FolderRow) {
  const item = draggedItem.value
  if (!item || !event.dataTransfer?.types.includes(directoryDragType) || !canDrop(item, row)) return
  event.preventDefault()
  event.dataTransfer.dropEffect = 'move'
  if (hoveredFolder.value === row.id) return

  clearHoveredFolder()
  hoveredFolder.value = row.id
  if (row.folder && collapsedFolders.has(row.id)) {
    expandFolderTimer = setTimeout(() => collapsedFolders.delete(row.id), 450)
  }
}

function leaveFolder(event: DragEvent, id: string) {
  if (hoveredFolder.value !== id) return
  if (event.currentTarget instanceof Node && event.relatedTarget instanceof Node
    && event.currentTarget.contains(event.relatedTarget)) return
  clearHoveredFolder()
}

async function moveItem(item: DraggedItem, destination: string) {
  if (item.kind === 'flow') {
    await flowClient.moveFlow({ id: item.flow.id, folderId: destination })
  } else {
    await flowClient.saveFlowFolder({ id: item.folder.id, parentId: destination, keepName: true })
  }
  collapsedFolders.delete(destination || unfiledGroup)
}

async function dropOnFolder(event: DragEvent, row: FolderRow) {
  const item = draggedItem.value
  if (!item) return
  event.preventDefault()
  const source = item.kind === 'flow' ? item.flow : item.folder
  const accepted = event.dataTransfer?.getData(directoryDragType) === source.id && canDrop(item, row)
  endDrag()
  if (!accepted) return

  movingItem.value = true
  try {
    await moveItem(item, row.folder?.id ?? '')
    const destination = row.folder?.name ?? (item.kind === 'flow' ? 'Unfiled' : 'Top level')
    toast.success(`Moved ${source.name} to ${destination}`)
    refresh()
  } catch (error) {
    toast.error(`Could not move ${source.name}`, { description: errorMessage(error) })
  } finally {
    movingItem.value = false
  }
}

function clearFilters() {
  return setQuery({ q: undefined, folder: undefined, subfolders: undefined, status: undefined, role: undefined,
    tag: undefined, untagged: undefined, activity: undefined, days: undefined, mode: undefined })
}

function filterTag(tag: string) {
  if (!tags.value.includes(tag)) void setQuery({ tag: [...tags.value, tag], untagged: undefined })
}

function openDialog(next: ListDialog, folder = '') {
  dialogError.value = ''
  selectedFolder.value = folder
  folderName.value = next.kind === 'folder' ? next.folder?.name ?? '' : ''
  selectedTags.value = next.kind === 'tags' ? [...next.flow.settings?.tags ?? []] : [...tags.value]
  selectUntagged.value = untagged.value
  dialog.value = next
}

const dialogTitle = computed(() => {
  switch (dialog.value?.kind) {
    case 'folder': return dialog.value.folder ? 'Edit folder' : 'New folder'
    case 'move': return 'Move to folder'
    case 'tags': return 'Edit tags'
    case 'filter-tags': return 'Filter by tags'
    default: return ''
  }
})

async function saveDialog() {
  const current = dialog.value
  if (!current || dialogBusy.value) return
  dialogError.value = ''
  dialogBusy.value = true
  try {
    switch (current.kind) {
      case 'folder':
        await flowClient.saveFlowFolder({ id: current.folder?.id, parentId: selectedFolder.value, name: folderName.value.trim() })
        collapsedFolders.delete(selectedFolder.value)
        break
      case 'move':
        await moveItem({ kind: 'flow', flow: current.flow }, selectedFolder.value)
        break
      case 'tags':
        await flowClient.updateFlowTags({ id: current.flow.id, tags: selectedTags.value, expectedDraftVersion: current.flow.draftVersion })
        break
      case 'filter-tags':
        await setQuery({ tag: selectUntagged.value ? undefined : selectedTags.value, untagged: selectUntagged.value ? 'yes' : undefined })
        dialog.value = undefined
        return
    }
    dialog.value = undefined
    refresh()
  } catch (error) {
    if (current.kind === 'tags' && ConnectError.from(error).code === Code.FailedPrecondition) {
      toast.error('The flow draft changed. Reopen Edit tags to apply your changes.')
      dialog.value = undefined
      refresh()
    } else {
      dialogError.value = errorMessage(error)
    }
  } finally {
    dialogBusy.value = false
  }
}

function fail(error: unknown) {
  toast.error('Request failed', { description: errorMessage(error) })
}

async function createFlow(destination = folderId.value) {
  creating.value = true
  try {
    const { flow } = await flowClient.createFlow({ name: 'Untitled flow', folderId: destination })
    if (flow) await router.push(`/flows/${flow.id}`)
  } catch (error) {
    fail(error)
  } finally {
    creating.value = false
  }
}

async function remove(flow: Flow) {
  const ok = await confirm({
    title: 'Delete flow',
    message: `Delete “${flow.name}” and all of its executions?`,
    confirmLabel: 'Delete',
    destructive: true,
  })
  if (!ok) return
  try {
    await flowClient.deleteFlow({ id: flow.id })
    refresh()
  } catch (error) {
    fail(error)
  }
}

async function removeFolder(folder: FlowFolder) {
  const ok = await confirm({
    title: 'Delete folder',
    message: `Delete the empty folder “${folder.name}”?`,
    confirmLabel: 'Delete',
    destructive: true,
  })
  if (!ok) return
  try {
    await flowClient.deleteFlowFolder({ id: folder.id })
    if (folderId.value === folder.id) await setFilter('folder', undefined)
    refresh()
  } catch (error) {
    fail(error)
  }
}

async function loadDefinition(id: string) {
  const { flow } = await flowClient.getFlow({ id })
  if (!flow) throw new Error('Flow not found')
  return flow
}

async function saveCopy(flow: Flow, name: string, destination?: string) {
  const { flow: saved } = await flowClient.saveFlow({
    flow: { name, enabled: false, settings: flow.settings, nodes: flow.nodes, edges: flow.edges },
    folderId: destination,
  })
  if (saved) await router.push(`/flows/${saved.id}`)
}

async function duplicate(flow: Flow) {
  transferBusy.value = true
  try {
    const source = await loadDefinition(flow.id)
    await saveCopy(source, `${source.name} copy`, source.folderId)
  } catch (error) {
    fail(error)
  } finally {
    transferBusy.value = false
  }
}

async function exportFlow(id: string) {
  transferBusy.value = true
  try {
    const { name, nodes, edges, settings } = await loadDefinition(id)
    const portableSettings = settings && { ...settings, errorFlowId: '', folder: '' }
    const text = toJsonString(FlowSchema, create(FlowSchema, { name, nodes, edges, settings: portableSettings }), { prettySpaces: 2 })
    const url = URL.createObjectURL(new Blob([text], { type: 'application/json' }))
    const link = document.createElement('a')
    link.href = url
    link.download = `${name.replace(/[^a-z0-9._-]+/gi, '-') || 'flow'}.json`
    link.click()
    URL.revokeObjectURL(url)
  } catch (error) {
    fail(error)
  } finally {
    transferBusy.value = false
  }
}

async function importFlow() {
  const input = importFile.value
  const file = input?.files?.[0]
  if (!input || !file) return
  input.value = ''
  transferBusy.value = true
  try {
    if (file.size > 4 * 1024 * 1024) throw new Error('Flow import is limited to 4 MiB')
    const flow = fromJsonString(FlowSchema, await file.text())
    if (flow.settings) flow.settings.errorFlowId = ''
    const destination = folderValue.value === 'unfiled' ? '' : folderId.value || undefined
    await saveCopy(flow, flow.name || 'Imported flow', destination)
  } catch (error) {
    fail(error)
  } finally {
    transferBusy.value = false
  }
}

function activityLabel(flow: Flow) {
  const data = flow.activity
  if (!data) return '—'
  if (!data.lastStartedAt) return data.historyComplete ? 'Never run' : 'History incomplete'
  const observed = !data.historyComplete && Date.parse(data.lastStartedAt) < Date.parse(data.observedSince)
  return `${observed ? 'Last observed: ' : ''}${formatTime(data.lastStartedAt)}`
}

function folderActions(folder: FlowFolder): RowAction[] {
  const actions: RowAction[] = [
    { label: 'New flow', icon: Plus, run: () => createFlow(folder.id), disabled: creating.value },
    { label: 'New subfolder', icon: FolderPlus, run: () => openDialog({ kind: 'folder' }, folder.id) },
    { label: 'Edit folder', icon: Pencil, run: () => openDialog({ kind: 'folder', folder }, folder.parentId) },
  ]
  if (!folder.hasContents) {
    actions.push({ label: 'Delete folder', icon: Trash2, run: () => removeFolder(folder), destructive: true })
  }
  return actions
}

function flowActions(flow: Flow): RowAction[] {
  const exportJson = { label: 'Export JSON', icon: Download, run: () => exportFlow(flow.id), disabled: transferBusy.value }
  if (!auth.editor) return [exportJson]
  return [
    { label: 'Move to folder', icon: FolderInput, run: () => openDialog({ kind: 'move', flow }, flow.folderId) },
    { label: 'Edit tags', icon: Tags, run: () => openDialog({ kind: 'tags', flow }) },
    { label: 'Duplicate', icon: Copy, run: () => duplicate(flow), disabled: transferBusy.value },
    exportJson,
    { label: 'Delete flow', icon: Trash2, run: () => remove(flow), destructive: true },
  ]
}
</script>

<template>
  <section class="p-5">
    <header class="mb-4 flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-2xl font-semibold">
        Flows
      </h1>
      <div class="flex flex-wrap items-center gap-2">
        <SegmentedControl
          v-model="view"
          :options="viewOptions"
          aria-label="Flow list view"
        />
        <template v-if="auth.editor">
          <input
            ref="importFile"
            type="file"
            accept=".json,application/json"
            hidden
            @change="importFlow"
          >
          <Button
            variant="outline"
            :disabled="transferBusy"
            @click="importFile?.click()"
          >
            <Upload /> Import JSON
          </Button>
          <Button
            variant="outline"
            @click="openDialog({ kind: 'folder' }, folderId)"
          >
            <FolderPlus /> New folder
          </Button>
          <Button
            :disabled="creating"
            @click="createFlow()"
          >
            <Plus /> New flow
          </Button>
        </template>
      </div>
    </header>

    <div class="mb-3 space-y-3 rounded-lg border bg-muted/25 p-3">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <Input
          v-model="searchInput"
          class="w-full sm:max-w-sm"
          placeholder="Search flows, tags, and folders"
          aria-label="Search flows, tags, and folders"
          :maxlength="300"
        />
        <div class="flex items-center gap-2 whitespace-nowrap text-sm text-muted-foreground">
          Sub-flow links
          <SegmentedControl
            v-model="version"
            :options="versionOptions"
            aria-label="Version of sub-flow links"
          />
        </div>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <div class="w-44">
          <SimpleSelect
            :model-value="folderValue"
            :options="folderFilters"
            aria-label="Filter by folder"
            @update:model-value="(value) => setFilter('folder', value)"
          />
        </div>
        <label
          v-if="folderId"
          class="inline-flex items-center gap-1.5 px-1 text-xs"
        >
          <input
            type="checkbox"
            :checked="includeSubfolders"
            @change="setFilter('subfolders', includeSubfolders ? 'no' : 'all')"
          >
          Include subfolders
        </label>
        <div class="w-34">
          <SimpleSelect
            :model-value="status"
            :options="statusOptions"
            aria-label="Filter by active status"
            @update:model-value="(value) => setFilter('status', value)"
          />
        </div>
        <div class="w-44">
          <SimpleSelect
            :model-value="role"
            :options="roleOptions"
            aria-label="Filter by sub-flow role"
            @update:model-value="(value) => setFilter('role', value)"
          />
        </div>
        <Button
          variant="outline"
          size="sm"
          @click="openDialog({ kind: 'filter-tags' })"
        >
          <Tags /> Tags{{ tags.length ? ` (${tags.length})` : '' }}
        </Button>
        <template v-if="auth.operator">
          <div class="w-52">
            <SimpleSelect
              :model-value="activity"
              :options="activityOptions"
              aria-label="Filter by execution activity"
              @update:model-value="(value) => setFilter('activity', value, 'off')"
            />
          </div>
          <div
            v-if="activity === 'idle'"
            class="w-27"
          >
            <SimpleSelect
              :model-value="days"
              :options="daysOptions"
              aria-label="Idle period"
              @update:model-value="(value) => setFilter('days', value, '90')"
            />
          </div>
          <div
            v-if="activity !== 'off'"
            class="w-39"
          >
            <SimpleSelect
              :model-value="mode"
              :options="modeOptions"
              aria-label="Execution activity scope"
              @update:model-value="(value) => setFilter('mode', value)"
            />
          </div>
        </template>
        <SavedFlowViews
          v-if="prefsReady"
          :views="savedViews"
          :state="listState"
          :selected="activeSavedView"
          @apply="applySavedView"
          @saved="storeSavedView"
          @reloaded="(views) => savedViews = views"
          @deleted="(id) => savedViews = savedViews.filter((saved) => saved.id !== id)"
        />
      </div>
      <div
        v-if="chips.length"
        class="flex flex-wrap items-center gap-1.5"
      >
        <Button
          v-for="chip in chips"
          :key="`${Object.keys(chip.clear)[0]}:${chip.label}`"
          size="sm"
          variant="secondary"
          :aria-label="`Remove filter: ${chip.label}`"
          @click="setQuery(chip.clear)"
        >
          {{ chip.label }} <X />
        </Button>
        <Button
          size="sm"
          variant="ghost"
          @click="clearFilters"
        >
          Clear filters
        </Button>
      </div>
    </div>

    <div
      v-if="listError || catalogueError"
      class="mb-3 flex items-center gap-2 text-sm text-destructive"
      role="alert"
    >
      {{ listError || catalogueError }}
      <Button
        size="sm"
        variant="outline"
        @click="refresh"
      >
        Retry
      </Button>
    </div>
    <p
      v-if="loading"
      class="mb-2 text-sm text-muted-foreground"
      role="status"
    >
      Loading flows…
    </p>
    <Table :aria-busy="loading">
      <TableHeader>
        <TableRow>
          <TableHead>Name</TableHead>
          <TableHead>Active</TableHead>
          <TableHead>{{ activity !== 'off' ? 'Last execution started' : 'Last run' }}</TableHead>
          <TableHead>Updated</TableHead>
          <TableHead class="w-12">
            <span class="sr-only">Actions</span>
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        <template
          v-for="row in rows"
          :key="`${row.kind}:${row.id}`"
        >
          <TableRow
            v-if="row.kind === 'folder'"
            class="bg-muted/45 data-[drop-active=true]:bg-primary/15 data-[drop-active=true]:outline data-[drop-active=true]:-outline-offset-1 data-[drop-active=true]:outline-primary/60"
            :data-drop-active="hoveredFolder === row.id ? true : undefined"
            @dragover="hoverFolder($event, row)"
            @dragleave="leaveFolder($event, row.id)"
            @drop="dropOnFolder($event, row)"
          >
            <TableCell
              :colspan="4"
              :style="{ paddingInlineStart: `${Math.min(row.depth, 12) * 1.15 + 0.6}rem` }"
            >
              <div class="flex flex-wrap items-center gap-x-1.5">
                <span
                  v-if="auth.editor && row.folder"
                  :draggable="!movingItem && !loading"
                  :title="`Drag folder ${row.folder.name}`"
                  aria-hidden="true"
                  class="inline-flex cursor-grab select-none items-center rounded p-1 text-muted-foreground hover:bg-muted active:cursor-grabbing"
                  @dragstart="startDrag($event, { kind: 'folder', folder: row.folder })"
                  @dragend="endDrag"
                >
                  <GripVertical class="pointer-events-none size-4" />
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  class="font-semibold"
                  :aria-expanded="!collapsedFolders.has(row.id)"
                  @click="toggle(collapsedFolders, row.id)"
                >
                  <ChevronRight :class="{ 'rotate-90': !collapsedFolders.has(row.id) }" />
                  <FolderClosed class="text-muted-foreground" />
                  {{ row.folder?.name ?? 'Unfiled' }}
                </Button>
                <small
                  v-if="row.folder && !row.folder.hasContents"
                  class="text-muted-foreground"
                >Empty folder</small>
                <small
                  v-else-if="!row.folder && draggedItem && canDrop(draggedItem, row)"
                  class="text-muted-foreground"
                >{{ draggedItem.kind === 'folder' ? 'Drop here to move to top level' : 'Drop here to unfile' }}</small>
              </div>
            </TableCell>
            <TableCell class="text-right">
              <FlowRowMenu
                v-if="row.folder && auth.editor"
                :label="`Actions for folder ${row.folder.name}`"
                :actions="folderActions(row.folder)"
              />
            </TableCell>
          </TableRow>
          <template v-else>
            <TableRow>
              <TableCell :style="{ paddingInlineStart: `${Math.min(row.depth, 12) * 1.15 + 0.6}rem` }">
                <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span
                    v-if="auth.editor && view === 'folders'"
                    :draggable="!movingItem && !loading"
                    :title="`Drag flow ${row.flow.name}`"
                    aria-hidden="true"
                    class="inline-flex cursor-grab select-none items-center rounded p-1 text-muted-foreground hover:bg-muted active:cursor-grabbing"
                    @dragstart="startDrag($event, { kind: 'flow', flow: row.flow })"
                    @dragend="endDrag"
                  >
                    <GripVertical class="pointer-events-none size-4" />
                  </span>
                  <RouterLink
                    :to="`/flows/${row.id}`"
                    class="font-medium text-primary-text hover:underline"
                  >
                    {{ row.flow.name }}
                  </RouterLink>
                  <Button
                    v-if="row.flow.subflowCount"
                    size="sm"
                    variant="ghost"
                    :aria-label="`Sub-flows called by ${row.flow.name}`"
                    :aria-expanded="expandedFlows.has(row.id)"
                    @click="toggle(expandedFlows, row.id)"
                  >
                    <ListTree />
                    {{ row.flow.subflowCount }} {{ row.flow.subflowCount === 1 ? 'sub-flow' : 'sub-flows' }}
                  </Button>
                  <span
                    v-else-if="version === 'published' && !row.flow.publishedVersion"
                    class="text-xs text-muted-foreground"
                  >Not published</span>
                </div>
                <div class="mt-1 flex flex-wrap items-center gap-1">
                  <span
                    v-if="view === 'flat'"
                    class="text-xs text-muted-foreground"
                  >{{ folderPath(row.flow.folderPath) || 'Unfiled' }}</span>
                  <button
                    v-for="tag in row.flow.settings?.tags ?? []"
                    :key="tag"
                    type="button"
                    class="rounded-full focus-visible:ring-2"
                    :aria-label="`Filter by tag ${tag}`"
                    @click="filterTag(tag)"
                  >
                    <Badge
                      variant="outline"
                      class="hover:bg-muted"
                    >
                      {{ tag }}
                    </Badge>
                  </button>
                </div>
              </TableCell>
              <TableCell>
                <Badge :variant="row.flow.enabled ? 'default' : 'secondary'">
                  {{ row.flow.enabled ? 'active' : 'inactive' }}
                </Badge>
              </TableCell>
              <TableCell>
                <span
                  v-if="activity !== 'off'"
                  class="text-sm text-muted-foreground"
                >{{ activityLabel(row.flow) }}</span>
                <span
                  v-else-if="row.flow.lastRun"
                  class="inline-flex flex-wrap items-center gap-2"
                >
                  <StatusBadge :status="row.flow.lastRun.status" />
                  <small class="text-muted-foreground">{{ formatTime(row.flow.lastRun.at) }}</small>
                </span>
                <span
                  v-else
                  class="text-muted-foreground"
                >No retained runs</span>
              </TableCell>
              <TableCell>{{ formatTime(row.flow.updatedAt) }}</TableCell>
              <TableCell class="text-right">
                <FlowRowMenu
                  :label="`Actions for flow ${row.flow.name}`"
                  :actions="flowActions(row.flow)"
                />
              </TableCell>
            </TableRow>
            <FlowSubflowRows
              v-if="row.flow.subflowCount && expandedFlows.has(row.id)"
              :ancestors="[row.id]"
              :indent="row.depth + 1"
              :pages="pages"
              :load="loadBranch"
            />
          </template>
        </template>
        <TableEmpty
          v-if="!loading && !listError && !flows.length"
          :colspan="5"
        >
          {{ filtering ? 'No flows match the current filters.' : 'No flows yet.' }}
        </TableEmpty>
      </TableBody>
    </Table>

    <Dialog
      :open="!!dialog"
      @update:open="(open) => { if (!open && !dialogBusy) dialog = undefined }"
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{{ dialogTitle }}</DialogTitle>
          <DialogDescription v-if="dialog?.kind === 'folder'">
            Choose a name and a parent folder.
          </DialogDescription>
          <DialogDescription v-else-if="dialog?.kind === 'move'">
            Choose a folder for {{ dialog.flow.name }}.
          </DialogDescription>
          <DialogDescription v-else-if="dialog?.kind === 'tags'">
            Tag changes for {{ dialog.flow.name }} are saved to its draft and appear here immediately.
          </DialogDescription>
          <DialogDescription v-else>
            Find flows with all selected tags, or show just untagged flows.
          </DialogDescription>
        </DialogHeader>
        <form
          class="space-y-4"
          @submit.prevent="saveDialog"
        >
          <template v-if="dialog?.kind === 'folder'">
            <Input
              v-model="folderName"
              aria-label="Folder name"
              :maxlength="120"
              placeholder="Folder name"
              required
            />
            <FolderPicker
              v-model="selectedFolder"
              :folders="dialogFolders"
              empty-label="Top level"
              aria-label="Parent folder"
            />
          </template>
          <FolderPicker
            v-else-if="dialog?.kind === 'move'"
            v-model="selectedFolder"
            :folders="folders"
            aria-label="Destination folder"
          />
          <template v-else>
            <TagPicker
              v-model="selectedTags"
              :suggestions="knownTags"
              :existing-only="dialog?.kind === 'filter-tags'"
              :disabled="dialog?.kind === 'filter-tags' && selectUntagged"
            />
            <label
              v-if="dialog?.kind === 'filter-tags'"
              class="flex items-center gap-2 text-sm"
            >
              <input
                v-model="selectUntagged"
                type="checkbox"
              >
              Untagged
            </label>
          </template>
          <p
            v-if="dialogError"
            role="alert"
            class="text-sm text-destructive"
          >
            {{ dialogError }}
          </p>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              :disabled="dialogBusy"
              @click="dialog = undefined"
            >
              Cancel
            </Button>
            <Button
              type="submit"
              :disabled="dialogBusy || (dialog?.kind === 'folder' && !folderName.trim())"
            >
              {{ dialog?.kind === 'filter-tags' ? 'Apply filters' : 'Save' }}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
