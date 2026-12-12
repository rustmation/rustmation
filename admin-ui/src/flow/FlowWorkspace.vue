<script setup lang="ts">
import { clone, create, fromJsonString, toJsonString } from '@bufbuild/protobuf'
import { Background, type Connection, ConnectionLineType, Controls, type Edge, type EdgeMouseEvent, type FinalConnectionState, MiniMap, type Node, type NodeMouseEvent, type OnBeforeDelete, PanOnScrollMode, VueFlow, useConnection, useVueFlow } from '@xyflow/vue'
import { Archive, ArrowLeft, Bug, FileClock, FileJson, History, Info, Play, Save, Search, Settings, Sparkles, Square, StickyNote, TriangleAlert } from '@lucide/vue'
import { useElementBounding, useWindowSize } from '@vueuse/core'
import { ContextMenuContent, ContextMenuItem, ContextMenuPortal, ContextMenuRoot } from 'reka-ui'
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, provide, reactive, ref, shallowRef, useId, watch, watchEffect } from 'vue'
import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute, useRouter } from 'vue-router'
import { toast } from 'vue-sonner'

import '@xyflow/vue/dist/style.css'

import EnvironmentSelect from '@/components/EnvironmentSelect.vue'
import JsonTextarea from '@/components/JsonTextarea.vue'
import { errorMessage, flowClient, packageClient, runClient, versionClient } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import SimpleSelect from '@/components/SimpleSelect.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { useConfirm } from '@/composables/useConfirm'
import { AssistantPurpose } from '@/gen/wormation/v1/assistant_pb'
import { type Flow, type FlowFolder, FlowSchema, FlowSettingsSchema, type NodeSettings } from '@/gen/wormation/v1/flow_pb'
import { HistoricalRunMode } from '@/gen/wormation/v1/run_pb'
import { setPageTitle } from '@/lib/pageTitle'
import { useFlowStore } from '@/stores/flows'
import { useAuthStore } from '@/stores/auth'
import { useRunStore } from '@/stores/run'

import DebugPanel from './DebugPanel.vue'
import RunTracePanel from './RunTracePanel.vue'
import ExecutionError from './ExecutionError.vue'
import ExecutionsDrawer from './ExecutionsDrawer.vue'
import FlowBreadcrumbs from './FlowBreadcrumbs.vue'
import FlowEdge from './FlowEdge.vue'
import FlowNode from './FlowNode.vue'
import FolderPicker from './FolderPicker.vue'
import NodeActions from './NodeActions.vue'
import NodePalette from './NodePalette.vue'
import QuickAddPopup from './QuickAddPopup.vue'
import NodeSidePanel from './NodeSidePanel.vue'
import PackageMemberTestDialog from './PackageMemberTestDialog.vue'
import TagPicker from './TagPicker.vue'
import TriggerPanel from './TriggerPanel.vue'
import VersionDialog from './VersionDialog.vue'
import { type EdgeData, NODE_COMPONENT, type NodeData, fromGraph, graphEdge, nextNodeId, parseConfig, port, toGraph } from './convert'
import { dataPolicies } from './dataPolicy'
import { debugEntries, debugLogNames, edgeItems, failedNode, formatTime, LOG_NODE_TYPE, totalItems } from './runview'
import { editorEnvironment } from './environment'
import { type AssistantEntry, editorAssistant } from './assistant'
import { connectionAvailable, insertionPorts, sameConnection, splitEdge } from './connections'
import { copyGraph, duplicateGraph, EditorHistory, layoutGraph, preservesTrigger } from './editorCommands'
import { type Config, DRAG_TYPE, bypassPort, defaultConfig, hasRuntimePorts, inputPorts, outputPorts } from './schema'
import type { PortNeed } from './nodeSearch'
import { flowPackage } from './packageContext'
import { type QuickAddLink, type XY, inputPortFree, outputKey, overlaps, placeAtPoint, quickAddConnection, quickAddKey } from './quickAdd'
import { rememberNodeType } from './recentNodes'

const props = defineProps<{ id: string }>()
const route = useRoute()
const router = useRouter()
const store = useFlowStore()
const run = useRunStore()
const { screenToFlowPosition, flowToScreenPosition, fitView, getViewport, setViewport, setCenter, getInternalNode, addSelectedNodes, addSelectedEdges, deleteElements } = useVueFlow<Node<NodeData>, Edge<EdgeData>>()
const auth = useAuthStore()
const confirm = useConfirm()
const DELETE_KEYS = ['Delete', 'Backspace']
const ZOOM_KEYS = ['Meta', 'Control']
const FIT_VIEW_OPTIONS = { maxZoom: 1 }
const arrowId = `flow-arrow-${useId()}`
const arrowColors = { main: 'var(--flow-edge-color)', routed: 'var(--success)', error: 'var(--destructive)' }

const loaded = ref(false)
const loadError = ref('')
const name = ref('')
const packageName = ref('')
const packageSnapshot = ref(false)
provide(flowPackage, packageName)
watchEffect(() => {
  if (route.name === 'flow' && route.params.id === props.id) {
    const fallbackTitle = route.meta.title
    setPageTitle(name.value.trim() || fallbackTitle)
  }
}, { flush: 'post' })
const enabled = ref(false)
const draftVersion = ref(0n)
const publishedVersion = ref(0n)
const showVersions = ref(false)
const versionMode = ref<'history' | 'publish'>('history')
const activating = ref(false)
const nodes = ref<Node<NodeData>[]>([])
const edges = ref<Edge<EdgeData>[]>([])
const breakpoints = shallowRef(new Set<string>())
const honorBreakpoints = ref(false)
const markedNodeIds = computed(() => nodes.value.filter((node) => breakpoints.value.has(node.id)).map((node) => node.id))
const continuing = ref(false)
type RecordedData = {
  selection: 'node' | 'execution'
  runId: string
  nodeId: string
  type: string
  label: string
  timestamp: string
  trigger: string
  wiring: string
  hasInput: boolean
  hasOutput: boolean
}
const recorded = shallowRef<RecordedData>()
watch(() => props.id, () => {
  recorded.value = undefined
  breakpoints.value = new Set()
  honorBreakpoints.value = false
})
const selectedId = ref<string>()
const selectedEdgeId = ref<string>()
const canvas = ref<HTMLElement>()
const palette = ref<InstanceType<typeof NodePalette>>()
const nodePanel = ref<InstanceType<typeof NodeSidePanel>>()
const { width: windowWidth } = useWindowSize({ includeScrollbar: false })
const { left: canvasLeft } = useElementBounding(canvas, { windowScroll: false })
// Leave space for the canvas after accounting for the palette's current width.
const maxNodePanelWidth = computed(() => Math.max(0, Math.floor((windowWidth.value - canvasLeft.value) * 0.8)))
const nodeMenu = ref<{ id: string; point?: { x: number; y: number } }>()
const canvasMenuPoint = ref<XY>()
const canvasMenuReference = computed(() => {
  const point = canvasMenuPoint.value
  return point ? { getBoundingClientRect: () => new DOMRect(point.x, point.y) } : undefined
})
const saving = ref(false)
const starting = ref(false)
const showExecutions = ref(false)
let executionRequest: AbortController | undefined
const showDebug = ref(false)
const traceJump = ref<{ nodeId: string; key: number }>()
const debugPanelId = useId()
const debugRun = shallowRef<{ id: string; names: ReadonlyMap<string, string> }>()
const partialRun = shallowRef<{ id: string; nodeId: string; action: 'input' | 'test' }>()
const inputTrigger = ref<string>()
watch(selectedId, () => { inputTrigger.value = undefined })
const showInput = ref(false)
const runAfterInputEdit = shallowRef<() => Promise<void>>()
const showMemberTest = ref(false)
const memberTestTrigger = ref<string>()
const memberInputLoad = shallowRef<{ draft: Flow; nodeId: string; items: string; environment: string }>()
const memberSamples = ref({ items: '[{}]', environment: 'default' })
const showSettings = ref(false)
const showSearch = ref(false)
const canvasSearch = ref('')
const minimap = ref(true)
const history = reactive(new EditorHistory())
let applyingHistory = false
let dragging = false
/** Set while one edit spans several ticks (node, then its edge) so it records one history entry. */
let batching = false
const AssistantPanel = defineAsyncComponent(() => import('./AssistantPanel.vue'))
const assistantOpen = ref(false)
const assistantEntry = ref<AssistantEntry>()
const flowSettings = ref(create(FlowSettingsSchema))
provide(editorEnvironment, computed(() => flowSettings.value.environment))
const pendingSettings = ref(create(FlowSettingsSchema))
const folderId = ref('')
const pendingFolder = ref('')
const folders = ref<FlowFolder[]>([])
const knownTags = ref<string[]>([])
const loadingFolders = ref(false)
const applyingSettings = ref(false)
const archivingFlow = ref(false)
const archivedAt = ref('')
const errorFlows = ref<{ value: string; label: string }[]>([])
const errorFlowOptions = computed(() => {
  const selected = pendingSettings.value.errorFlowId
  const options = [{ value: 'none', label: 'None' }, ...errorFlows.value]
  if (selected && !options.some((flow) => flow.value === selected)) {
    options.push({ value: selected, label: 'Unavailable flow' })
  }
  return options
})
const policyOptions = dataPolicies.map(({ label, policy }) => ({ label, value: String(policy) }))
const policyDetail = computed(() => dataPolicies.find(({ policy }) => policy === pendingSettings.value.dataPolicy)?.detail)

async function loadFolderCatalogue() {
  const result = await flowClient.listFlowFolders({})
  folders.value = result.folders
  knownTags.value = result.tags
}

async function openSettings() {
  pendingSettings.value = clone(FlowSettingsSchema, flowSettings.value)
  pendingFolder.value = folderId.value
  showSettings.value = true
  loadingFolders.value = true
  await Promise.all([
    flowClient.listFlows({}).then(({ flows }) => {
      errorFlows.value = flows.filter((flow) => flow.hasErrorTrigger && flow.id !== props.id)
        .map((flow) => ({ value: flow.id, label: flow.name }))
    }).catch((error: unknown) => notifyError('Could not load error flows', { error })),
    loadFolderCatalogue().catch((error: unknown) => notifyError('Could not load folders and tags', { error }))
      .finally(() => { loadingFolders.value = false }),
  ])
}

function selectPolicy(value: string | undefined) {
  const option = dataPolicies.find(({ policy }) => String(policy) === value)
  if (option) pendingSettings.value.dataPolicy = option.policy
}

async function applySettings() {
  if (applyingSettings.value || archivingFlow.value) return
  applyingSettings.value = true
  try {
    const destination = pendingFolder.value
    if (destination !== folderId.value) {
      await flowClient.moveFlow({ id: props.id, folderId: destination })
      folderId.value = destination
    }
    flowSettings.value = pendingSettings.value
    showSettings.value = false
  } catch (error) {
    notifyError('Could not move the flow', { error })
  } finally {
    applyingSettings.value = false
  }
}

async function archiveFlow() {
  if (readonly.value || packageName.value || applyingSettings.value || saving.value || archivingFlow.value) return
  const id = props.id
  archivingFlow.value = true
  try {
    const accepted = await confirm({
      title: 'Archive flow',
      message: `Archive “${name.value.trim() || 'Untitled flow'}”? New runs will be blocked and execution history will remain available.`
        + (unsaved.value ? ' Unsaved changes will be discarded.' : ''),
      confirmLabel: 'Archive',
    })
    if (!accepted || route.params.id !== id) return
    await flowClient.archiveFlow({ id })
    if (route.params.id !== id) return
    // The archive confirmation already covered discarding the editor draft.
    savedSnapshot.value = snapshot(stash.value)
    showSettings.value = false
    toast.success('Flow archived')
    await router.replace({ name: 'flows' })
  } catch (error) {
    notifyError('Could not archive the flow', { error })
  } finally {
    archivingFlow.value = false
  }
}

// While a past execution is open, the editable graph is parked here.
const stash = ref<{ nodes: Node<NodeData>[]; edges: Edge<EdgeData>[] }>()
const readonly = computed(() => !!stash.value || !!archivedAt.value || packageSnapshot.value || !auth.editor)
const canAddStickyNote = computed(() => loaded.value && !readonly.value && store.typeMap.has('core.note'))
const activeEdge = computed(() =>
  !readonly.value && loaded.value && selectedEdgeId.value && !selectedId.value
    ? edges.value.find((edge) => edge.selected && edge.id === selectedEdgeId.value)
    : undefined,
)

