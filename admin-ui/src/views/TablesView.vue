<script setup lang="ts">
import { Plus } from '@lucide/vue'
import { ref, watch } from 'vue'
import { useRouter } from 'vue-router'

import { errorMessage, tableClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import type { InternalTable } from '@/gen/wormation/v1/table_pb'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const router = useRouter()
const tables = ref<InternalTable[]>([])
const search = ref('')
const error = ref('')
const loading = ref(false)
const creating = ref(false)
const saving = ref(false)
const name = ref('')
const createError = ref('')

watch([search, () => auth.user?.tenantId], async (_, __, onCleanup) => {
  const abort = new AbortController()
  onCleanup(() => abort.abort())
  loading.value = true
  error.value = ''
  try {
    const response = await tableClient.listTables({ search: search.value }, { signal: abort.signal })
    if (!abort.signal.aborted) tables.value = response.tables
  } catch (failure) {
    if (!abort.signal.aborted) error.value = errorMessage(failure)
  } finally {
    if (!abort.signal.aborted) loading.value = false
  }
}, { immediate: true })

async function createTable() {
  saving.value = true
  createError.value = ''
  try {
    const { schema } = await tableClient.editTable({ change: { case: 'createName', value: name.value } })
    if (schema?.table) {
      creating.value = false
      await router.push({ name: 'internal-table', params: { id: schema.table.id } })
    }
  } catch (failure) {
    createError.value = errorMessage(failure)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <section class="space-y-4 p-5">
    <header class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold">
          Tables
        </h1>
        <p class="text-sm text-muted-foreground">
          Manage structured data shared by people and workflows in this tenant.
        </p>
      </div>
      <Button
        v-if="auth.administrator"
        @click="name = ''; createError = ''; creating = true"
      >
        <Plus /> New table
      </Button>
    </header>
    <Input
      v-model="search"
      class="max-w-sm"
      type="search"
      maxlength="100"
      aria-label="Search tables"
      placeholder="Search tables"
    />
    <p
      v-if="error"
      role="alert"
      class="text-sm text-destructive"
    >
      {{ error }}
    </p>
    <p
      v-else-if="loading"
      class="text-sm text-muted-foreground"
    >
      Loading tables…
    </p>
    <p
      v-else-if="!tables.length"
      class="text-sm text-muted-foreground"
    >
      {{ search.trim() ? 'No matching tables.' : 'No internal tables yet.' }}
    </p>
    <ul
      v-else
      class="divide-y rounded-md border"
    >
      <li
        v-for="table in tables"
        :key="table.id"
      >
        <RouterLink
          class="block px-4 py-3 font-medium hover:bg-muted"
          :to="{ name: 'internal-table', params: { id: table.id } }"
        >
          {{ table.name }}
        </RouterLink>
      </li>
    </ul>
    <Dialog v-model:open="creating">
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New table</DialogTitle>
          <DialogDescription>Start with an empty table and add columns when you need them.</DialogDescription>
        </DialogHeader>
        <form
          class="space-y-4"
          @submit.prevent="createTable"
        >
          <Input
            v-model="name"
            aria-label="Table name"
            placeholder="Table name"
            maxlength="100"
            required
          />
          <p
            v-if="createError"
            role="alert"
            class="text-sm text-destructive"
          >
            {{ createError }}
          </p>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              :disabled="saving"
              @click="creating = false"
            >
              Cancel
            </Button>
            <Button
              type="submit"
              :disabled="saving || !name.trim()"
            >
              Save
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
