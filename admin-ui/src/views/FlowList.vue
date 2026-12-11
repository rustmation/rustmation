<script setup lang="ts">
import { create, fromJsonString, toJsonString } from '@bufbuild/protobuf'
import { Copy, Download, Plus, Trash2, Upload } from '@lucide/vue'
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { toast } from 'vue-sonner'

import { errorMessage, flowClient } from '@/api/client'
import N8nImportDialog from '@/components/N8nImportDialog.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableEmpty, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { useConfirm } from '@/composables/useConfirm'
import { formatTime } from '@/flow/runview'
import { type Flow, FlowSchema } from '@/gen/rustmation/v1/flow_pb'
import { useFlowStore } from '@/stores/flows'
import { useAuthStore } from '@/stores/auth'

const store = useFlowStore()
const auth = useAuthStore()
const router = useRouter()
const confirm = useConfirm()
const creating = ref(false)
const transferBusy = ref(false)
const importFile = ref<HTMLInputElement>()
const n8nImport = ref(false)
const search = ref('')
const folder = ref('all')
const folders = computed(() => {
  const names = new Set(store.flows.flatMap((flow) => flow.settings?.folder ? [flow.settings.folder] : []))
  return [{ value: 'all', label: 'All folders' }, ...[...names].sort().map((name) => ({ value: `folder:${name}`, label: name }))]
})
const shownFlows = computed(() => {
  const query = search.value.toLowerCase().trim()
  return store.flows.filter((flow) =>
    (folder.value === 'all' || folder.value === `folder:${flow.settings?.folder}`)
    && [flow.name, flow.settings?.folder, ...(flow.settings?.tags ?? [])]
      .some((value) => value?.toLowerCase().includes(query)),
  )
})

function fail(err: unknown) {
  toast.error('Request failed', { description: errorMessage(err) })
}

onMounted(() => store.load().catch(fail))

async function createFlow() {
  creating.value = true
  try {
    const { flow } = await flowClient.createFlow({ name: 'Untitled flow' })
    if (flow) await router.push(`/flows/${flow.id}`)
  } catch (err) {
    fail(err)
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
    await store.load()
  } catch (err) {
    fail(err)
  }
}

async function loadDefinition(id: string) {
  const { flow } = await flowClient.getFlow({ id })
  if (!flow) throw new Error('Flow not found')
  return flow
}

async function saveCopy(flow: Flow, name: string) {
  const { flow: saved } = await flowClient.saveFlow({
    flow: { name, enabled: false, settings: flow.settings, nodes: flow.nodes, edges: flow.edges },
  })
  if (saved) await router.push(`/flows/${saved.id}`)
}

async function duplicate(flow: Flow) {
  transferBusy.value = true
  try {
    await saveCopy(await loadDefinition(flow.id), `${flow.name} copy`)
  } catch (error) {
    fail(error)
  } finally {
    transferBusy.value = false
  }
}

async function exportFlow(id: string) {
  transferBusy.value = true
  try {
    const flow = await loadDefinition(id)
    const { name, nodes, edges, settings } = flow
    const portableSettings = settings && { ...settings, errorFlowId: '' }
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
    await saveCopy(flow, flow.name || 'Imported flow')
  } catch (error) {
    fail(error)
  } finally {
    transferBusy.value = false
  }
}
</script>

<template>
  <section class="p-5">
    <div class="mb-4 flex items-center justify-between">
      <h1 class="text-2xl font-semibold">
        Flows
      </h1>
      <div
        v-if="auth.editor"
        class="flex gap-2"
      >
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
          @click="n8nImport = true"
        >
          <Upload /> Import n8n
        </Button>
        <Button
          :disabled="creating"
          @click="createFlow"
        >
          <Plus /> New flow
        </Button>
      </div>
    </div>
    <N8nImportDialog
      v-model:open="n8nImport"
      @imported="router.push(`/flows/${$event}`)"
    />
    <div class="mb-4 flex flex-wrap gap-2">
      <Input
        v-model="search"
        class="max-w-xs"
        placeholder="Search flows and tags"
        aria-label="Search flows and tags"
      />
      <div class="w-48">
        <SimpleSelect
          :model-value="folder"
          :options="folders"
          aria-label="Filter by folder"
          @update:model-value="folder = $event ?? 'all'"
        />
      </div>
    </div>
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>Name</TableHead>
          <TableHead>Active</TableHead>
          <TableHead>Last run</TableHead>
          <TableHead>Updated</TableHead>
          <TableHead class="w-32" />
        </TableRow>
      </TableHeader>
      <TableBody>
        <TableRow
          v-for="flow in shownFlows"
          :key="flow.id"
          class="cursor-pointer"
          @click="router.push(`/flows/${flow.id}`)"
        >
          <TableCell>
            <RouterLink
              :to="`/flows/${flow.id}`"
              class="font-medium text-primary-text hover:underline"
              @click.stop
            >
              {{ flow.name }}
            </RouterLink>
            <div
              v-if="flow.settings?.folder || flow.settings?.tags.length"
              class="mt-1 flex flex-wrap items-center gap-1"
            >
              <span
                v-if="flow.settings.folder"
                class="text-xs text-muted-foreground"
              >{{ flow.settings.folder }}</span>
              <Badge
                v-for="tag in flow.settings.tags"
                :key="tag"
                variant="outline"
              >
                {{ tag }}
              </Badge>
            </div>
          </TableCell>
          <TableCell>
            <Badge :variant="flow.enabled ? 'default' : 'secondary'">
              {{ flow.enabled ? 'active' : 'inactive' }}
            </Badge>
          </TableCell>
          <TableCell>
            <span
              v-if="flow.lastRun"
              class="inline-flex items-center gap-2"
            >
              <StatusBadge :status="flow.lastRun.status" />
              <small class="text-muted-foreground">{{ formatTime(flow.lastRun.at) }}</small>
            </span>
            <span
              v-else
              class="text-muted-foreground"
            >never</span>
          </TableCell>
          <TableCell>{{ formatTime(flow.updatedAt) }}</TableCell>
          <TableCell class="whitespace-nowrap">
            <Button
              v-if="auth.editor"
              variant="ghost"
              size="icon-sm"
              title="Duplicate"
              aria-label="Duplicate flow"
              :disabled="transferBusy"
              @click.stop="duplicate(flow)"
            >
              <Copy />
            </Button>
            <Button
              variant="ghost"
              size="icon-sm"
              title="Export JSON"
              aria-label="Export flow JSON"
              :disabled="transferBusy"
              @click.stop="exportFlow(flow.id)"
            >
              <Download />
            </Button>
            <Button
              v-if="auth.editor"
              variant="ghost"
              size="icon-sm"
              class="text-destructive"
              title="Delete"
              aria-label="Delete flow"
              @click.stop="remove(flow)"
            >
              <Trash2 />
            </Button>
          </TableCell>
        </TableRow>
        <TableEmpty
          v-if="!store.loading && shownFlows.length === 0"
          :colspan="5"
        >
          {{ store.flows.length ? 'No flows match the current filters.' : 'No flows yet.' }}
        </TableEmpty>
      </TableBody>
    </Table>
  </section>
</template>