const selected = computed(() => nodes.value.find((n) => n.id === selectedId.value))
const eventTriggerKinds = new Set(['trigger.rss', 'trigger.file', 'trigger.imap', 'trigger.kafka', 'trigger.mqtt'])
const selectedTriggerPanel = computed(() => {
  const kind = selected.value?.data?.type
  if (!kind || stash.value) return undefined
  if (eventTriggerKinds.has(kind)) return 'poll'
  if (!readonly.value && (kind === 'trigger.webhook' || kind === 'trigger.cron')) return kind
  return undefined
})
const typeOf = (nodeId: string | null | undefined) =>
  store.typeMap.get(nodes.value.find((n) => n.id === nodeId)?.data?.type ?? '')
const triggerIds = computed(() => nodes.value
  .filter((node) => node.data && store.typeMap.get(node.data.type)?.trigger)
  .map((node) => node.id))
const protectedTriggerId = computed(() => triggerIds.value.length === 1 ? triggerIds.value[0] : undefined)
watch(readonly, () => {
  nodeMenu.value = undefined
  canvasMenuPoint.value = undefined
})
watch(() => nodes.value, (currentNodes) => {
  const target = nodeMenu.value
  if (target && !currentNodes.some((node) => node.id === target.id)) nodeMenu.value = undefined
})
const portRequests = new Map<string, { key: string; abort: AbortController; outputs?: string[] }>()
onUnmounted(() => portRequests.forEach(({ abort }) => abort.abort()))
watch(() => nodes.value.flatMap((node) =>
  node.data && hasRuntimePorts(typeOf(node.id))
    ? [{ id: node.id, type: node.data.type, configJson: JSON.stringify(node.data.config) }]
    : [],
), (pending) => {
  const ids = new Set(pending.map(({ id }) => id))
  for (const [id, request] of portRequests) {
    if (!ids.has(id)) {
      request.abort.abort()
      portRequests.delete(id)
    }
  }
  for (const { id, type, configJson } of pending) {
    const key = JSON.stringify([type, configJson])
    const previous = portRequests.get(id)
    if (previous?.key === key) {
      if (previous.outputs && !nodes.value.find((node) => node.id === id)?.data?.runtimePorts) {
        setRuntimePorts(id, previous.outputs)
      }
      continue
    }
    previous?.abort.abort()
    const abort = new AbortController()
    const request: { key: string; abort: AbortController; outputs?: string[] } = { key, abort }
    portRequests.set(id, request)
    void flowClient.inspectNodePorts({ type, configJson }, { signal: abort.signal }).then(({ outputs }) => {
      if (abort.signal.aborted) return
      request.outputs = outputs
      setRuntimePorts(id, outputs)
    }).catch((error: unknown) => {
      if (!abort.signal.aborted) notifyError('Could not load plugin ports', { error })
    })
  }
})

function setRuntimePorts(id: string, runtimePorts: string[]) {
  nodes.value = nodes.value.map((node) => node.id === id && node.data
    ? { ...node, data: { ...node.data, runtimePorts } } : node)
}

// --- dirty tracking -------------------------------------------------------
const snapshot = (graph = { nodes: nodes.value, edges: edges.value }) =>
  JSON.stringify({ name: name.value, settings: flowSettings.value, ...fromGraph(graph.nodes, graph.edges) })
const savedSnapshot = ref('')
const dirty = computed(() => loaded.value && !readonly.value && snapshot() !== savedSnapshot.value)
const unsaved = computed(() => stash.value
  ? auth.editor && !packageSnapshot.value && snapshot(stash.value) !== savedSnapshot.value
  : dirty.value)
watch(snapshot, () => {
  if (loaded.value && !readonly.value && !applyingHistory && !dragging && !batching) recordHistory()
}, { flush: 'post' })

function recordHistory() {
  history.record(toJsonString(FlowSchema, draft()))
}

function dragStop() {
  dragging = false
  if (!readonly.value) recordHistory()
}

async function restoreHistory(value: string | undefined) {
  if (!value || readonly.value) return
  applyingHistory = true
  const flow = fromJsonString(FlowSchema, value)
  applyAssistantDraft(flow)
  flowSettings.value = flow.settings ?? create(FlowSettingsSchema)
  await nextTick()
  applyingHistory = false
}

// --- loading & saving -----------------------------------------------------
onMounted(async () => {
  try {
    await store.loadNodeTypes()
    const { flow } = await flowClient.getFlow({ id: props.id })
    if (!flow) throw new Error('flow not found')
    packageName.value = flow.packageName
    archivedAt.value = flow.archivedAt
    packageSnapshot.value = flow.packageSnapshot
    folderId.value = flow.folderId
    if (flow.folderId) void loadFolderCatalogue().catch(() => { /* The folder trail is optional. */ })
    applySavedFlow(flow)
    loaded.value = true
    recordHistory()
    runInput.value = localStorage.getItem(inputKey()) ?? '{}'
    await openExecutionFromRoute()
  } catch (err) {
    loadError.value = errorMessage(err)
  }
  window.addEventListener('keydown', onKey)
  window.addEventListener('beforeunload', onUnload)
})

onUnmounted(() => {
  executionRequest?.abort()
  closeQuickAdd()
  window.removeEventListener('keydown', onKey)
  window.removeEventListener('beforeunload', onUnload)
  run.clear()
})

function confirmLeave() {
  return !unsaved.value || window.confirm('Discard unsaved changes?')
}

onBeforeRouteLeave(confirmLeave)
onBeforeRouteUpdate((to, from) => to.params.id === from.params.id || confirmLeave())

function onUnload(e: BeforeUnloadEvent) {
  if (unsaved.value) e.preventDefault()
}

function onKey(e: KeyboardEvent) {
  if (nodeMenu.value || canvasMenuPoint.value || quickAdd.value) return
  const inField = e.target instanceof Element && !!e.target.closest('input, textarea, select, [contenteditable], [role="dialog"], [role="menu"]')
  if (!(e.metaKey || e.ctrlKey)) {
    if (inField || readonly.value || e.altKey) return
    if (e.key === '/') {
      e.preventDefault()
      void palette.value?.focusSearch()
    } else if (e.key === 'Tab' && !e.shiftKey && loaded.value && isCanvasFocus(e.target)) {
      e.preventDefault()
      openQuickAddFromKeyboard()
    }
    return
  }
  if (e.key.toLowerCase() === 'b' && !inField && !readonly.value) {
    e.preventDefault()
    palette.value?.toggle()
  } else if (e.key === 's') {
    e.preventDefault()
    void save()
  } else if (e.key === 'Enter') {
    e.preventDefault()
    void executeFlow()
  } else if (e.key.toLowerCase() === 'k') {
    e.preventDefault()
    openCanvasSearch()
  } else if (!readonly.value && !(e.target instanceof Element && e.target.closest('input, textarea, [contenteditable]'))) {
    switch (e.key.toLowerCase()) {
      case 'z':
      case 'y':
        e.preventDefault()
        void restoreHistory(e.shiftKey || e.key.toLowerCase() === 'y' ? history.redo() : history.undo())
        break
      case 'c':
        if (window.getSelection()?.isCollapsed === false) break
        if (selectedId.value || nodes.value.some((node) => node.selected)) {
          e.preventDefault()
          void copySelection()
        }
        break
      case 'v':
        e.preventDefault()
        void pasteSelection()
        break
      case 'd':
        e.preventDefault()
        duplicateSelection()
        break
    }
  }
}

function draft() {
  return create(FlowSchema, {
    id: props.id,
    name: name.value,
    enabled: enabled.value,
    settings: flowSettings.value,
    ...fromGraph(nodes.value, edges.value),
  })
}

function openAssistant(entry: AssistantEntry) {
  const useExpression = entry.useExpression
  assistantEntry.value = {
    ...entry,
    useExpression: useExpression && ((expression) => {
      if (selectedId.value !== entry.nodeId || readonly.value) {
        notifyError('Could not insert the expression', { message: 'The expression field is no longer selected.' })
        return
      }
      useExpression(expression)
    }),
  }
  assistantOpen.value = true
}

provide(editorAssistant, openAssistant)

function applyAssistantDraft(result: Flow) {
  if (readonly.value || result.id !== props.id) return false
  clearConnectionActions()
  nodeMenu.value = undefined
  name.value = result.name
  ;({ nodes: nodes.value, edges: edges.value } = toGraph(result))
  if (!nodes.value.some((node) => node.id === selectedId.value)) selectedId.value = undefined
  void nextTick(() => fitView(FIT_VIEW_OPTIONS))
  return true
}

function selectedGraph(nodeId?: string) {
  if (nodeId) return copyGraph(draft(), new Set([nodeId]))
  const ids = new Set(nodes.value.filter((node) => node.selected).map((node) => node.id))
  if (!ids.size && selectedId.value) ids.add(selectedId.value)
  return copyGraph(draft(), ids)
}

async function copySelection(nodeId?: string) {
  if (readonly.value) return
  const graph = selectedGraph(nodeId)
  if (!graph.nodes.length) return
  try {
    await navigator.clipboard.writeText(toJsonString(FlowSchema, create(FlowSchema, graph)))
    toast.success('Nodes copied')
  } catch {
    notifyError('Could not copy nodes', { message: 'Check whether this browser allows clipboard access.' })
  }
}

function appendGraph(graph: Pick<Flow, 'nodes' | 'edges'>) {
  if (readonly.value || !graph.nodes.length) return
  if (graph.nodes.length > 200) throw new Error('Paste supports up to 200 nodes')
  const copy = toGraph(duplicateGraph(graph, nodes.value.map((node) => node.id)))
  nodes.value = [...nodes.value.map((node) => ({ ...node, selected: false })), ...copy.nodes.map((node) => ({ ...node, selected: true }))]
  edges.value = [...edges.value, ...copy.edges]
  selectedId.value = copy.nodes[0]?.id
}

async function pasteSelection() {
  let text: string
  try {
    text = await navigator.clipboard.readText()
  } catch {
    notifyError('Could not paste nodes', { message: 'Check whether this browser allows clipboard access.' })
    return
  }
  if (text.length > 2 * 1024 * 1024 || !text.trim()) {
    notifyError('Could not paste nodes', { message: 'Copy a Wormation node selection of up to 2 MiB and try again.' })
    return
  }
  try {
    appendGraph(fromJsonString(FlowSchema, text))
  } catch {
    notifyError('Could not paste nodes', { message: 'Copy a valid Wormation selection of up to 200 nodes and try again.' })
  }
}

function duplicateSelection(nodeId?: string) {
  appendGraph(selectedGraph(nodeId))
}

function tidy() {
  if (readonly.value) return
  const graph = draft()
  applyAssistantDraft({ ...graph, nodes: layoutGraph(graph) })
}

function openCanvasSearch() {
  canvasSearch.value = ''
  showSearch.value = true
}

type CanvasAction = { label: string; invoke: () => void }

function nodeCenter(node: Node<NodeData>) {
  const measured = getInternalNode(node.id)?.measured
  return {
    x: node.position.x + (measured?.width ?? 0) / 2,
    y: node.position.y + (measured?.height ?? 0) / 2,
  }
}

const canvasResults = computed(() => {
  const query = canvasSearch.value.toLowerCase()
  const actions: CanvasAction[] = [
    { label: minimap.value ? 'Hide minimap' : 'Show minimap', invoke: () => { minimap.value = !minimap.value } },
  ]
  if (!readonly.value) {
    actions.push(
      { label: 'Tidy up', invoke: tidy },
      { label: 'Copy selected nodes', invoke: () => void copySelection() },
      { label: 'Paste nodes', invoke: () => void pasteSelection() },
      { label: 'Duplicate selected nodes', invoke: duplicateSelection },
    )
    if (history.canUndo) actions.push({ label: 'Undo', invoke: () => void restoreHistory(history.undo()) })
    if (history.canRedo) actions.push({ label: 'Redo', invoke: () => void restoreHistory(history.redo()) })
  }
  const matches = nodes.value.map((node) => ({
    label: `${node.data?.name || typeOf(node.id)?.displayName || 'Node'} (${node.id})`,
    invoke: () => {
      selectedId.value = node.id
      const { x, y } = nodeCenter(node)
      void setCenter(x, y)
    },
  }))
  return [...actions, ...matches].filter(({ label }) => label.toLowerCase().includes(query)).slice(0, 40)
})

async function save() {
  if (readonly.value || saving.value || archivingFlow.value) return
  saving.value = true
  try {
    const savingSnapshot = snapshot()
    const { flow, warnings } = await flowClient.saveFlow({ flow: draft(), expectedDraftVersion: draftVersion.value })
    if (warnings.length) toast.warning(warnings[0] ?? 'Resolve the internal table mappings before publishing or running.')
    if (flow) updateVersionState(flow)
    savedSnapshot.value = savingSnapshot
    toast.success('Saved')
  } catch (err) {
    notifyError('Could not save the flow', {
      error: err, validationHint: 'Check the flow settings and the node configuration mentioned above.',
    })
  } finally {
    saving.value = false
  }
}

