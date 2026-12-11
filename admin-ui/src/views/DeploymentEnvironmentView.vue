<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'

import { errorMessage, systemClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import type { DeploymentEnvironmentVariable } from '@/gen/rustmation/v1/system_pb'

const controller = new AbortController()
const variables = ref<DeploymentEnvironmentVariable[]>([])
const query = ref('')
const error = ref('')
const loading = ref(true)

const visibleVariables = computed(() => {
  const search = query.value.trim().toLowerCase()
  return variables.value.filter(({ name, component }) =>
    name.toLowerCase().includes(search) || component.toLowerCase().includes(search),
  )
})

async function load() {
  loading.value = true
  error.value = ''
  try {
    const response = await systemClient.listDeploymentEnvironment({}, {
      signal: controller.signal,
      timeoutMs: 8_000,
    })
    variables.value = response.variables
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
    <header>
      <h1 class="text-2xl font-semibold">
        Deployment environment
      </h1>
      <p class="mt-1 max-w-prose text-sm text-muted-foreground">
        Supported environment variables and their values on the server replica handling this request.
        Separate workers and other processes can have different values. Defaults and command-line overrides
        aren't shown.
      </p>
    </header>

    <p
      v-if="loading"
      role="status"
      class="text-sm text-muted-foreground"
    >
      Loading deployment environment…
    </p>
    <div
      v-else-if="error"
      class="flex flex-wrap items-center justify-between gap-3 rounded-md border border-destructive/30 p-3"
    >
      <p
        role="alert"
        class="text-sm text-destructive"
      >
        Could not load the deployment environment. {{ error }}
      </p>
      <Button
        size="sm"
        variant="outline"
        @click="load"
      >
        Retry
      </Button>
    </div>
    <template v-else>
      <Input
        v-model="query"
        type="search"
        aria-label="Filter by variable or component"
        placeholder="Filter by variable or component"
        class="max-w-sm"
      />
      <div class="overflow-hidden rounded-lg border">
        <Table class="table-fixed whitespace-normal">
          <TableHeader class="bg-muted/40">
            <TableRow>
              <TableHead
                scope="col"
                class="w-5/12 whitespace-normal"
              >
                Variable
              </TableHead>
              <TableHead
                scope="col"
                class="w-1/4 whitespace-normal"
              >
                Used by
              </TableHead>
              <TableHead
                scope="col"
                class="whitespace-normal"
              >
                Value on this server
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="{ name, component, configured } in visibleVariables"
              :key="name"
            >
              <th
                scope="row"
                class="p-2 text-left align-middle font-medium wrap-anywhere whitespace-normal"
              >
                <code class="text-xs">{{ name }}</code>
              </th>
              <TableCell class="text-muted-foreground wrap-anywhere whitespace-normal">
                {{ component }}
              </TableCell>
              <TableCell class="wrap-anywhere whitespace-normal">
                <span
                  v-if="configured.case === 'masked'"
                  class="text-muted-foreground"
                ><span aria-hidden="true">•••••••• </span>Masked</span>
                <code
                  v-else-if="configured.case === 'value' && configured.value !== ''"
                  class="text-xs whitespace-pre-wrap"
                >{{ configured.value }}</code>
                <span
                  v-else
                  class="text-muted-foreground"
                >{{ configured.case === 'value' ? 'Empty' : 'Not set' }}</span>
              </TableCell>
            </TableRow>
            <TableRow v-if="visibleVariables.length === 0">
              <TableCell
                colspan="3"
                class="py-6 text-center text-muted-foreground"
              >
                <p role="status">
                  No matching variables.
                </p>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </div>
    </template>
  </section>
</template>
