<script setup lang="ts">
import { RefreshCw, TriangleAlert } from '@lucide/vue'
import { computed, onMounted, onUnmounted, ref } from 'vue'

import { errorMessage, systemClient } from '@/api/client'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { WorkerCredentialKeyStatus, type WorkerRegistration } from '@/gen/rustmation/v1/system_pb'

const controller = new AbortController()
const workers = ref<WorkerRegistration[]>()
const error = ref('')
const loading = ref(false)

const keyStatusLabels: Record<WorkerCredentialKeyStatus, string> = {
  [WorkerCredentialKeyStatus.UNSPECIFIED]: 'Not reported',
  [WorkerCredentialKeyStatus.MISSING]: 'Missing private key',
  [WorkerCredentialKeyStatus.MATCHES_SERVER]: 'Matches server',
  [WorkerCredentialKeyStatus.DIFFERS_FROM_SERVER]: 'Key mismatch',
  [WorkerCredentialKeyStatus.NO_SERVER_KEY]: 'Server key missing',
}

const mixedBuilds = computed(() => {
  const online = workers.value?.filter((worker) => worker.online) ?? []
  const versions = new Set(online.map((worker) => worker.version))
  const commits = new Set(online.flatMap((worker) => worker.buildCommit ? [worker.buildCommit] : []))
  return versions.size > 1 || commits.size > 1
})

async function load() {
  if (loading.value) return
  loading.value = true
  error.value = ''
  try {
    const response = await systemClient.listWorkers({}, {
      signal: controller.signal,
      timeoutMs: 8_000,
    })
    workers.value = response.workers
  } catch (failure) {
    if (!controller.signal.aborted) error.value = errorMessage(failure)
  } finally {
    loading.value = false
  }
}

onMounted(load)
onUnmounted(() => controller.abort())
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-5 p-5">
    <header class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold">
          Workers
        </h1>
        <p class="mt-1 max-w-prose text-sm text-muted-foreground">
          Compare worker builds and credential key status. Workers running older builds that
          don’t report their version are not listed.
        </p>
      </div>
      <Button
        size="sm"
        variant="outline"
        :disabled="loading"
        @click="load"
      >
        <RefreshCw aria-hidden="true" />
        Refresh
      </Button>
    </header>

    <Alert
      v-if="error"
      variant="destructive"
    >
      <TriangleAlert aria-hidden="true" />
      <AlertDescription>Could not load worker registrations. {{ error }}</AlertDescription>
    </Alert>
    <Alert
      v-if="mixedBuilds"
      class="border-warning/40 bg-warning/10"
    >
      <TriangleAlert aria-hidden="true" />
      <AlertDescription class="text-foreground">
        Online workers are running different builds. A flow may work on one worker and fail on another.
      </AlertDescription>
    </Alert>
    <p
      v-if="loading && !workers"
      role="status"
      class="text-sm text-muted-foreground"
    >
      Loading workers…
    </p>
    <p
      v-if="workers?.length === 0"
      role="status"
      class="rounded-lg border p-4 text-sm text-muted-foreground"
    >
      No workers have reported in the past 24 hours.
    </p>
    <template v-if="workers?.length">
      <div class="overflow-hidden rounded-lg border">
        <Table class="table-fixed whitespace-normal">
          <caption class="sr-only">
            Registered workers
          </caption>
          <TableHeader class="bg-muted/40">
            <TableRow>
              <TableHead
                scope="col"
                class="w-[27%]"
              >
                Worker ID
              </TableHead>
              <TableHead
                scope="col"
                class="w-[16%]"
              >
                Version
              </TableHead>
              <TableHead
                scope="col"
                class="w-[13%]"
              >
                Status
              </TableHead>
              <TableHead
                scope="col"
                class="w-[24%] whitespace-normal"
              >
                Credential key
              </TableHead>
              <TableHead
                scope="col"
                class="whitespace-normal"
              >
                Last seen
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="worker in workers"
              :key="worker.instanceId"
            >
              <th
                scope="row"
                class="p-2 text-left align-middle font-medium wrap-anywhere"
              >
                <code class="text-xs">{{ worker.workerId }}</code>
                <span
                  v-if="worker.instanceId !== worker.workerId"
                  class="block text-xs text-muted-foreground"
                >{{ worker.instanceId }}</span>
              </th>
              <TableCell class="align-middle wrap-anywhere whitespace-normal">
                {{ worker.version }}
                <code
                  v-if="worker.buildCommit"
                  :title="worker.buildCommit"
                  class="block text-xs text-muted-foreground"
                >{{ worker.buildCommit.slice(0, 12) }}</code>
              </TableCell>
              <TableCell>
                <Badge :variant="worker.online ? 'secondary' : 'outline'">
                  <span
                    v-if="worker.online"
                    class="size-1.5 rounded-full bg-success"
                    aria-hidden="true"
                  />
                  {{ worker.online ? 'Online' : 'Offline' }}
                </Badge>
              </TableCell>
              <TableCell class="align-middle whitespace-normal">
                <Badge
                  v-if="worker.online"
                  :variant="worker.credentialKeyStatus === WorkerCredentialKeyStatus.MATCHES_SERVER ? 'secondary' : 'outline'"
                  class="h-auto whitespace-normal"
                >
                  {{ keyStatusLabels[worker.credentialKeyStatus] ?? keyStatusLabels[WorkerCredentialKeyStatus.UNSPECIFIED] }}
                </Badge>
                <span
                  v-else
                  class="text-muted-foreground"
                >—</span>
              </TableCell>
              <TableCell class="text-xs text-muted-foreground wrap-anywhere whitespace-normal">
                <time :datetime="worker.lastSeenAt">
                  {{ new Date(worker.lastSeenAt).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'medium' }) }}
                </time>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </div>
      <p class="text-xs text-muted-foreground">
        Status reflects the last successful refresh. Offline registrations are shown for 24 hours after their last heartbeat.
      </p>
    </template>
  </section>
</template>