function updateVersionState(flow: Flow) {
  enabled.value = flow.enabled
  draftVersion.value = flow.draftVersion
  publishedVersion.value = flow.publishedVersion
}

function applySavedFlow(flow: Flow) {
  clearConnectionActions()
  nodeMenu.value = undefined
  updateVersionState(flow)
  name.value = flow.name
  flowSettings.value = flow.settings ?? create(FlowSettingsSchema)
  ;({ nodes: nodes.value, edges: edges.value } = toGraph(flow))
  selectedId.value = undefined
  savedSnapshot.value = snapshot()
}

function openVersions(mode: 'history' | 'publish') {
  versionMode.value = mode
  showVersions.value = true
}

async function setActive(active: boolean) {
  activating.value = true
  try {
    const { flow } = await versionClient.setFlowActive({
      flowId: props.id, enabled: active, expectedPublishedVersion: publishedVersion.value,
    })
    if (flow) {
      // Activation does not replace the editor's draft or its concurrency check.
      enabled.value = flow.enabled
      publishedVersion.value = flow.publishedVersion
    }
  } catch (error) {
    notifyError('Could not change flow activation', { error })
  } finally {
    activating.value = false
  }
}

// --- editing ----------------------------------------------------------------
/** Adds a node at `position` or beside the selection, and connects it to the selected node. */
function addNode(type: string, position?: XY) {
  if (readonly.value) return
  const from = position ? undefined : selected.value
  const fromPort = from && from.data
    ? outputPorts(typeOf(from.id), from.data.config, from.data.settings, from.data.runtimePorts)[0]
    : undefined
  const pos = position ?? (from ? freeSpot(from.position.x + 280, from.position.y) : canvasCenterInFlow())
  return insertNode(type, pos, from && fromPort ? { nodeId: from.id, port: fromPort, side: 'source' } : undefined)
}

function canvasCenterInFlow() {
  const rect = canvas.value?.getBoundingClientRect()
  return screenToFlowPosition(rect
    ? { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }
    : { x: window.innerWidth / 2, y: window.innerHeight / 2 })
}

/**
 * Single path for every way of adding a node: creates it, optionally connects it to `link`,
 * selects it, and records the whole change as one undoable edit.
 */
async function insertNode(type: string, position: XY, link?: QuickAddLink) {
  if (readonly.value) return
  const nodeType = store.typeMap.get(type)
  const config = defaultConfig(nodeType)
  const id = nextNodeId(type, nodes.value.map((n) => n.id))
  const connection = link ? quickAddConnection(nodeType, config, id, link) : undefined
  batching = true
  try {
    nodes.value = [...nodes.value, { id, type: NODE_COMPONENT, position, data: { type, config, disabled: false } }]
    selectedId.value = id
    if (connection) {
      // The edge waits a tick until Vue Flow knows the new node.
      await nextTick()
      connect(connection)
    }
    await nextTick()
  } finally {
    batching = false
  }
  recordHistory()
  rememberNodeType(type)
}

/** First position at (x, y), below or above it, that no node occupies. */
function freeSpot(x: number, y: number) {
  const taken = (ty: number) =>
    nodes.value.some((n) => Math.abs(n.position.x - x) < 200 && Math.abs(n.position.y - ty) < 90)
  for (let i = 0; i < 20; i++) {
    const ty = y + (i % 2 === 0 ? 1 : -1) * Math.ceil(i / 2) * 110
    if (!taken(ty)) return { x, y: ty }
  }
  return { x, y }
}

// --- palette drop and quick add -------------------------------------------
const dropPreview = ref<XY>()
let lastPointer: XY | undefined

function onDragOver(event: DragEvent) {
  if (readonly.value || !event.dataTransfer?.types.includes(DRAG_TYPE)) return
  event.preventDefault()
  event.dataTransfer.dropEffect = 'move'
  const rect = canvas.value?.getBoundingClientRect()
  if (rect) dropPreview.value = { x: event.clientX - rect.left, y: event.clientY - rect.top }
}

function onDragLeave(event: DragEvent) {
  if (!(event.relatedTarget instanceof Node && canvas.value?.contains(event.relatedTarget))) dropPreview.value = undefined
}

function onDrop(event: DragEvent) {
  dropPreview.value = undefined
  const type = event.dataTransfer?.getData(DRAG_TYPE)
  if (!type) return
  const position = screenToFlowPosition({ x: event.clientX, y: event.clientY })
  const isNote = type === 'core.note'
  void addNode(type, {
    x: position.x - (isNote ? 100 : 54),
    y: position.y - (isNote ? 32 : 44),
  })
}

type ConnectorQuickAdd = {
  /** Screen position of the popup. */
  anchor: XY
  link?: QuickAddLink
  need?: PortNeed
  /** `point`: place the node at the anchor; `beside`: right of the linked node. */
  placement: 'point' | 'beside'
  /** Pending connection line in screen coordinates while the popup is open. */
  line?: { from: XY; to: XY; side: QuickAddLink['side'] }
}
type EdgeQuickAdd = {
  placement: 'edge'
  need: 'both'
  edge: Edge<EdgeData>
  anchor: XY
  position: XY
  button: HTMLButtonElement
  inspection?: AbortController
}
const quickAdd = shallowRef<ConnectorQuickAdd | EdgeQuickAdd>()
const pendingPath = computed(() => {
  const state = quickAdd.value
  const line = state?.placement !== 'edge' ? state?.line : undefined
  if (!line) return ''
  const { from, to } = line
  const dir = line.side === 'source' ? 1 : -1
  const dx = Math.max(40, Math.abs(to.x - from.x) / 2) * dir
  return `M ${from.x} ${from.y} C ${from.x + dx} ${from.y}, ${to.x - dx} ${to.y}, ${to.x} ${to.y}`
})

// --- connection target highlight -----------------------------------------
const connection = useConnection<Node<NodeData>>()
/** Node whose body is under the pointer while a connection is dragged. */
const hoverNodeId = ref<string>()

function trackPointer(event: PointerEvent) {
  lastPointer = { x: event.clientX, y: event.clientY }
  if (!connection.value.inProgress) {
    hoverNodeId.value = undefined
    return
  }
  // Touch moves keep targeting the start handle, so hit-test by position.
  const hit = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>('.vue-flow__node')
  hoverNodeId.value = hit?.dataset.id
}

/** Connection to the first free compatible port of `nodeId`, for a drag started at `from`. */
function bodyConnection(from: QuickAddLink, nodeId: string): Connection | undefined {
  if (nodeId === from.nodeId) return undefined
  const node = nodes.value.find((n) => n.id === nodeId)
  if (!node?.data) return undefined
  const type = typeOf(nodeId)
  const candidates: Connection[] = from.side === 'source'
    ? inputPorts(type, node.data.config).map((p) => ({ source: from.nodeId, sourceHandle: from.port, target: nodeId, targetHandle: p }))
    : outputPorts(type, node.data.config, node.data.settings, node.data.runtimePorts)
      .map((p) => ({ source: nodeId, sourceHandle: p, target: from.nodeId, targetHandle: from.port }))
  return candidates.find((c) => validConnection(c))
}

const connectTarget = computed(() => {
  const c = connection.value
  if (!c.inProgress || readonly.value) return undefined
  if (c.toNode && c.toHandle) return { nodeId: c.toNode.id, valid: c.isValid !== false }
  const id = hoverNodeId.value
  if (!id) return undefined
  const from: QuickAddLink = { nodeId: c.fromHandle.nodeId, port: port(c.fromHandle.id), side: c.fromHandle.type }
  if (id === from.nodeId) return undefined
  return { nodeId: id, valid: !!bodyConnection(from, id) }
})

provide(quickAddKey, {
  enabled: computed(() => !readonly.value && loaded.value),
  connectedOutputs: computed(() => new Set(edges.value.map((e) => outputKey(e.source, port(e.sourceHandle))))),
  open: openQuickAddBeside,
  connectTarget,
})
watch(readonly, clearConnectionActions)
watch(() => nodes.value, (current) => {
  const state = quickAdd.value
  const link = state?.placement !== 'edge' ? state?.link : undefined
  if (link && !current.some((node) => node.id === link.nodeId)) closeQuickAdd()
})
watch(activeEdge, (edge) => {
  const state = quickAdd.value
  if (state?.placement === 'edge' && (!edge || !sameConnection(state.edge, edge))) closeQuickAdd()
})

function onConnectEnd({ event, connectionState }: { event: MouseEvent | TouchEvent; connectionState: FinalConnectionState }) {
  hoverNodeId.value = undefined
  const from = connectionState.fromHandle
  if (readonly.value || !from || connectionState.toHandle) return
  const point = 'changedTouches' in event ? event.changedTouches[0] : event
  if (!point) return
  const side = from.type
  const link: QuickAddLink = { nodeId: from.nodeId, port: port(from.id), side }
  const hit = document.elementFromPoint(point.clientX, point.clientY)
  // Released on a node's body: connect to its first free compatible port.
  const nodeId = hit?.closest<HTMLElement>('.vue-flow__node')?.dataset.id
  if (nodeId) {
    const c = bodyConnection(link, nodeId)
    if (c) connect(c)
    return
  }
  // Only a release over empty canvas opens the popup, not one over a control or the minimap.
  if (!hit?.closest('.vue-flow') || hit.closest('.vue-flow__handle, .vue-flow__controls, .vue-flow__minimap, .vue-flow__panel, .vue-flow__edge-toolbar')) return
  if (side === 'target' && !inputPortFree(edges.value, link.nodeId, link.port)) return
  const anchor = { x: point.clientX, y: point.clientY }
  closeQuickAdd()
  // The drop can also emit a pane click. The popup dismisses on a later outside press.
  quickAdd.value = {
    anchor,
    link,
    need: side === 'source' ? 'input' : 'output',
    placement: 'point',
    line: { from: flowToScreenPosition(connectionState.from), to: anchor, side },
  }
}

/** "+" stub next to an unconnected output. */
function openQuickAddBeside(nodeId: string, portId: string, anchor: HTMLElement) {
  if (readonly.value) return
  const rect = anchor.getBoundingClientRect()
  closeQuickAdd()
  quickAdd.value = {
    anchor: { x: rect.right, y: rect.top },
    link: { nodeId, port: portId, side: 'source' },
    need: 'input',
    placement: 'beside',
  }
}

/** Tab on the canvas: after the selected node, or unconnected at the pointer. */
function openQuickAddFromKeyboard() {
  const from = selected.value
  const fromPort = from?.data
    ? outputPorts(typeOf(from.id), from.data.config, from.data.settings, from.data.runtimePorts)[0]
    : undefined
  const rect = canvas.value?.getBoundingClientRect()
  const anchor = lastPointer ?? (rect
    ? { x: rect.left + rect.width / 2, y: rect.top + rect.height / 3 }
    : { x: window.innerWidth / 2, y: window.innerHeight / 3 })
  quickAdd.value = from && fromPort
    ? { anchor, link: { nodeId: from.id, port: fromPort, side: 'source' }, need: 'input', placement: 'beside' }
    : { anchor, placement: 'point' }
}

function pickQuickAdd(type: string) {
  const state = quickAdd.value
  if (!state || readonly.value) return
  if (state.placement === 'edge') {
    if (!state.inspection) void insertOnEdge(type, state)
    return
  }
  closeQuickAdd()
  const nodeType = store.typeMap.get(type)
  const linked = state.link && nodes.value.find((node) => node.id === state.link?.nodeId)
  let position: XY
  if (state.placement === 'beside' && linked) {
    position = freeSpot(linked.position.x + 280, linked.position.y)
  } else {
    position = placeAtPoint(nodeType, defaultConfig(nodeType), screenToFlowPosition(state.anchor), state.link?.side)
    if (overlaps(position, nodes.value)) position = freeSpot(position.x, position.y)
  }
  void insertNode(type, position, state.link)
}

/** Tab opens quick add only when the canvas itself has focus, so it does not hijack form navigation. */
function isCanvasFocus(target: EventTarget | null) {
  if (target === document.body || target === canvas.value) return true
  return target instanceof Element && target.matches('.vue-flow, .vue-flow__pane, .vue-flow__renderer')
}

function validConnection(c: Connection | Edge): boolean {
  const data = nodes.value.find((node) => node.id === c.target)?.data
  const target = store.typeMap.get(data?.type ?? '')
  return !!target && !target.trigger && inputPorts(target, data?.config).includes(port(c.targetHandle))
    && connectionAvailable(c, edges.value)
}

