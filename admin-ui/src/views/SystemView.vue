<script setup lang="ts">
import { Activity, Database, RefreshCw } from '@lucide/vue'
import { computed, onMounted, onUnmounted, ref } from 'vue'

import { errorMessage, systemClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import type { GetSystemStatusResponse } from '@/gen/rustmation/v1/system_pb'

const refreshIntervalMs = 15_000
const controller = new AbortController()
const snapshot = ref<GetSystemStatusResponse>()
const refreshedAt = ref<Date>()
const refreshing = ref(false)
const error = ref('')
let timer: number | undefined

const number = new Intl.NumberFormat()
const decimal = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 })
const percent = new Intl.NumberFormat(undefined, { style: 'percent', maximumFractionDigits: 1 })

function formatPercent(value: number | undefined): string {
  return value === undefined ? 'Unavailable' : percent.format(value / 100)
}

function formatBytes(bytes: bigint): string {
  let value = Number(bytes)
  let unit = 'B'
  for (const largerUnit of ['KiB', 'MiB', 'GiB', 'TiB', 'PiB', 'EiB']) {
    if (value < 1024) break
    value /= 1024
    unit = largerUnit
  }
  return `${decimal.format(value)} ${unit}`
}

const databaseMetrics = computed(() => {
  const db = snapshot.value?.database
  if (!db) return []
  return [
    { label: 'Database', value: db.name },
    { label: 'PostgreSQL version', value: db.serverVersion },
    { label: 'Database size', value: formatBytes(db.sizeBytes) },
    { label: 'Connections to this database', value: number.format(db.connections) },
    { label: 'Committed transactions', value: number.format(db.committedTransactions) },
    { label: 'Rolled-back transactions', value: number.format(db.rolledBackTransactions) },
    { label: 'Shared buffer hit rate', value: formatPercent(db.bufferHitPercent) },
  ]
})

async function refresh() {
  if (refreshing.value) return
  refreshing.value = true
  try {
    snapshot.value = await systemClient.getSystemStatus({}, {
      signal: controller.signal,
      timeoutMs: 8_000,
    })
    refreshedAt.value = new Date()
    error.value = ''
  } catch (failure) {
    if (controller.signal.aborted) return
    snapshot.value = undefined
    refreshedAt.value = undefined
    error.value = errorMessage(failure)
  } finally {
    refreshing.value = false
  }
}

onMounted(() => {
  void refresh()
  timer = window.setInterval(() => {
    if (!document.hidden) void refresh()
  }, refreshIntervalMs)
})
onUnmounted(() => {
  window.clearInterval(timer)
  controller.abort()
})
</script>

<template>
  <section class="h-full overflow-y-auto p-5">
    <div class="mx-auto max-w-5xl space-y-6">
      <header class="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 class="text-2xl font-semibold">
            System
          </h1>
          <p class="mt-1 text-sm text-muted-foreground">
            Current resource usage and database statistics.
          </p>
        </div>
        <div class="flex flex-wrap items-center gap-3">
          <p
            v-if="refreshedAt"
            class="text-xs text-muted-foreground"
          >
            Last refreshed
            <time
              class="tabular-nums"
              :datetime="refreshedAt.toISOString()"
            >{{ refreshedAt.toLocaleTimeString() }}</time>
          </p>
          <Button
            variant="outline"
            size="sm"
            :disabled="refreshing"
            @click="refresh"
          >
            <RefreshCw aria-hidden="true" /> Refresh
          </Button>
        </div>
      </header>

      <p
        v-if="error"
        role="alert"
        class="rounded-md border border-destructive/30 p-3 text-sm text-destructive"
      >
        Could not load system metrics. {{ error }}
      </p>
      <p
        v-else-if="!snapshot"
        role="status"
        class="text-sm text-muted-foreground"
      >
        Loading system metrics…
      </p>
      <template v-else>
        <section
          aria-labelledby="server-process-title"
          class="overflow-hidden rounded-lg border"
        >
          <div class="border-b bg-muted/40 p-4">
            <h2
              id="server-process-title"
              class="flex items-center gap-2 font-semibold"
            >
              <Activity
                aria-hidden="true"
                class="size-4 text-primary"
              /> Server process
            </h2>
            <p class="mt-1 text-sm text-muted-foreground">
              Measurements from the Rustmation server replica handling this request.
            </p>
          </div>
          <dl
            v-if="snapshot.server"
            class="grid divide-y sm:grid-cols-2 sm:divide-x sm:divide-y-0"
          >
            <div class="p-4">
              <dt class="text-sm text-muted-foreground">
                CPU usage
              </dt>
              <dd class="mt-1 text-2xl font-semibold tabular-nums">
                {{ formatPercent(snapshot.server.cpuUsagePercent) }}
              </dd>
              <dd class="mt-1 text-xs text-muted-foreground">
                Five-second sample; 100% equals one logical core.
              </dd>
            </div>
            <div class="p-4">
              <dt class="text-sm text-muted-foreground">
                Memory usage
              </dt>
              <dd class="mt-1 text-2xl font-semibold tabular-nums">
                {{ formatBytes(snapshot.server.residentMemoryBytes) }}
              </dd>
              <dd class="mt-1 text-xs text-muted-foreground">
                Resident memory (RSS).
              </dd>
            </div>
          </dl>
          <p
            v-else
            class="p-4 text-sm text-muted-foreground"
          >
            Server process metrics are unavailable.
          </p>
        </section>

        <section
          aria-labelledby="database-title"
          class="space-y-3"
        >
          <div>
            <h2
              id="database-title"
              class="flex items-center gap-2 font-semibold"
            >
              <Database
                aria-hidden="true"
                class="size-4 text-primary"
              /> PostgreSQL
            </h2>
            <p class="mt-1 text-sm text-muted-foreground">
              Statistics for the shared Rustmation database.
            </p>
          </div>
          <dl
            v-if="snapshot.database"
            class="divide-y rounded-lg border"
          >
            <div
              v-for="{ label, value } in databaseMetrics"
              :key="label"
              class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 px-4 py-2.5 text-sm"
            >
              <dt class="text-muted-foreground">
                {{ label }}
              </dt>
              <dd class="min-w-0 font-medium wrap-break-word tabular-nums">
                {{ value }}
              </dd>
            </div>
          </dl>
          <p
            v-else
            class="rounded-lg border p-4 text-sm text-muted-foreground"
          >
            PostgreSQL statistics are unavailable. Try refreshing.
          </p>
          <p
            v-if="snapshot.database?.statsResetAt"
            class="text-xs text-muted-foreground"
          >
            PostgreSQL statistics last reset
            <time :datetime="snapshot.database.statsResetAt">
              {{ new Date(snapshot.database.statsResetAt).toLocaleString() }}
            </time>.
          </p>
          <dl
            v-if="snapshot.pool"
            class="flex flex-wrap justify-between gap-x-4 gap-y-1 rounded-lg border px-4 py-2.5 text-sm"
          >
            <dt class="text-muted-foreground">
              Connection pool on this replica
            </dt>
            <dd class="font-medium tabular-nums">
              {{ snapshot.pool.openConnections }} open · {{ snapshot.pool.idleConnections }} idle · {{ snapshot.pool.maxConnections }} max
            </dd>
          </dl>
        </section>
      </template>
    </div>
  </section>
</template>
