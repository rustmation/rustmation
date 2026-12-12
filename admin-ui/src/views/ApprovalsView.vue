<script setup lang="ts">
import { ChevronLeft, ChevronRight, RefreshCw } from '@lucide/vue'
import { computed, ref, shallowRef, watch } from 'vue'
import { useRoute } from 'vue-router'
import { toast } from 'vue-sonner'

import { errorMessage, runClient } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { useConfirm } from '@/composables/useConfirm'
import { formatTime } from '@/flow/runview'
import { ApprovalDecision, ApprovalStatus, type ListApprovalsResponse, type RunApproval } from '@/gen/wormation/v1/run_pb'
import { useAuthStore } from '@/stores/auth'

type Inbox = { kind: 'loading' }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; page: ListApprovalsResponse }

const route = useRoute()
const auth = useAuthStore()
const confirm = useConfirm()
const inbox = shallowRef<Inbox>({ kind: 'loading' })
const busy = ref('')
const offset = ref(0)
const revision = ref(0)
const runId = computed(() => typeof route.query.run === 'string' ? route.query.run : '')
const tenantId = computed(() => auth.user?.tenantId)

const labels: Record<ApprovalStatus, string> = {
  [ApprovalStatus.UNSPECIFIED]: 'Unknown',
  [ApprovalStatus.PENDING]: 'Awaiting your decision',
  [ApprovalStatus.APPROVED]: 'Approved',
  [ApprovalStatus.REJECTED]: 'Rejected',
  [ApprovalStatus.TIMEOUT]: 'Timed out',
  [ApprovalStatus.CLOSED]: 'Run closed',
}

watch([runId, tenantId], () => { offset.value = 0 })
watch([runId, tenantId, offset, revision], async ([run, , pageOffset], _, onCleanup) => {
  const controller = new AbortController()
  onCleanup(() => controller.abort())
  inbox.value = { kind: 'loading' }
  try {
    const page = await runClient.listApprovals({ runId: run, offset: pageOffset }, { signal: controller.signal })
    if (!controller.signal.aborted) inbox.value = { kind: 'ready', page }
  } catch (error) {
    if (!controller.signal.aborted) inbox.value = { kind: 'error', message: errorMessage(error) }
  }
}, { immediate: true })

async function decide(row: RunApproval, decision: ApprovalDecision.APPROVE | ApprovalDecision.REJECT) {
  if (busy.value) return
  const tenant = tenantId.value
  const approval = decision === ApprovalDecision.APPROVE
  const label = approval ? 'Approve' : 'Reject'
  busy.value = row.id
  try {
    if (!await confirm({
      title: `${label} ${row.flowName}?`,
      message: approval ? 'The workflow will continue on its approved branch.' : 'The workflow will continue on its rejected branch.',
      confirmLabel: label,
      destructive: !approval,
    }) || tenantId.value !== tenant) return
    await runClient.decideApproval({ approvalId: row.id, decision })
    toast.success(approval ? 'Approval recorded' : 'Rejection recorded')
    offset.value = 0
    revision.value++
  } catch (error) {
    notifyError('Could not record the approval decision', { error })
    revision.value++
  } finally {
    busy.value = ''
  }
}
</script>

<template>
  <main class="mx-auto w-full max-w-4xl space-y-5 px-4 py-6 sm:px-8">
    <header class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold">
          Approvals
        </h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Review workflow requests assigned to you.
        </p>
      </div>
      <Button
        variant="outline"
        :disabled="inbox.kind === 'loading'"
        @click="revision++"
      >
        <RefreshCw class="size-4" />
        Refresh
      </Button>
    </header>

    <RouterLink
      v-if="runId"
      :to="{ name: 'approvals' }"
      class="inline-block text-sm text-primary underline-offset-4 hover:underline"
    >
      Show approvals for all runs
    </RouterLink>
    <p
      v-if="inbox.kind === 'loading'"
      role="status"
      class="py-4 text-sm text-muted-foreground"
    >
      Loading approvals…
    </p>
    <p
      v-else-if="inbox.kind === 'error'"
      role="alert"
      class="py-4 text-sm text-destructive"
    >
      {{ inbox.message }}
    </p>
    <template v-else>
      <p
        v-if="inbox.page.approvals.length === 0"
        class="border-t py-5 text-sm text-muted-foreground"
      >
        {{ runId ? 'No request for this run is assigned to you. Refresh if the workflow is still starting.' : 'No workflow requests on this page.' }}
      </p>
      <ul
        v-else
        class="divide-y border-y"
      >
        <li
          v-for="row in inbox.page.approvals"
          :key="row.id"
          class="space-y-3 py-5"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <RouterLink
              :to="{ name: 'flow', params: { id: row.flowId }, query: { run: row.runId } }"
              class="font-medium text-primary underline-offset-4 hover:underline"
            >
              {{ row.flowName }} <span class="text-muted-foreground">/ View execution</span>
            </RouterLink>
            <Badge :variant="row.status === ApprovalStatus.PENDING ? 'default' : 'secondary'">
              {{ labels[row.status] ?? 'Unknown' }}
            </Badge>
          </div>
          <p class="max-w-prose whitespace-pre-wrap break-words leading-relaxed">
            {{ row.prompt }}
          </p>
          <div class="flex flex-wrap items-center justify-between gap-3">
            <p class="text-sm text-muted-foreground">
              <template v-if="row.status === ApprovalStatus.PENDING">
                Respond by <time :datetime="row.expiresAt">{{ formatTime(row.expiresAt) }}</time>
              </template>
              <template v-else-if="row.decidedAt">
                <time :datetime="row.decidedAt">{{ formatTime(row.decidedAt) }}</time>
              </template>
            </p>
            <div
              v-if="row.status === ApprovalStatus.PENDING"
              class="flex flex-wrap gap-2"
            >
              <Button
                variant="outline"
                :disabled="!!busy"
                @click="decide(row, ApprovalDecision.REJECT)"
              >
                Reject
              </Button>
              <Button
                :disabled="!!busy"
                @click="decide(row, ApprovalDecision.APPROVE)"
              >
                Approve
              </Button>
            </div>
          </div>
        </li>
      </ul>
      <nav
        v-if="offset || inbox.page.nextOffset !== undefined"
        aria-label="Approval pages"
        class="flex justify-end gap-2"
      >
        <Button
          variant="outline"
          :disabled="!offset"
          @click="offset = Math.max(0, offset - 30)"
        >
          <ChevronLeft class="size-4" />
          Previous
        </Button>
        <Button
          variant="outline"
          :disabled="inbox.page.nextOffset === undefined"
          @click="offset = inbox.page.nextOffset ?? offset"
        >
          Next
          <ChevronRight class="size-4" />
        </Button>
      </nav>
    </template>
  </main>
</template>