function connect(c: Connection) {
  if (readonly.value || !validConnection(c)) return
  edges.value = [...edges.value, graphEdge(c.source, c.sourceHandle, c.target, c.targetHandle)]
}

// --- connection actions ---------------------------------------------------
function closeQuickAdd(restoreFocus = false) {
  const state = quickAdd.value
  quickAdd.value = undefined
  if (state?.placement !== 'edge') return
  state.inspection?.abort()
  if (restoreFocus) {
    void nextTick(() => {
      if (state.button.isConnected) state.button.focus({ preventScroll: true })
    })
  }
}

function clearConnectionActions() {
  closeQuickAdd()
  selectedEdgeId.value = undefined
}

function selectEdge(id: string) {
  if (selectedEdgeId.value !== id) closeQuickAdd()
  selectedEdgeId.value = id
  selectedId.value = undefined
}

function onEdgeClick({ edge }: EdgeMouseEvent<Edge<EdgeData>>) {
  selectEdge(edge.id)
}

function onCanvasKey(event: KeyboardEvent) {
  if (readonly.value || quickAdd.value || event.altKey || event.ctrlKey || event.metaKey) return
  const target = event.target
  if (!(target instanceof SVGElement) || !target.matches('.vue-flow__edge')) return
  const id = target.dataset.id
  if (!id) return
  if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault()
    const edge = edges.value.find((candidate) => candidate.id === id)
    if (edge && !edge.selected) addSelectedEdges([edge])
    selectEdge(id)
  } else if (event.key === 'Tab' && !event.shiftKey && activeEdge.value?.id === id) {
    const insert = canvas.value?.querySelector<HTMLButtonElement>('.vue-flow__edge-toolbar [data-insert-node]')
    if (insert) {
      event.preventDefault()
      insert.focus({ preventScroll: true })
    }
  }
}

function openEdgeInsertion(edgeId: string, position: XY, button: HTMLButtonElement) {
  const edge = activeEdge.value
  if (edge?.id !== edgeId) return
  closeQuickAdd()
  const rect = button.getBoundingClientRect()
  quickAdd.value = {
    placement: 'edge', need: 'both', edge, position, button,
    anchor: { x: rect.right, y: rect.top },
  }
}

async function removeConnection(id: string) {
  if (activeEdge.value?.id !== id) return
  const { deletedEdges } = await deleteElements({ edges: [{ id }] })
  if (deletedEdges.length) {
    await nextTick()
    canvas.value?.focus({ preventScroll: true })
  }
}

async function insertOnEdge(type: string, state: EdgeQuickAdd) {
  const nodeType = store.typeMap.get(type)
  if (!nodeType) {
    closeQuickAdd(true)
    notifyError('Could not insert node', { message: 'This node type is no longer available.' })
    return
  }
  const config = defaultConfig(nodeType)
  let runtimePorts: string[] | undefined
  if (hasRuntimePorts(nodeType)) {
    const inspection = new AbortController()
    state = { ...state, inspection }
    quickAdd.value = state
    try {
      const { outputs } = await flowClient.inspectNodePorts({ type, configJson: JSON.stringify(config) }, { signal: inspection.signal })
      runtimePorts = outputs
    } catch (error) {
      if (quickAdd.value === state) {
        closeQuickAdd(true)
        notifyError('Could not load ports for the new node', { error })
      }
      return
    }
  }
  const edge = activeEdge.value
  if (quickAdd.value !== state || !edge || !sameConnection(edge, state.edge)) return

  const ports = insertionPorts(nodeType, config, runtimePorts)
  const source = nodes.value.find((node) => node.id === state.edge.source)?.data
  const target = nodes.value.find((node) => node.id === state.edge.target)?.data
  const sourceType = typeOf(state.edge.source)
  const id = nextNodeId(type, nodes.value.map((node) => node.id))
  const nextEdges = ports && source && sourceType && splitEdge(
    edges.value, state.edge, id, ports,
    outputPorts(sourceType, source.config, source.settings, source.runtimePorts),
    typeOf(state.edge.target),
    target?.config,
  )
  if (!nextEdges) {
    closeQuickAdd(true)
    notifyError('Could not insert node', { message: 'The connection or the node’s default ports are no longer available.' })
    return
  }
  closeQuickAdd()
  selectedEdgeId.value = undefined
  let position = placeAtPoint(nodeType, config, state.position, undefined, runtimePorts)
  if (overlaps(position, nodes.value)) position = freeSpot(position.x, position.y)
  // Both refs change in the same tick; the snapshot watcher records one edit.
  nodes.value = [
    ...nodes.value.map((node) => node.selected ? { ...node, selected: false } : node),
    { id, type: NODE_COMPONENT, position, data: { type, config, runtimePorts, disabled: false }, selected: true },
  ]
  edges.value = nextEdges.map((edge) => edge.selected ? { ...edge, selected: false } : edge)
  selectedId.value = id
  rememberNodeType(type)
}

function updateConfig(config: Config) {
  const id = selectedId.value
  if (!id || readonly.value) return
  const type = typeOf(id)
  if (hasRuntimePorts(type)) {
    nodes.value = nodes.value.map((node) => node.id === id && node.data
      ? { ...node, data: { ...node.data, config } } : node)
    return
  }
  // Drop edges whose configured port disappeared (e.g. a Switch rule or Merge input).
  const ports = outputPorts(type, config, selected.value?.data?.settings)
  const inputs = type ? inputPorts(type, config) : undefined
  nodes.value = nodes.value.map((n) => (n.id === id && n.data
    ? { ...n, data: { ...n.data, config, pinData: pinsOnPorts(n.data.pinData, ports) } } : n))
  edges.value = edges.value.filter((e) => (e.source !== id || ports.includes(port(e.sourceHandle)))
    && (e.target !== id || !inputs || inputs.includes(port(e.targetHandle))))
}

function updateNodeSettings(settings: NodeSettings) {
  const node = selected.value
  const data = node?.data
  if (!node || !data || readonly.value) return
  const ports = outputPorts(typeOf(node.id), data.config, settings, data.runtimePorts)
  nodes.value = nodes.value.map((n) => n.id === node.id
    ? { ...n, data: { ...data, settings, pinData: pinsOnPorts(data.pinData, ports) } } : n)
  edges.value = edges.value.filter((edge) => edge.source !== node.id || ports.includes(port(edge.sourceHandle)))
}

function pinsOnPorts(pinData: string | undefined, ports: string[]) {
  if (!pinData) return pinData
  const entries = Object.entries(parseConfig(pinData)).filter(([port]) => ports.includes(port))
  return entries.length ? JSON.stringify(Object.fromEntries(entries)) : ''
}

function openCanvasContextMenu(event: MouseEvent) {
  if (!canAddStickyNote.value) return
  event.preventDefault()
  nodeMenu.value = undefined
  clearConnectionActions()
  canvasMenuPoint.value = { x: event.clientX, y: event.clientY }
}

function addStickyNote() {
  const point = canvasMenuPoint.value
  if (point && canAddStickyNote.value) void addNode('core.note', screenToFlowPosition(point))
}

function openNodeContextMenu({ event, node }: NodeMouseEvent<Node<NodeData>>) {
  event.preventDefault()
  event.stopPropagation()
  nodeMenu.value = event instanceof MouseEvent
    ? { id: node.id, point: { x: event.clientX, y: event.clientY } }
    : { id: node.id }
}

function setNodeMenuOpen(id: string, open: boolean) {
  if (open) nodeMenu.value = { id }
  else if (nodeMenu.value?.id === id) nodeMenu.value = undefined
}

function canToggleNode(data: NodeData | undefined) {
  return !!data && (data.disabled || !!bypassPort(store.typeMap.get(data.type), data.config, data.runtimePorts))
}

function toggleNodeDisabled(id: string) {
  if (readonly.value) return
  nodes.value = nodes.value.map((node) => node.id === id && node.data && canToggleNode(node.data)
    ? { ...node, data: { ...node.data, disabled: !node.data.disabled } } : node)
}

function openNodeDetails(id: string) {
  const node = nodes.value.find((node) => node.id === id)
  if (!node) return
  addSelectedNodes([node])
  selectedId.value = id
}

const beforeDelete: OnBeforeDelete<Node<NodeData>, Edge<EdgeData>> = async ({ nodes: removed }) =>
  !readonly.value && preservesTrigger(triggerIds.value, removed.map((node) => node.id))

function onNodesDeleted(removed: Node<NodeData>[]) {
  if (removed.some((node) => node.id === selectedId.value)) selectedId.value = undefined
  const remaining = new Set(breakpoints.value)
  let changed = false
  for (const node of removed) changed = remaining.delete(node.id) || changed
  if (changed) breakpoints.value = remaining
}

async function deleteNode(id: string, focusCanvas = false) {
  const { deletedNodes } = await deleteElements({ nodes: [{ id }] })
  if (focusCanvas && deletedNodes.length) {
    await nextTick()
    canvas.value?.focus({ preventScroll: true })
  }
}

// --- execution --------------------------------------------------------------
const runBusy = computed(() => starting.value || run.active
  || (!!debugRun.value && debugRun.value.id === run.runId && !run.state && !run.watchError))
const runInput = ref('{}')
const inputKey = () => `rustmation.input.${props.id}`
const inputError = computed(() => {
  try {
    JSON.parse(runInput.value || '{}')
    return ''
  } catch (err) {
    return err instanceof Error ? err.message : String(err)
  }
})

const debugRunVisible = computed(() => !!debugRun.value && debugRun.value.id === run.runId)
const debugAvailable = computed(() => auth.operator && (!stash.value || !!run.runId))
const historyTrace = computed(() => !!stash.value && !debugRunVisible.value)
const traceNodesOnCanvas = computed(() => new Set(nodes.value.map((node) => node.id)))
watch(() => run.runId, () => { traceJump.value = undefined })
const logs = computed(() => {
  const current = debugRun.value
  return current && current.id === run.state?.run?.id ? debugEntries(run.nodes, current.names) : []
})
const inspectableLogs = computed(() => new Set(
  nodes.value.filter((node) => node.data?.type === LOG_NODE_TYPE).map((node) => node.id),
))
const debugEmptyMessage = computed(() => {
  if (!debugRunVisible.value) {
    return inspectableLogs.value.size
      ? 'Execute the flow to see entries from its Log nodes.'
      : 'Add a Log node, then execute the flow to see its item count here.'
  }
  if (run.watchError) return 'Live updates stopped before any Log entries arrived.'
  if (!run.state || run.active) return 'Waiting for a Log node to finish…'
  return 'No Log nodes produced entries in this run.'
})

function closeDebug() {
  showDebug.value = false
  traceJump.value = undefined
  document.getElementById(`${debugPanelId}-toggle`)?.focus()
}

function centerCanvasOnNode(node: Node<NodeData>) {
  if (!canvas.value) return
  // The node editor changes the canvas width before Vue Flow's resize observer runs.
  const { clientWidth, clientHeight } = canvas.value
  const { x, y } = nodeCenter(node)
  const { zoom } = getViewport()
  void setViewport({ x: clientWidth / 2 - x * zoom, y: clientHeight / 2 - y * zoom, zoom })
}

function focusTraceNode(nodeId: string) {
  const node = nodes.value.find((candidate) => candidate.id === nodeId)
  if (node) centerCanvasOnNode(node)
}

async function showTraceEvidence(nodeId: string) {
  traceJump.value = { nodeId, key: (traceJump.value?.key ?? 0) + 1 }
  showDebug.value = true
  await nextTick()
  focusTraceNode(nodeId)
}

async function inspectOutput(nodeId: string) {
  const node = nodes.value.find((candidate) => candidate.id === nodeId)
  if (!node) return
  clearConnectionActions()
  openNodeDetails(node.id)
  await nextTick()
  nodePanel.value?.openOutput()
  await nextTick()
  centerCanvasOnNode(node)
}

async function showFailedNode(node: Node<NodeData> | undefined) {
  if (!node) return
  clearConnectionActions()
  openNodeDetails(node.id)
  await nextTick()
  centerCanvasOnNode(node)
  nodePanel.value?.focusError()
}

const incomingByNode = computed(() => {
  const incoming = new Map<string, Edge<EdgeData>[]>()
  for (const edge of edges.value) {
    const list = incoming.get(edge.target) ?? []
    list.push(edge)
    incoming.set(edge.target, list)
  }
  return incoming
})

