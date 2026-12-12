<script setup lang="ts">
import { ArrowLeft } from '@lucide/vue'
import { onMounted, ref } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, flowClient } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import { Button } from '@/components/ui/button'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { useConfirm } from '@/composables/useConfirm'
import FlowIcon from '@/flow/FlowIcon.vue'
import { formatTime } from '@/flow/runview'
import { FlowPurgeOutcome, type ArchivedFlow, type PreviewFlowPurgeResponse } from '@/gen/wormation/v1/flow_pb'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const confirm = useConfirm()
const page = ref<PreviewFlowPurgeResponse>()
const cursors = ref([''])
const busy = ref(false)
const loadError = ref('')
const outcomes: Record<FlowPurgeOutcome, string> = {
  [FlowPurgeOutcome.UNSPECIFIED]: 'Could not purge the flow.',
  [FlowPurgeOutcome.PURGED]: 'Flow permanently deleted.',
  [FlowPurgeOutcome.ARCHIVE_CHANGED]: 'The flow was restored or its archive changed.',
  [FlowPurgeOutcome.HAS_DEPENDENCIES]: 'The flow has published dependencies.',
  [FlowPurgeOutcome.UNFINISHED_RUNS]: 'The flow has unfinished executions.',
}

async function load(path: string[]) {
  busy.value = true
  loadError.value = ''
  try {
    page.value = await flowClient.previewFlowPurge({ afterFlowId: path.at(-1) ?? '' })
    cursors.value = path
  } catch (error) {
    loadError.value = errorMessage(error)
  } finally {
    busy.value = false
  }
}

async function restore(flow: ArchivedFlow) {
  busy.value = true
  try {
    await flowClient.restoreArchivedFlow({ id: flow.id })
    toast.success('Flow restored as inactive.')
    await load([''])
  } catch (error) {
    notifyError('Could not restore the flow', { error })
  } finally {
    busy.value = false
  }
}

async function purge(flow: ArchivedFlow) {
  busy.value = true
  try {
    const accepted = await confirm({
      title: 'Permanently delete flow',
      message: `Delete “${flow.name}” and its saved versions and execution history? This cannot be undone.`
        + (page.value?.dynamicReferences ? ' Published dynamic references could still target this flow.' : ''),
      confirmLabel: 'Permanently delete',
      destructive: true,
    })
    if (!accepted) return
    const result = await flowClient.purgeArchivedFlows({
      selections: [{ id: flow.id, archiveId: flow.archiveId }],
    })
    const outcome = result.results[0]?.outcome ?? FlowPurgeOutcome.UNSPECIFIED
    if (outcome === FlowPurgeOutcome.PURGED) toast.success(outcomes[outcome])
    else notifyError('Could not purge the flow', { message: outcomes[outcome] })
    await load([''])
  } catch (error) {
    notifyError('Could not purge the flow', { error })
  } finally {
    busy.value = false
  }
}

onMounted(() => load(['']))
</script>

<template>
  <section class="space-y-4 p-5">
    <header class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold">
          Flow archive
        </h1>
        <p class="text-sm text-muted-foreground">
          Archived workflows keep their history and cannot start new runs.
        </p>
      </div>
      <Button
        variant="outline"
        as-child
      >
        <RouterLink :to="{ name: 'flows' }"><ArrowLeft /> Flows</RouterLink>
      </Button>
    </header>
    <p
      v-if="loadError"
      role="alert"
      class="text-sm text-destructive"
    >
      {{ loadError }}
    </p>
    <p
      v-if="page?.dynamicReferences"
      class="rounded-md border p-3 text-sm"
      role="status"
    >
      Published workflows contain {{ page.dynamicReferences }} dynamic references.
      The preview cannot determine whether they target an archived workflow.
    </p>
    <p
      v-if="busy && !page"
      class="text-sm text-muted-foreground"
    >
      Loading archive…
    </p>
    <p
      v-else-if="page && !page.flows.length"
      class="text-sm text-muted-foreground"
    >
      No archived flows.
    </p>
    <div
      v-else-if="page"
      class="rounded-md border"
    >
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>Flow</TableHead>
            <TableHead>Archived</TableHead>
            <TableHead>Cleanup preview</TableHead>
            <TableHead
              v-if="auth.editor"
              class="text-right"
            >
              Actions
            </TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          <TableRow
            v-for="flow in page.flows"
            :key="flow.id"
          >
            <TableCell>
              <RouterLink
                class="inline-flex items-center gap-1.5 font-medium hover:underline"
                :to="{ name: 'flow', params: { id: flow.id } }"
              >
                <FlowIcon />
                {{ flow.name }}
              </RouterLink>
            </TableCell>
            <TableCell>{{ formatTime(flow.archivedAt) }}</TableCell>
            <TableCell>
              <p v-if="flow.knownDependencies">
                {{ flow.knownDependencies }} published references
                <span
                  v-if="flow.dependencyExamples.length"
                  class="text-muted-foreground"
                >
                  ({{ flow.dependencyExamples.join(', ') }})
                </span>
              </p>
              <p v-if="flow.unfinishedRuns">
                Unfinished executions
              </p>
              <p
                v-if="!flow.knownDependencies && !flow.unfinishedRuns"
                class="text-muted-foreground"
              >
                No known blockers
              </p>
            </TableCell>
            <TableCell v-if="auth.editor">
              <div class="flex flex-wrap justify-end gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  :disabled="busy"
                  @click="restore(flow)"
                >
                  Restore
                </Button>
                <Button
                  v-if="auth.administrator"
                  size="sm"
                  variant="destructive"
                  :disabled="busy || flow.knownDependencies > 0 || flow.unfinishedRuns"
                  @click="purge(flow)"
                >
                  Purge
                </Button>
              </div>
            </TableCell>
          </TableRow>
        </TableBody>
      </Table>
    </div>
    <div
      v-if="page"
      class="flex items-center justify-end gap-2"
    >
      <Button
        size="sm"
        variant="outline"
        :disabled="busy || cursors.length < 2"
        @click="load(cursors.slice(0, -1))"
      >
        Previous
      </Button>
      <Button
        size="sm"
        variant="outline"
        :disabled="busy || !page.nextAfterFlowId"
        @click="load([...cursors, page.nextAfterFlowId])"
      >
        Next
      </Button>
      <Button
        size="sm"
        variant="outline"
        :disabled="busy"
        @click="load([''])"
      >
        Refresh
      </Button>
    </div>
  </section>
</template>