const upstreamIds = computed(() => {
  const upstream = new Set<string>()
  const pending = selectedId.value ? [selectedId.value] : []
  while (pending.length) {
    const nodeId = pending.pop()
    if (!nodeId) continue
    for (const edge of incomingByNode.value.get(nodeId) ?? []) {
      if (upstream.has(edge.source) || edge.source === selectedId.value) continue
      upstream.add(edge.source)
      pending.push(edge.source)
    }
  }
  return upstream
})
const upstreamNodes = computed<{ value: string; label: string }[]>((previous) => {
  const options = nodes.value.filter((node) => upstreamIds.value.has(node.id)).map((node) => ({
    value: node.id, label: node.data?.name || store.typeMap.get(node.data?.type ?? '')?.displayName || node.id,
  }))
  if (previous?.length === options.length
    && options.every((option, i) => option.value === previous[i]?.value && option.label === previous[i]?.label)) {
    return previous
  }
  return options
})
const inputTriggers = computed(() => {
  const triggers = upstreamNodes.value.filter(({ value }) => packageName.value
    ? memberTestTriggers.value.some((trigger) => trigger.value === value)
    : typeOf(value)?.trigger)
  return triggers.map(({ value, label }) => ({ value, label: label === value ? label : `${label} (${value})` }))
})
const inputTriggerId = computed(() => {
  const previous = inputTrigger.value ?? runStatus.value?.triggerNodeId
  if (inputTriggers.value.some(({ value }) => value === previous)) return previous
  return inputTriggers.value.length === 1 ? inputTriggers.value[0]?.value : undefined
})
const inputSources = computed(() => (incomingByNode.value.get(selectedId.value ?? '') ?? []).map((edge) => ({
  id: edge.id,
  label: `${nodes.value.find((node) => node.id === edge.source)?.data?.name || edge.source} · ${port(edge.sourceHandle)} → ${port(edge.targetHandle)}`,
})))

function inputWiring(id: string) {
  return JSON.stringify((incomingByNode.value.get(id) ?? []).map((edge) => [
    edge.source, port(edge.sourceHandle), port(edge.targetHandle),
  ]))
}

const recordedNode = computed(() => {
  const source = recorded.value
  const node = source && nodes.value.find((candidate) => candidate.id === source.nodeId)
  return node?.data?.type === source?.type ? node : undefined
})
const recordedWiringMatches = computed(() => !!recordedNode.value
  && inputWiring(recordedNode.value.id) === recorded.value?.wiring)
const selectedRecorded = computed(() => !stash.value && recordedNode.value?.id === selectedId.value
  ? recorded.value : undefined)
const canSelectExecution = computed(() => auth.editor && auth.operator && !packageName.value && !packageSnapshot.value)
const canAttachRecorded = computed(() => !!stash.value && canSelectExecution.value
  && !!runStatus.value?.finishedAt && !runStatus.value.dataDiscarded
  && !!selected.value?.data && selected.value.data.type !== 'core.note')
const canReplayRecorded = computed(() => !!recorded.value?.hasOutput && recordedWiringMatches.value)
const usingExecution = computed(() => recorded.value?.selection === 'execution')

function useRecordedData() {
  const status = runStatus.value
  const node = selected.value
  if (!canAttachRecorded.value || !status || !node?.data) return
  const state = run.nodes.get(node.id)
  attachRecorded({
    selection: 'node',
    runId: status.id,
    nodeId: node.id,
    type: node.data.type,
    label: node.data.name || typeOf(node.id)?.displayName || node.id,
    timestamp: status.createdAt,
    trigger: status.triggerNodeId || status.trigger,
    wiring: inputWiring(node.id),
    hasInput: (incomingByNode.value.get(node.id) ?? []).some((edge) => (edgeItems(run.nodes, edge) ?? 0) > 0),
    hasOutput: state?.status === 'succeeded' || (!!node.data.disabled && totalItems(state) > 0),
  })
}

function attachRecorded(source: RecordedData) {
  const draftNode = (stash.value?.nodes ?? nodes.value).find((candidate) => candidate.id === source.nodeId)
  if (draftNode?.data?.type !== source.type) {
    notifyError('Could not use recorded data', { message: 'The recorded node was removed or replaced in the current draft.' })
    return
  }
  recorded.value = source
  backToEditor()
  if (source.selection === 'execution') {
    // Keep the current node open when a live run is paused or still executing.
    if (!runBusy.value) selectedId.value = undefined
    return
  }
  openNodeDetails(source.nodeId)
  void nextTick(() => {
    if (selectedId.value !== source.nodeId || recorded.value !== source) return
    nodePanel.value?.openRecordedData()
    centerCanvasOnNode(draftNode)
  })
}

function toggleBreakpoint(nodeId: string) {
  if (readonly.value || packageName.value || !auth.operator) return
  const next = new Set(breakpoints.value)
  if (!next.delete(nodeId)) {
    if (next.size >= 50) {
      notifyError('Could not add breakpoint', { message: 'A debug run can have up to 50 breakpoints.' })
      return
    }
    next.add(nodeId)
  }
  breakpoints.value = next
}

const memberTestTriggers = computed(() => nodes.value.flatMap((node) =>
  node.data?.type === 'trigger.subflow' && !node.data.disabled
    ? [{ value: node.id, label: node.data.name ? `${node.data.name} (${node.id})` : node.id }]
    : [],
))
const canTestMember = computed(() => !!packageName.value && loaded.value && !readonly.value
  && !dirty.value && !saving.value && !runBusy.value && !!memberTestTriggers.value.length)

function openMemberTest(triggerNodeId = selectedId.value) {
  if (!canTestMember.value) return
  memberTestTrigger.value = memberTestTriggers.value.find(({ value }) => value === triggerNodeId)?.value
  showMemberTest.value = true
}

function canTest(id: string) {
  const source = !stash.value && recorded.value?.nodeId === id ? recorded.value : undefined
  if (source && !typeOf(id)?.trigger) {
    return source.hasInput && recordedWiringMatches.value
      && !recordedNode.value?.data?.disabled && !recordedNode.value?.data?.pinData
  }
  if (typeOf(id)?.trigger) {
    return !packageName.value || (canTestMember.value && memberTestTriggers.value.some(({ value }) => value === id))
  }
  if (packageName.value && (partialRun.value?.id !== run.runId || partialRun.value?.nodeId !== id)) return false
  const status = runStatus.value
  return !!run.runId && !!status?.finishedAt && !status.dataDiscarded
    && (selectedId.value !== id || !inputTriggerId.value || inputTriggerId.value === status.triggerNodeId)
    && (incomingByNode.value.get(id) ?? []).some((edge) => (edgeItems(run.nodes, edge) ?? 0) > 0)
}

async function nodeAction(nodeId: string, action: 'input' | 'test') {
  const changed = selectedId.value !== nodeId
  if (changed) {
    openNodeDetails(nodeId)
    await nextTick()
  }
  if (action === 'input') nodePanel.value?.openInput()
  if (readonly.value || runBusy.value) return
  if (action === 'test' && !canTest(nodeId)) return
  if (packageName.value) {
    if (action === 'input' && inputTriggers.value.length) {
      memberInputLoad.value = { draft: draft(), nodeId, ...memberSamples.value }
    } else if (action === 'test') {
      if (typeOf(nodeId)?.trigger) openMemberTest(nodeId)
      else await testMemberNode(nodeId)
    }
    return
  }
  if (action === 'input' && !inputTriggerId.value) return
  await execute(nodeId, action)
}

function followNodeRun(runId: string, definition: Flow, nodeId: string, action: 'input' | 'test') {
  debugRun.value = { id: runId, names: debugLogNames(definition.nodes, action === 'test' ? nodeId : undefined) }
  partialRun.value = { id: runId, nodeId, action }
  void run.watch(runId)
}

function onMemberInputLoaded(runId: string, trigger: string, items: string, environment: string) {
  const load = memberInputLoad.value
  if (!load) return
  memberSamples.value = { items, environment }
  inputTrigger.value = trigger
  followNodeRun(runId, load.draft, load.nodeId, 'input')
}

async function testMemberNode(nodeId: string) {
  const triggerNode = runStatus.value?.triggerNodeId
  if (!triggerNode || !run.runId) return
  starting.value = true
  try {
    const definition = draft()
    const { runId } = await packageClient.testPackageMemberNode({
      target: { packageName: packageName.value, flowId: props.id, triggerNode },
      draft: definition,
      nodeId,
      input: { case: 'reuseRunId', value: run.runId },
    })
    followNodeRun(runId, definition, nodeId, 'test')
  } catch (err) {
    notifyError('Could not test this node', { error: err })
  } finally {
    starting.value = false
  }
}

async function replayRecorded() {
  const source = recorded.value
  if (!source || !canReplayRecorded.value || runBusy.value || readonly.value) return
  const accepted = await confirm({
    title: 'Run flow with recorded output?',
    message: `Reuse ${source.label} and its upstream checkpoints. Other reachable nodes, including sibling branches, can perform external actions.`,
    confirmLabel: 'Run with recorded output',
  })
  if (accepted && recorded.value === source && canReplayRecorded.value) {
    await execute(undefined, undefined, source)
  }
}

function executeFlow() {
  return usingExecution.value ? replayRecorded() : execute()
}

async function execute(
  targetNodeId?: string,
  action?: 'input' | 'test',
  replay?: RecordedData,
) {
  if (packageName.value) {
    if (!targetNodeId) openMemberTest()
    return
  }
  const reuse = action === 'test' && !typeOf(targetNodeId)?.trigger
  const source = replay ?? (reuse && recorded.value?.nodeId === targetNodeId ? recorded.value : undefined)
  if (!auth.operator || stash.value || (readonly.value && (targetNodeId || reuse)) || runBusy.value) return
  if (inputError.value && !reuse && !source) {
    runAfterInputEdit.value = () => execute(targetNodeId, action)
    showInput.value = true
    return
  }
  starting.value = true
  try {
    localStorage.setItem(inputKey(), runInput.value)
    const selectedTrigger = typeOf(selectedId.value)?.trigger ? selectedId.value : undefined
    const definition = draft()
    const names = debugLogNames(definition.nodes, reuse ? targetNodeId : undefined)
    const { runId } = await runClient.startRun({
      flowId: props.id,
      inputJson: reuse || source ? undefined : runInput.value,
      draft: auth.editor ? definition : undefined,
      triggerNodeId: source ? undefined : action === 'input' ? inputTriggerId.value : reuse ? runStatus.value?.triggerNodeId
        : typeOf(targetNodeId)?.trigger ? targetNodeId : selectedTrigger,
      targetNodeId: source ? undefined : targetNodeId,
      reuseRunId: reuse && !source ? run.runId : undefined,
      stopBeforeTarget: action === 'input',
      historicalSource: source ? {
        runId: source.runId,
        nodeId: source.nodeId,
        mode: replay ? HistoricalRunMode.REUSE_OUTPUT : HistoricalRunMode.TEST_NODE,
      } : undefined,
      breakpointNodeIds: auth.editor && (!action || (action === 'test' && honorBreakpoints.value))
        ? markedNodeIds.value : [],
    })
    debugRun.value = { id: runId, names }
    partialRun.value = targetNodeId && action ? { id: runId, nodeId: targetNodeId, action } : undefined
    void run.watch(runId)
  } catch (err) {
    notifyError('Could not start the flow', { error: err })
  } finally {
    starting.value = false
  }
}

function executeWithEditedInput() {
  const start = runAfterInputEdit.value ?? executeFlow
  runAfterInputEdit.value = undefined
  showInput.value = false
  void start()
}

function updateNodePresentation(patch: Partial<Pick<NodeData, 'name' | 'pinData'>>) {
  if (readonly.value || !selectedId.value) return
  nodes.value = nodes.value.map((node) => node.id === selectedId.value && node.data
    ? { ...node, data: { ...node.data, ...patch } } : node)
}

function pinOutput(port: string, items: unknown[]) {
  const pins = { ...parseConfig(selected.value?.data?.pinData || ''), [port]: items }
  const pinData = JSON.stringify(pins)
  if (new TextEncoder().encode(pinData).length > 1024 * 1024) {
    notifyError('Could not pin output', { message: 'Pinned output exceeds 1 MiB per node.' })
    return
  }
  updateNodePresentation({ pinData })
}

async function stop() {
  try {
    await run.cancel()
  } catch (err) {
    notifyError('Could not stop the flow', { error: err })
  }
}

async function openRun(runId: string, mode: 'inspect' | 'test' | 'debug' = 'inspect', focusNodeId?: string) {
  if (!auth.operator) return
  if (mode === 'debug' && !canSelectExecution.value) {
    notifyError('Could not debug the execution', { message: 'Debugging recorded executions requires edit access to a standalone flow.' })
    return
  }
  executionRequest?.abort()
  const request = new AbortController()
  executionRequest = request
  showExecutions.value = false
  try {
    const res = await runClient.getRun({ runId }, { signal: request.signal })
    if (request.signal.aborted || !res.definition || res.definition.id !== props.id) return
    if (mode === 'debug') {
      const state = res.state
      const status = state?.run
      if (!state || !status?.finishedAt || status.dataDiscarded) {
        notifyError('Could not debug the execution', { message: 'Choose a finished execution with retained trigger data.' })
        return
      }
      const trigger = res.definition.nodes.find((node) => status.triggerNodeId
        ? node.id === status.triggerNodeId : store.typeMap.get(node.type)?.trigger)
      if (!trigger || !state.nodes.some((node) => node.nodeId === trigger.id && node.status === 'succeeded')) {
        notifyError('Could not debug the execution', { message: 'This execution has no completed trigger output to replay.' })
        return
      }
      attachRecorded({
        selection: 'execution',
        runId,
        nodeId: trigger.id,
        type: trigger.type,
        label: trigger.name || store.typeMap.get(trigger.type)?.displayName || trigger.id,
        timestamp: status.createdAt,
        trigger: status.trigger,
        wiring: '[]',
        hasInput: false,
        hasOutput: true,
      })
      return
    }
    clearConnectionActions()
    nodeMenu.value = undefined
    if (!stash.value) stash.value = { nodes: nodes.value, edges: edges.value }
    ;({ nodes: nodes.value, edges: edges.value } = toGraph(res.definition))
    selectedId.value = undefined
    debugRun.value = mode === 'test' ? { id: runId, names: debugLogNames(res.definition.nodes) } : undefined
    if (mode !== 'test') showDebug.value = false
    if (res.state?.run && ['queued', 'running', 'waiting'].includes(res.state.run.status)) void run.watch(runId)
    else run.show(runId, res.state)
    if (focusNodeId) openNodeDetails(focusNodeId)
    setTimeout(() => {
      if (run.runId === runId && !selectedId.value) void fitView(FIT_VIEW_OPTIONS)
    }, 50)
  } catch (err) {
    if (!request.signal.aborted) {
      notifyError(mode === 'debug' ? 'Could not select execution for debugging' : 'Could not open execution', { error: err })
    }
  } finally {
    if (executionRequest === request) executionRequest = undefined
  }
}

function backToEditor() {
  if (!stash.value) return
  executionRequest?.abort()
  nodeMenu.value = undefined
  ;({ nodes: nodes.value, edges: edges.value } = stash.value)
  stash.value = undefined
  selectedId.value = undefined
  debugRun.value = undefined
  run.clear()
}

function onRunDeleted(id: string) {
  if (recorded.value?.runId === id) {
    recorded.value = undefined
    toast.info('The recorded execution was deleted.')
  }
  if (run.runId !== id) return
  if (readonly.value) backToEditor()
  else run.clear()
}

const runStatus = computed(() => run.state?.run)
const paused = computed(() => runStatus.value?.breakpoint)
const pausedNodeName = computed(() => {
  const node = nodes.value.find((node) => node.id === paused.value?.nodeId)
  return node?.data?.name || typeOf(node?.id)?.displayName || paused.value?.nodeId
})
watch(() => paused.value?.id, async (id) => {
  const nodeId = paused.value?.nodeId
  if (!id || !nodeId) return
  openNodeDetails(nodeId)
  await nextTick()
  if (paused.value?.id === id && selectedId.value === nodeId) nodePanel.value?.openInput()
})

async function continueRun() {
  const pause = paused.value
  const runId = run.runId
  if (!runId || !pause || continuing.value) return
  continuing.value = true
  try {
    await runClient.continueRun({ runId, pauseId: pause.id })
  } catch (error) {
    notifyError('Could not continue the execution', { error })
  } finally {
    continuing.value = false
  }
}
const runFailure = computed(() => {
  if (runStatus.value?.status !== 'failed') return undefined
  const failure = failedNode(run.state)
  const node = failure && nodes.value.find((candidate) => candidate.id === failure.nodeId && candidate.data)
  const name = node?.data?.name?.trim() || (node && (typeOf(node.id)?.displayName || node.id))
  return {
    title: name ? `Execution failed at ${name}` : 'Execution failed',
    message: node && failure?.error.trim() ? failure.error : runStatus.value.error,
    details: [
      { label: 'Run ID', value: runStatus.value.id },
      { label: 'Failed node', value: name || failure?.nodeId || '' },
    ].filter(({ value }) => value),
    node,
  }
})
watch(() => runStatus.value?.finishedAt, (finished) => {
  const test = partialRun.value
  if (!finished || test?.action !== 'test' || test.id !== run.runId || test.nodeId !== selectedId.value) return
  if (runStatus.value?.status === 'failed') nodePanel.value?.focusError()
  else nodePanel.value?.openOutput()
}, { flush: 'post' })
async function openExecutionFromRoute() {
  if (!loaded.value || route.params.id !== props.id) return
  const { debugExecution, run: id } = route.query
  if (typeof debugExecution === 'string') {
    await openRun(debugExecution, 'debug')
    if (route.params.id === props.id && route.query.debugExecution === debugExecution) {
      const query = { ...route.query }
      delete query.debugExecution
      await router.replace({ query })
    }
    return
  }
  if (typeof id === 'string' && id !== run.runId) void openRun(id)
  else executionRequest?.abort()
}
watch([() => route.query.run, () => route.query.debugExecution], openExecutionFromRoute)
</script>

<template>
  <div
    v-if="loadError"
    class="space-y-3 p-8"
  >
    <Alert variant="destructive">
      <TriangleAlert />
      <AlertDescription>{{ loadError }}</AlertDescription>
    </Alert>
    <FlowBreadcrumbs
      :id="id"
      name="Flow unavailable"
    />
  </div>
  <div
    v-else
    class="workspace"
    :class="{ 'with-panel': selected, readonly }"
  >
    <FlowBreadcrumbs
      :id="id"
      :name="name.trim() || (loaded ? 'Untitled flow' : 'Flow editor')"
      :folder-id="folderId"
      :folders="folders"
      class="col-span-full border-b"
    />
    <div class="col-span-full h-11 min-w-0 overflow-x-auto border-b [scrollbar-width:thin]">
      <div class="flex h-full w-max min-w-full items-center gap-2 whitespace-nowrap px-3 md:px-5">
        <Input
          v-model="name"
          class="h-8 w-64 font-semibold"
          :disabled="readonly"
          aria-label="Flow name"
        />
        <label
          v-if="!packageName"
          :title="publishedVersion ? `Triggers use version ${publishedVersion}` : 'Publish a version before activating'"
          class="flex items-center gap-1.5 text-sm"
        >
          <Switch
            :model-value="enabled"
            :disabled="readonly || activating || publishedVersion === 0n"
            @update:model-value="setActive"
          /> Active
        </label>
        <span
          v-if="!packageName && loaded && draftVersion !== publishedVersion"
          class="text-xs text-muted-foreground"
        >
          Unpublished changes
        </span>
        <RouterLink
          v-if="packageName"
          :to="packageSnapshot ? { name: 'library', query: { search: packageName } } : { name: 'package-draft', params: { name: packageName } }"
          class="text-xs text-primary-text hover:underline"
        >{{ packageSnapshot ? 'Package snapshot' : 'Package draft' }}: {{ packageName }}</RouterLink>
        <Button
          v-if="packageSnapshot && auth.editor && typeof route.query.draftMember === 'string'"
          as-child
          size="sm"
          variant="outline"
        >
          <RouterLink :to="{ name: 'flow', params: { id: route.query.draftMember } }">
            Back to draft member
          </RouterLink>
        </Button>
        <Button
          v-if="packageName && !readonly"
          as-child
          variant="outline"
          size="sm"
        >
          <RouterLink :to="{ name: 'package-draft', params: { name: packageName }, query: { test: id } }">
            <ArrowLeft /> Back to package draft
          </RouterLink>
        </Button>
        <span class="flex-1" />
        <template v-if="runStatus">
          <StatusBadge :status="runStatus.status" />
          <span
            v-if="runStatus.flowVersion"
            class="text-xs text-muted-foreground"
          >Version {{ runStatus.flowVersion }}</span>
          <RouterLink
            v-if="runStatus.parentRunId && runStatus.parentFlowId"
            :to="{ name: 'flow', params: { id: runStatus.parentFlowId }, query: { run: runStatus.parentRunId } }"
            class="text-xs text-primary-text hover:underline"
          >Called by {{ runStatus.parentNodeId }}</RouterLink>
        </template>
        <Button
          v-if="!stash"
          title="Version history"
          aria-label="Version history"
          variant="ghost"
          size="icon-sm"
          :disabled="!loaded || saving"
          @click="openVersions('history')"
        >
          <FileClock />
        </Button>
        <Button
          v-if="auth.operator && run.active"
          variant="destructive"
          size="sm"
          @click="stop"
        >
          <Square /> Stop
        </Button>
        <Button
          v-if="auth.editor"
          title="Flow assistant"
          variant="ghost"
          size="icon-sm"
          aria-label="Flow assistant"
          @click="openAssistant({ purpose: readonly ? AssistantPurpose.EXPLAIN : AssistantPurpose.EDIT, nodeId: selectedId })"
        >
          <Sparkles />
        </Button>
        <Button
          title="Search canvas (Ctrl/⌘+K)"
          aria-label="Search canvas"
          size="icon-sm"
          variant="ghost"
          @click="openCanvasSearch"
        >
          <Search />
        </Button>
        <Button
          v-if="auth.operator"
          title="Executions"
          variant="ghost"
          size="icon-sm"
          aria-label="Executions"
          @click="showExecutions = true"
        >
          <History />
        </Button>
        <template v-if="!readonly">
          <Button
            title="Flow settings"
            variant="ghost"
            size="icon-sm"
            aria-label="Flow settings"
            :disabled="!loaded"
            @click="openSettings"
          >
            <Settings />
          </Button>
          <Button
            v-if="!packageName && !usingExecution"
            title="Run input"
            variant="ghost"
            size="icon-sm"
            aria-label="Run input"
            @click="runAfterInputEdit = undefined; showInput = true"
          >
            <FileJson />
          </Button>
          <Button
            v-if="!packageName"
            :title="usingExecution ? 'Execute with recorded trigger data (Ctrl/⌘+Enter)' : 'Execute the draft (Ctrl/⌘+Enter)'"
            size="sm"
            :disabled="!loaded || runBusy || (usingExecution && !canReplayRecorded)"
            @click="executeFlow"
          >
            <Play /> Execute
          </Button>
          <Button
            v-if="packageName"
            :title="dirty ? 'Save the draft before testing' : 'Test the saved flow from a Sub-flow trigger'"
            :disabled="!canTestMember"
            size="sm"
            @click="openMemberTest()"
          >
            <Play /> Test flow
          </Button>
          <span
            v-if="packageName && dirty"
            class="text-xs text-muted-foreground"
          >Save the draft to test this flow.</span>
          <Button
            title="Ctrl/⌘+S"
            variant="secondary"
            size="sm"
            :disabled="!loaded || saving"
            @click="save"
          >
            <Save /> {{ dirty ? 'Save draft*' : 'Save draft' }}
          </Button>
          <Button
            v-if="!packageName"
            variant="secondary"
            size="sm"
            :disabled="!loaded || saving || dirty || draftVersion === publishedVersion"
            @click="openVersions('publish')"
          >
            Publish
          </Button>
        </template>
        <Button
          v-if="auth.operator && !auth.editor && !stash && !packageName && !archivedAt"
          size="sm"
          :disabled="!loaded || runBusy"
          @click="execute()"
        >
          <Play /> Execute saved flow
        </Button>
      </div>
    </div>

    <div class="col-span-full min-w-0">
      <Alert
        v-if="archivedAt && !stash"
        class="mx-3 my-2 w-auto md:mx-5"
      >
        <Archive />
        <AlertDescription>
          This flow is archived. Restore it from the
          <RouterLink
            :to="{ name: 'flow-archive' }"
            class="underline"
          >flow archive</RouterLink>
          to edit it or start a new run.
        </AlertDescription>
      </Alert>
      <Alert
        v-if="stash"
        class="mx-3 my-2 w-auto md:mx-5"
      >
        <Info />
        <AlertDescription class="flex flex-row flex-wrap items-center gap-x-2 gap-y-1">
          Viewing a past execution (read-only).
          <Button
            variant="link"
            size="sm"
            class="h-auto p-0"
            @click="backToEditor"
          >
            Back to editor
          </Button>
          <Button
            v-if="canSelectExecution && runStatus?.finishedAt"
            variant="link"
            size="sm"
            class="h-auto p-0"
            :disabled="runStatus.dataDiscarded"
            :title="runStatus.dataDiscarded ? 'This execution discarded its trigger data' : undefined"
            @click="openRun(runStatus.id, 'debug')"
          >
            Debug this execution
          </Button>
        </AlertDescription>
      </Alert>
      <Alert
        v-if="!stash && recorded"
        class="mx-3 my-2 w-auto md:mx-5"
      >
        <History />
        <AlertDescription class="flex flex-row flex-wrap items-center gap-x-3 gap-y-1">
          <span>
            Recorded data: <strong>{{ recorded.label }}</strong> · {{ formatTime(recorded.timestamp) }} · {{ recorded.trigger }}
          </span>
          <span v-if="!recordedNode">This node is missing or has changed type in the draft.</span>
          <span v-else-if="!recordedWiringMatches">Input wiring changed. Inspect the original execution or use Load input.</span>
          <span v-else-if="!recorded.hasOutput">The source node has no completed output to reuse.</span>
          <span v-else-if="usingExecution">Execute will use this run’s recorded trigger output.</span>
          <Button
            variant="link"
            size="sm"
            class="h-auto p-0"
            :disabled="runBusy"
            @click="openRun(recorded.runId, 'inspect', recorded.nodeId)"
          >
            View source execution
          </Button>
          <Button
            v-if="!usingExecution"
            variant="secondary"
            size="sm"
            :disabled="runBusy || !canReplayRecorded"
            @click="replayRecorded"
          >
            Run flow with recorded output
          </Button>
          <Button
            variant="ghost"
            size="sm"
            @click="recorded = undefined"
          >
            Clear recorded data
          </Button>
        </AlertDescription>
      </Alert>
      <div
        v-if="!readonly && auth.operator && markedNodeIds.length"
        class="mx-3 my-2 flex flex-wrap items-center gap-2 text-xs text-muted-foreground md:mx-5"
      >
        <Switch
          id="honor-node-breakpoints"
          v-model="honorBreakpoints"
        />
        <label for="honor-node-breakpoints">Also use breakpoints when testing one node</label>
        <span>Execute honors breakpoints. Runs with breakpoints execute sequentially.</span>
      </div>
      <Alert
        v-if="paused"
        class="mx-3 my-2 w-auto md:mx-5"
      >
        <Bug />
        <AlertDescription
          class="flex flex-row flex-wrap items-center gap-x-3 gap-y-1"
          role="status"
        >
          <strong>Paused before {{ pausedNodeName }}</strong>
          <span>Expires {{ formatTime(paused.expiresAt) }}. Continue uses the run's original snapshot.</span>
          <Button
            v-if="!stash && run.runId"
            variant="link"
            size="sm"
            class="h-auto p-0"
            @click="openRun(run.runId, 'test', paused.nodeId)"
          >
            Inspect snapshot
          </Button>
          <Button
            v-if="auth.operator"
            size="sm"
            :disabled="continuing"
            @click="continueRun"
          >
            <Play /> Continue
          </Button>
          <Button
            v-if="auth.operator"
            variant="outline"
            size="sm"
            @click="stop"
          >
            <Square /> Cancel
          </Button>
        </AlertDescription>
      </Alert>
      <Alert
        v-if="run.watchError"
        class="mx-3 my-2 w-auto wrap-anywhere md:mx-5"
      >
        <TriangleAlert />
        <AlertDescription>Live updates stopped: {{ run.watchError }}</AlertDescription>
      </Alert>
      <span
        class="sr-only"
        role="alert"
      >{{ runFailure ? 'Execution failed.' : '' }}</span>
      <ExecutionError
        v-if="runFailure"
        :key="run.runId"
        :title="runFailure.title"
        :message="runFailure.message"
        :details="runFailure.details"
        class="mx-3 my-2 md:mx-5"
      >
        <template
          v-if="runFailure.node"
          #actions
        >
          <Button
            variant="link"
            size="sm"
            class="h-auto p-0"
            @click="showFailedNode(runFailure.node)"
          >
            Show node
          </Button>
        </template>
      </ExecutionError>
    </div>

    <NodePalette
      v-if="!readonly"
      ref="palette"
      :types="store.nodeTypes"
      :has-trigger="triggerIds.length > 0"
      @add="addNode"
    />

    <section class="canvas">
      <div
        ref="canvas"
        class="flow"
        :style="{
          '--flow-edge-arrow': `url(#${arrowId}-main)`,
          '--flow-routed-arrow': `url(#${arrowId}-routed)`,
          '--flow-error-arrow': `url(#${arrowId}-error)`,
        }"
        role="region"
        aria-label="Flow canvas"
        tabindex="-1"
        @dragover="onDragOver"
        @dragleave="onDragLeave"
        @drop="onDrop"
        @pointermove="trackPointer"
        @pointerleave="lastPointer = undefined"
        @keydown="onCanvasKey"
      >
        <div
          v-if="dropPreview"
          class="drop-preview"
          :style="{ left: `${dropPreview.x}px`, top: `${dropPreview.y}px` }"
          aria-hidden="true"
        />
        <svg
          aria-hidden="true"
          class="pointer-events-none absolute size-0"
        >
          <defs>
            <marker
              v-for="(color, variant) in arrowColors"
              :id="`${arrowId}-${variant}`"
              :key="variant"
              viewBox="0 0 14 12"
              refX="13"
              refY="6"
              markerWidth="14"
              markerHeight="12"
              markerUnits="userSpaceOnUse"
              orient="auto"
            >
              <path
                d="M1 1.5H7.5L13 6 7.5 10.5H1L3.75 6Z"
                :fill="color"
              />
              <path
                d="M7 3.75 9.75 6 7 8.25"
                fill="none"
                stroke="var(--background)"
                stroke-width="1.4"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
            </marker>
          </defs>
        </svg>
        <!-- @vue-generic {Node<NodeData>, Edge<EdgeData>} -->
        <VueFlow
          v-model:nodes="nodes"
          v-model:edges="edges"
          :nodes-draggable="!readonly"
          :nodes-connectable="!readonly"
          elements-selectable
          nodes-focusable
          edges-focusable
          :delete-key-code="readonly || nodeMenu || canvasMenuPoint || quickAdd ? null : DELETE_KEYS"
          :on-before-delete="beforeDelete"
          :is-valid-connection="readonly ? null : validConnection"
          :connection-line-type="ConnectionLineType.SmoothStep"
          :min-zoom="0.2"
          fit-view
          :fit-view-options="FIT_VIEW_OPTIONS"
          pan-on-drag
          pan-on-scroll
          :pan-on-scroll-mode="PanOnScrollMode.Free"
          :zoom-on-scroll="false"
          zoom-on-pinch
          :zoom-activation-key-code="ZOOM_KEYS"
          prevent-scrolling
          @connect="connect"
          @connect-end="onConnectEnd"
          @viewport-change-start="closeQuickAdd(); canvasMenuPoint = undefined"
          @edge-click="onEdgeClick"
          @node-click="({ node }) => { clearConnectionActions(); selectedId = node.id }"
          @node-context-menu="openNodeContextMenu"
          @nodes-delete="onNodesDeleted"
          @node-drag-start="dragging = true"
          @node-drag-stop="dragStop"
          @pane-click="selectedId = undefined; selectedEdgeId = undefined"
          @pane-context-menu="openCanvasContextMenu"
        >
          <template #edge-smoothstep="edge">
            <FlowEdge
              v-bind="edge"
              :show-actions="activeEdge?.id === edge.id"
              :animate-routing="run.active || (debugRunVisible && !stash)"
              @insert="(position, button) => openEdgeInsertion(edge.id, position, button)"
              @remove="removeConnection(edge.id)"
            />
          </template>
          <template #node-wormation="node">
            <FlowNode
              v-bind="node"
              :breakpoint="!readonly && breakpoints.has(node.id)"
              :paused="paused?.nodeId === node.id"
            >
              <template #actions>
                <NodeActions
                  :open="nodeMenu?.id === node.id"
                  :point="nodeMenu?.id === node.id ? nodeMenu.point : undefined"
                  :readonly="readonly"
                  :runnable="!!node.data && node.data.type !== 'core.note'"
                  :run-busy="runBusy"
                  :can-test="canTest(node.id)"
                  :test-package-flow="!!packageName && node.data?.type === 'trigger.subflow'"
                  :can-load-input="!typeOf(node.id)?.trigger && !!incomingByNode.get(node.id)?.length"
                  :protect-from-delete="protectedTriggerId === node.id"
                  :can-toggle-disabled="canToggleNode(node.data)"
                  :node-disabled="!!node.data?.disabled"
                  :can-break="auth.operator && !packageName && node.data?.type !== 'core.note'"
                  :breakpoint="breakpoints.has(node.id)"
                  @update:open="setNodeMenuOpen(node.id, $event)"
                  @details="openNodeDetails(node.id)"
                  @run="nodeAction(node.id, $event)"
                  @copy="copySelection(node.id)"
                  @duplicate="duplicateSelection(node.id)"
                  @toggle-disabled="toggleNodeDisabled(node.id)"
                  @toggle-breakpoint="toggleBreakpoint(node.id)"
                  @delete="deleteNode(node.id, true)"
                />
              </template>
            </FlowNode>
          </template>
          <Background />
          <Controls :fit-view-options="FIT_VIEW_OPTIONS" />
          <MiniMap
            v-if="minimap"
            pannable
          />
        </VueFlow>
        <ContextMenuRoot
          :open="!!canvasMenuPoint"
          :modal="false"
          @update:open="!$event && (canvasMenuPoint = undefined)"
        >
          <ContextMenuPortal>
            <ContextMenuContent
              :reference="canvasMenuReference"
              :collision-padding="8"
              aria-label="Canvas actions"
              class="z-50 min-w-40 rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md"
            >
              <ContextMenuItem
                class="flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-accent"
                @select="addStickyNote"
              >
                <StickyNote class="size-4" /> Add sticky note
              </ContextMenuItem>
            </ContextMenuContent>
          </ContextMenuPortal>
        </ContextMenuRoot>
      </div>
    </section>
    <VersionDialog
      v-model:open="showVersions"
      :flow-id="id"
      :draft-version="draftVersion"
      :published-version="publishedVersion"
      :mode="versionMode"
      :can-restore="auth.editor && !dirty"
      @restored="applySavedFlow"
      @published="updateVersionState"
    />

    <NodeSidePanel
      v-if="selected?.data"
      :key="selected.id"
      ref="nodePanel"
      :node-id="selected.id"
      :node-type="store.typeMap.get(selected.data.type)"
      :config="selected.data.config"
      :max-width="maxNodePanelWidth"
      :settings="selected.data.settings"
      :runtime-ports="selected.data.runtimePorts"
      :readonly="readonly || paused?.nodeId === selected.id"
      :protect-from-delete="protectedTriggerId === selected.id"
      :run-id="run.runId"
      :run-data-discarded="runStatus?.dataDiscarded"
      :node-state="run.nodes.get(selected.id)"
      :run-error="runFailure?.node?.id === selected.id || (partialRun?.id === run.runId && partialRun?.nodeId === selected.id && partialRun.action === 'test') ? runFailure?.message : undefined"
      :name="selected.data.name"
      :pinned="!!selected.data.pinData"
      :busy="runBusy"
      :can-test="canTest(selected.id)"
      :test-package-flow="!!packageName && selected.data.type === 'trigger.subflow'"
      :input-sources="inputSources"
      :input-triggers="inputTriggers"
      :input-trigger="inputTriggerId"
      :upstream-nodes="upstreamNodes"
      :run-finished="!!runStatus?.finishedAt"
      :input-run="partialRun?.id === run.runId && partialRun?.nodeId === selected.id && partialRun.action === 'input'"
      :input-error="runFailure?.message"
      :can-attach-recorded="canAttachRecorded"
      :recorded-run-id="selectedRecorded?.runId"
      :recorded-wiring-matches="recordedWiringMatches"
      :paused="paused?.nodeId === selected.id"
      @update:config="updateConfig"
      @update:settings="updateNodeSettings"
      @update:name="updateNodePresentation({ name: $event })"
      @run="nodeAction(selected.id, $event)"
      @update:input-trigger="inputTrigger = $event"
      @pin="pinOutput"
      @unpin="updateNodePresentation({ pinData: '' })"
      @attach-recorded="useRecordedData"
      @delete="deleteNode(selected.id)"
      @close="selectedId = undefined"
    >
      <template #parameters>
        <TriggerPanel
          v-if="selectedTriggerPanel"
          :key="selected.id"
          :flow-id="id"
          :node-id="selected.id"
          :kind="selectedTriggerPanel"
          :node-type="selected.data.type"
          :saved-snapshot="savedSnapshot"
          :active="enabled"
          :published-version="publishedVersion"
          :build-draft="draft"
          @run="openRun($event, 'test')"
          @preset="updateConfig({ ...selected.data.config, expression: $event })"
        />
      </template>
    </NodeSidePanel>

    <div
      v-if="debugAvailable"
      class="col-span-full min-w-0"
    >
      <div class="flex items-center border-t px-3 py-1 md:px-5">
        <Button
          :id="`${debugPanelId}-toggle`"
          variant="ghost"
          size="xs"
          :aria-expanded="showDebug"
          :aria-controls="showDebug ? debugPanelId : undefined"
          @click="showDebug = !showDebug"
        >
          <Bug /> {{ historyTrace ? 'Trace' : 'Debug' }}
        </Button>
      </div>
      <DebugPanel
        v-if="showDebug"
        :id="debugPanelId"
        :key="`${historyTrace ? 'history' : 'editor'}:${traceJump?.key ?? 0}`"
        :entries="logs"
        :inspectable="inspectableLogs"
        :empty-message="debugEmptyMessage"
        :initial-tab="historyTrace || traceJump ? 'trace' : 'logs'"
        @inspect="inspectOutput"
        @close="closeDebug"
      >
        <template #trace>
          <RunTracePanel
            :run-id="run.runId"
            :active="run.active"
            :on-canvas="traceNodesOnCanvas"
            :focus-node-id="traceJump?.nodeId"
            :can-explain="auth.editor"
            @focus="focusTraceNode"
            @inspect="inspectOutput"
            @explain="openAssistant({
              purpose: AssistantPurpose.EXPLAIN,
              nodeId: $event,
              prompt: 'Explain where this execution spent its time, focusing on this trace node.',
            })"
          />
        </template>
      </DebugPanel>
    </div>

    <AssistantPanel
      v-if="assistantEntry"
      v-model:open="assistantOpen"
      :draft="draft"
      :apply-draft="applyAssistantDraft"
      :entry="assistantEntry"
      :readonly="readonly"
      :run-id="run.runId"
      @trace="showTraceEvidence"
    />

    <svg
      v-if="pendingPath"
      class="pending-line"
      aria-hidden="true"
    >
      <path :d="pendingPath" />
    </svg>
    <QuickAddPopup
      :types="store.nodeTypes"
      :anchor="quickAdd?.anchor"
      :need="quickAdd?.need"
      :busy="quickAdd?.placement === 'edge' && !!quickAdd.inspection"
      @pick="pickQuickAdd"
      @close="closeQuickAdd"
    />

    <ExecutionsDrawer
      v-model:visible="showExecutions"
      :flow-id="id"
      :current-run-id="run.runId"
      :recorded-run-id="recorded?.runId"
      :can-debug="canSelectExecution"
      @open="openRun"
      @debug="openRun($event, 'debug')"
      @deleted="onRunDeleted"
    />

    <Dialog v-model:open="showSearch">
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Search canvas</DialogTitle>
          <DialogDescription>Jump to a node or run an editor action.</DialogDescription>
        </DialogHeader>
        <Input
          v-model="canvasSearch"
          aria-label="Find a node or action"
          placeholder="Find a node or action"
          @keydown.enter.prevent="canvasResults[0] && (showSearch = false, canvasResults[0].invoke())"
        />
        <div class="grid max-h-80 gap-1 overflow-auto">
          <Button
            v-for="result in canvasResults"
            :key="result.label"
            variant="ghost"
            class="justify-start"
            @click="showSearch = false; result.invoke()"
          >
            {{ result.label }}
          </Button>
          <p
            v-if="!canvasResults.length"
            class="p-2 text-sm text-muted-foreground"
          >
            No matches.
          </p>
        </div>
      </DialogContent>
    </Dialog>

    <Dialog v-model:open="showSettings">
      <DialogContent class="max-h-[90vh] overflow-auto">
        <DialogHeader>
          <DialogTitle>Flow settings</DialogTitle>
          <DialogDescription>Organize the flow and configure execution settings.</DialogDescription>
        </DialogHeader>
        <div class="space-y-2">
          <template v-if="!packageName">
            <label
              for="flow-folder"
              class="text-sm font-medium"
            >Folder</label>
            <FolderPicker
              id="flow-folder"
              v-model="pendingFolder"
              :folders="folders"
              :disabled="loadingFolders || applyingSettings"
            />
            <p class="text-xs text-muted-foreground">
              Folder changes apply immediately. Tags are saved with the draft.
            </p>
          </template>
          <div class="text-sm font-medium">
            Tags
          </div>
          <TagPicker
            v-model="pendingSettings.tags"
            :suggestions="knownTags"
            :disabled="applyingSettings"
          />
        </div>
        <div class="space-y-2">
          <label
            for="flow-data-policy"
            class="text-sm font-medium"
          >Triggered runs</label>
          <SimpleSelect
            id="flow-data-policy"
            :model-value="String(pendingSettings.dataPolicy)"
            :options="policyOptions"
            @update:model-value="selectPolicy"
          />
          <p class="text-sm text-muted-foreground">
            {{ policyDetail }}
          </p>
        </div>
        <div class="space-y-2">
          <label
            for="flow-timeout"
            class="text-sm font-medium"
          >Run timeout (ms)</label>
          <Input
            id="flow-timeout"
            type="number"
            min="0"
            max="86400000"
            placeholder="No limit"
            :model-value="pendingSettings.timeoutMs || ''"
            @update:model-value="pendingSettings.timeoutMs = Number($event)"
          />
        </div>
        <div class="space-y-2">
          <label
            for="flow-concurrency"
            class="text-sm font-medium"
          >Concurrent runs</label>
          <Input
            id="flow-concurrency"
            type="number"
            min="0"
            max="10000"
            placeholder="No limit"
            :model-value="pendingSettings.maxConcurrentRuns || ''"
            @update:model-value="pendingSettings.maxConcurrentRuns = Number($event)"
          />
          <p class="text-sm text-muted-foreground">
            Runs above the limit wait in the queue.
          </p>
        </div>
        <div class="space-y-2">
          <div class="flex items-center justify-between gap-3">
            <label
              for="flow-parallel-nodes"
              class="text-sm font-medium"
            >Run independent nodes in parallel</label>
            <Switch
              id="flow-parallel-nodes"
              v-model="pendingSettings.parallelNodes"
              aria-describedby="flow-parallel-nodes-description"
            />
          </div>
          <p
            id="flow-parallel-nodes-description"
            class="text-sm text-muted-foreground"
          >
            Eligible runs can overlap up to two independent nodes when the worker has capacity.
          </p>
        </div>
        <div
          v-if="!packageName"
          class="space-y-2"
        >
          <label
            for="flow-environment"
            class="text-sm font-medium"
          >Environment</label>
          <EnvironmentSelect
            id="flow-environment"
            v-model="pendingSettings.environment"
            empty-is-default
          />
          <p class="text-sm text-muted-foreground">
            Selects the variables available as $vars when a run starts.
          </p>
        </div>
        <div
          v-if="!packageName || pendingSettings.errorFlowId"
          class="space-y-2"
        >
          <label
            for="flow-error-target"
            class="text-sm font-medium"
          >Error flow</label>
          <SimpleSelect
            id="flow-error-target"
            :model-value="pendingSettings.errorFlowId || 'none'"
            :options="errorFlowOptions"
            @update:model-value="pendingSettings.errorFlowId = $event === 'none' ? '' : ($event ?? '')"
          />
        </div>
        <Alert>
          <Info />
          <AlertDescription>Runs started from the editor keep their node data for inspection.</AlertDescription>
        </Alert>
        <DialogFooter>
          <Button
            v-if="!readonly && !packageName"
            type="button"
            variant="link"
            class="underline sm:mr-auto"
            :disabled="applyingSettings || saving || archivingFlow"
            @click="archiveFlow"
          >
            <Archive aria-hidden="true" />
            Archive flow
          </Button>
          <Button
            variant="ghost"
            :disabled="applyingSettings || archivingFlow"
            @click="showSettings = false"
          >
            Cancel
          </Button>
          <Button
            :disabled="applyingSettings || archivingFlow"
            @click="applySettings"
          >
            Apply settings
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    <PackageMemberTestDialog
      v-if="showMemberTest"
      :package-name="packageName"
      :flow-id="id"
      :triggers="memberTestTriggers"
      :preferred-trigger="memberTestTrigger"
      @close="showMemberTest = false"
    />
    <PackageMemberTestDialog
      v-if="memberInputLoad"
      :package-name="packageName"
      :flow-id="id"
      :triggers="inputTriggers"
      :preferred-trigger="inputTriggerId"
      :input-load="memberInputLoad"
      @input-loaded="onMemberInputLoaded"
      @close="memberInputLoad = undefined"
    />
    <Dialog v-model:open="showInput">
      <DialogContent class="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Run input</DialogTitle>
          <DialogDescription>JSON passed to the Start node. An array becomes one item per element.</DialogDescription>
        </DialogHeader>
        <JsonTextarea
          v-model="runInput"
          class="h-64"
          aria-label="Run input JSON"
          :aria-invalid="!!inputError"
        />
        <small
          v-if="inputError"
          class="text-destructive"
        >{{ inputError }}</small>
        <DialogFooter>
          <Button
            variant="ghost"
            @click="showInput = false"
          >
            Close
          </Button>
          <Button
            :disabled="!!inputError || runBusy"
            @click="executeWithEditedInput"
          >
            <Play /> Execute
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </div>
</template>

<style scoped>
.workspace {
  display: grid;
  grid-template-columns: auto 1fr;
  grid-template-rows: auto auto auto minmax(0, 1fr) auto;
  height: 100%;
  min-height: 0;
}
.workspace.with-panel {
  grid-template-columns: auto 1fr auto;
}
.workspace.readonly {
  grid-template-columns: 1fr;
}
.workspace.readonly.with-panel {
  grid-template-columns: 1fr auto;
}
.canvas {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
}
.flow {
  --flow-edge-color: color-mix(in srgb, var(--muted-foreground) 70%, var(--primary-text));
  --flow-routed-color: var(--success);
  --xy-background-color: var(--background);
  --xy-edge-stroke: var(--flow-edge-color);
  --xy-edge-stroke-width: 2.5px;
  --xy-connectionline-stroke: var(--primary-text);
  --xy-connectionline-stroke-width: var(--xy-edge-stroke-width);
  position: relative;
  flex: 1;
  min-height: 0;
}
.flow :deep(.vue-flow) {
  color-scheme: inherit;
  overscroll-behavior: contain;
}
.drop-preview {
  position: absolute;
  z-index: 5;
  width: 108px;
  height: 88px;
  border: 2px dashed var(--primary);
  border-radius: 12px;
  background: color-mix(in srgb, var(--primary) 8%, transparent);
  transform: translate(-50%, -50%);
  pointer-events: none;
}
.pending-line {
  position: fixed;
  inset: 0;
  z-index: 40;
  width: 100vw;
  height: 100vh;
  overflow: visible;
  pointer-events: none;
}
.pending-line path {
  fill: none;
  stroke: var(--primary);
  stroke-width: 2.5px;
  stroke-dasharray: 6 5;
  stroke-linecap: round;
}
.flow :deep(.vue-flow__edge) {
  --xy-edge-stroke-selected: var(--xy-edge-stroke);
}
.flow :deep(.vue-flow__edge.error-edge) {
  --xy-edge-stroke: var(--destructive);
  --flow-edge-arrow: var(--flow-error-arrow);
  --flow-routed-color: var(--destructive);
  --flow-routed-arrow: var(--flow-error-arrow);
}
.flow :deep(.vue-flow__edge.error-edge .vue-flow__edge-path) {
  stroke-dasharray: 4 5;
}
.flow :deep(.vue-flow__edge:is(:hover, .selected, :focus-visible) .vue-flow__edge-path) {
  --xy-edge-stroke-width: 3.5px;
}
.flow :deep(.vue-flow__edge-path) {
  marker-end: var(--flow-edge-arrow);
}
.flow :deep(.vue-flow__edge-path),
.flow :deep(.vue-flow__connection-path) {
  stroke-linecap: round;
  stroke-linejoin: round;
}
:deep(.vue-flow__edge-textbg) {
  fill: var(--card);
}
:deep(.vue-flow__edge-text) {
  font-size: 11px;
  fill: var(--muted-foreground);
}
</style>
