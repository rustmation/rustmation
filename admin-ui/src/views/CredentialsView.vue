<script setup lang="ts">
import { Code, ConnectError } from '@connectrpc/connect'
import { Activity, ExternalLink, KeyRound, Pencil, Plus, Search, Trash2 } from '@lucide/vue'
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { toast } from 'vue-sonner'

import { credentialClient, errorMessage } from '@/api/client'
import CredentialEditor from '@/components/CredentialEditor.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { useConfirm } from '@/composables/useConfirm'
import { formatTime } from '@/flow/runview'
import { notifyError } from '@/lib/errorNotifications'
import type { Credential, CredentialType, SftpHostKeyApproval } from '@/gen/wormation/v1/credential_pb'
import { statusStyle } from '@/lib/status'
import { useAuthStore } from '@/stores/auth'

type HostKeyApproval = Pick<SftpHostKeyApproval, 'jobId' | 'fingerprint'>
type OperationStatus =
  | { kind: 'running' | 'waiting' | 'succeeded'; title: string }
  | { kind: 'failed'; title: string; detail: string }

const auth = useAuthStore()
const confirm = useConfirm()
const items = ref<Credential[]>([])
const types = ref(new Map<string, CredentialType>())
const search = ref('')
const typeFilter = ref<string | undefined>('all')
const keyFilter = ref<string | undefined>('all')
const view = ref('grouped')
const viewOptions = [
  { value: 'grouped', label: 'Grouped by type' },
  { value: 'list', label: 'List' },
]
const keyOptions = [
  { value: 'all', label: 'All key statuses' },
  { value: 'mismatch', label: 'Key mismatch' },
  { value: 'no-mismatch', label: 'No key mismatch' },
]
const open = ref(false)
const editing = ref<Credential>()
const loading = ref(true)
const loadError = ref('')
const deleting = ref(false)
const operationOpen = ref(false)
const operationTitle = ref('')
const operation = ref<OperationStatus>({ kind: 'running', title: 'Starting…' })
const operationAppearance = computed(() => statusStyle(operation.value.kind))
const providerUrl = ref('')
const hostKeyPrompt = ref<{ credential: Credential; approval: HostKeyApproval }>()
let controller: AbortController | undefined

const query = computed(() => search.value.trim().toLocaleLowerCase())
const selectedType = computed(() => typeFilter.value === 'all' ? undefined : typeFilter.value)
const keyMismatch = computed(() => {
  if (keyFilter.value === 'mismatch') return true
  if (keyFilter.value === 'no-mismatch') return false
  return undefined
})
const hasFilters = computed(() => Boolean(query.value || selectedType.value || keyMismatch.value !== undefined))
const grouped = computed(() => view.value === 'grouped')

function typeLabel(type: string) {
  return types.value.get(type)?.displayName || type
}

const availableTypes = computed(() => {
  const available = new Set(items.value.map((item) => item.type))
  if (selectedType.value) available.add(selectedType.value)
  return [...available]
    .map((type) => ({ value: type, label: typeLabel(type) }))
    .sort((a, b) => a.label.localeCompare(b.label))
})
const typeOptions = computed(() => [{ value: 'all', label: 'All types' }, ...availableTypes.value])

const matchingItems = computed(() => items.value.filter((item) => {
  if (selectedType.value && item.type !== selectedType.value) return false
  if (keyMismatch.value !== undefined && item.encryptionKeyMismatch !== keyMismatch.value) return false
  return !query.value
    || item.name.toLocaleLowerCase().includes(query.value)
    || typeLabel(item.type).toLocaleLowerCase().includes(query.value)
}))

const groups = computed(() => {
  if (!grouped.value) return [{ key: undefined, label: '', credentials: matchingItems.value }]

  const byType = new Map<string, Credential[]>()
  for (const item of matchingItems.value) {
    const credentials = byType.get(item.type)
    if (credentials) credentials.push(item)
    else byType.set(item.type, [item])
  }
  return availableTypes.value.flatMap(({ value, label }) => {
    const credentials = byType.get(value)
    return credentials ? [{ key: value, label, credentials }] : []
  })
})

function clearFilters() {
  search.value = ''
  typeFilter.value = 'all'
  keyFilter.value = 'all'
}

onUnmounted(() => controller?.abort())

async function load() {
  loading.value = true
  loadError.value = ''
  try {
    const [credentials, descriptors] = await Promise.all([
      credentialClient.listCredentials({}),
      credentialClient.listCredentialTypes({}),
    ])
    items.value = credentials.credentials
    types.value = new Map(descriptors.types.map((type) => [type.type, type]))
  } catch (err) {
    loadError.value = errorMessage(err) || 'Try loading the credentials again.'
  } finally {
    loading.value = false
  }
}

onMounted(load)

function edit(item?: Credential) {
  editing.value = item
  open.value = true
}

function closeOperation(open: boolean) {
  operationOpen.value = open
  if (!open) controller?.abort()
}

async function check(item: Credential, authorize: boolean, approval?: HostKeyApproval) {
  controller?.abort()
  const request = new AbortController()
  controller = request
  const options = { signal: request.signal }
  operationTitle.value = authorize ? `Authorize ${item.name}` : `Test ${item.name}`
  operation.value = { kind: 'running', title: 'Starting…' }
  providerUrl.value = ''
  hostKeyPrompt.value = undefined
  operationOpen.value = true
  const failureTitle = authorize ? 'Authorization failed' : 'Connection test failed'
  try {
    let id: string
    if (authorize) {
      const { authorizationUrl, jobId } = await credentialClient.beginOAuth({ id: item.id }, options)
      if (request.signal.aborted) return
      providerUrl.value = authorizationUrl
      id = jobId
    } else {
      id = (await credentialClient.testCredential({
        id: item.id,
        sftpHostKeyApproval: approval,
      }, options)).jobId
      if (request.signal.aborted) return
      if (approval) void load()
    }
    for await (const { job } of credentialClient.watchCredentialJob({ jobId: id }, {
      ...options,
      timeoutMs: authorize ? 11 * 60_000 : 90_000,
    })) {
      if (request.signal.aborted) return
      if (!job) continue
      switch (job.status) {
        case 'awaiting_callback':
          operation.value = { kind: 'waiting', title: 'Open the provider and complete authorization.' }
          break
        case 'succeeded':
          operation.value = { kind: 'succeeded', title: authorize ? 'Credential authorized' : 'Connection test passed' }
          providerUrl.value = ''
          return
        case 'failed': {
          let detail = job.error
          if (job.sftpHostKeyFingerprint) {
            hostKeyPrompt.value = {
              credential: item,
              approval: { jobId: job.id, fingerprint: job.sftpHostKeyFingerprint },
            }
            detail = 'Verify the fingerprint with your SFTP server administrator before trusting this host key.'
          }
          operation.value = { kind: 'failed', title: failureTitle, detail }
          providerUrl.value = ''
          return
        }
        default:
          operation.value = { kind: 'running', title: 'Waiting for the worker…' }
      }
    }
    throw new Error('The connection to the server closed before a result was received.')
  } catch (err) {
    if (!request.signal.aborted) {
      providerUrl.value = ''
      operation.value = { kind: 'failed', title: failureTitle, detail: errorMessage(err) }
    }
  }
}

async function remove(item: Credential) {
  if (deleting.value) return
  deleting.value = true
  try {
    if (!await confirm({
      title: 'Delete this credential?',
      message: `Delete “${item.name}” and its stored secrets?`,
      confirmLabel: 'Delete credential',
      destructive: true,
    })) return
    try {
      await credentialClient.deleteCredential({ id: item.id })
    } catch (err) {
      if (ConnectError.from(err).code !== Code.FailedPrecondition) throw err
      if (!await confirm({
        title: 'This credential is in use',
        message: 'Flows that use this credential will fail until a replacement is selected.',
        confirmLabel: 'Delete anyway',
        destructive: true,
      })) return
      await credentialClient.deleteCredential({ id: item.id, force: true })
    }
    items.value = items.value.filter((credential) => credential.id !== item.id)
    toast.success('Credential deleted')
  } catch (err) {
    notifyError('Could not delete credential', { error: err })
  } finally {
    deleting.value = false
  }
}
</script>

<template>
  <section class="p-5">
    <header class="mb-4 flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-2xl font-semibold">
          Credentials
        </h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Manage the accounts and keys your flows use.
        </p>
      </div>
      <Button
        v-if="auth.administrator"
        @click="edit()"
      >
        <Plus /> New credential
      </Button>
    </header>
    <div class="mb-3 flex flex-wrap items-center gap-2">
      <div class="relative w-full sm:max-w-xs">
        <Search
          aria-hidden="true"
          class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
        />
        <Input
          v-model="search"
          type="search"
          aria-label="Search credentials by name or type"
          placeholder="Search by name or type"
          class="h-8 pl-9"
        />
      </div>
      <SimpleSelect
        v-model="typeFilter"
        :options="typeOptions"
        aria-label="Filter by credential type"
        class="w-full sm:w-52"
      />
      <SimpleSelect
        v-model="keyFilter"
        :options="keyOptions"
        aria-label="Filter by encryption key status"
        class="w-full sm:w-44"
      />
      <SegmentedControl
        v-model="view"
        :options="viewOptions"
        aria-label="Credentials view"
        class="sm:ml-auto"
      />
    </div>

    <div
      v-if="loadError"
      class="mb-3 flex flex-wrap items-center gap-2 text-sm text-destructive"
      role="alert"
    >
      Could not load credentials. {{ loadError }}
      <Button
        size="sm"
        variant="outline"
        @click="load"
      >
        Retry
      </Button>
    </div>
    <div class="mb-2 flex min-h-8 flex-wrap items-center gap-2">
      <p
        class="text-sm text-muted-foreground"
        role="status"
      >
        <template v-if="loading">
          Loading credentials…
        </template>
        <template v-else-if="items.length || !loadError">
          <template v-if="hasFilters">
            {{ matchingItems.length }} of
          </template>
          {{ items.length }} {{ items.length === 1 ? 'credential' : 'credentials' }}
        </template>
      </p>
      <Button
        v-if="hasFilters"
        size="sm"
        variant="ghost"
        @click="clearFilters"
      >
        Clear filters
      </Button>
    </div>

    <Table
      v-if="matchingItems.length"
      class="border"
    >
      <TableHeader>
        <TableRow>
          <TableHead class="pl-4">
            Name
          </TableHead>
          <TableHead
            v-if="!grouped"
            class="hidden sm:table-cell"
          >
            Type
          </TableHead>
          <TableHead class="hidden w-40 sm:table-cell">
            Updated
          </TableHead>
          <TableHead
            v-if="auth.administrator"
            class="w-px sm:w-24"
          >
            <span class="sr-only">Actions</span>
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody
        v-for="group in groups"
        :key="group.key"
      >
        <TableRow
          v-if="grouped"
          class="border-t bg-muted/50"
        >
          <TableHead
            scope="rowgroup"
            :colspan="auth.administrator ? 3 : 2"
            class="h-9 pl-4 font-semibold"
          >
            {{ group.label }}
            <span class="ml-2 font-normal text-muted-foreground tabular-nums">
              {{ group.credentials.length }}
            </span>
          </TableHead>
        </TableRow>
        <TableRow
          v-for="item in group.credentials"
          :key="item.id"
        >
          <TableCell class="pl-4 font-medium whitespace-normal wrap-anywhere">
            {{ item.name }}
            <p
              v-if="item.encryptionKeyMismatch"
              class="text-sm font-normal text-destructive"
            >
              Encryption key mismatch
            </p>
            <p class="mt-1 text-xs font-normal text-muted-foreground sm:hidden">
              <span
                v-if="!grouped"
                class="block"
              >{{ typeLabel(item.type) }}</span>
              {{ formatTime(item.updatedAt) }}
            </p>
          </TableCell>
          <TableCell
            v-if="!grouped"
            class="hidden sm:table-cell"
          >
            {{ typeLabel(item.type) }}
          </TableCell>
          <TableCell class="hidden sm:table-cell">
            {{ formatTime(item.updatedAt) }}
          </TableCell>
          <TableCell
            v-if="auth.administrator"
            class="pr-4"
          >
            <div class="flex items-center justify-end gap-1">
              <Button
                :variant="item.encryptionKeyMismatch ? 'secondary' : 'ghost'"
                :size="item.encryptionKeyMismatch ? 'sm' : 'icon-sm'"
                :class="{ 'sm:w-auto sm:px-2.5': !item.encryptionKeyMismatch }"
                :title="item.encryptionKeyMismatch ? undefined : 'Edit'"
                @click="edit(item)"
              >
                <KeyRound
                  v-if="item.encryptionKeyMismatch"
                  aria-hidden="true"
                />
                <Pencil
                  v-else
                  aria-hidden="true"
                />
                <span v-if="item.encryptionKeyMismatch">Re-enter secrets</span>
                <span
                  v-else
                  class="sr-only sm:not-sr-only"
                >Edit</span>
              </Button>
              <Button
                v-if="!item.encryptionKeyMismatch && item.type === 'oauth2AuthorizationCode'"
                variant="ghost"
                size="icon-sm"
                class="sm:w-auto sm:px-2.5"
                title="Authorize"
                @click="check(item, true)"
              >
                <KeyRound aria-hidden="true" />
                <span class="sr-only sm:not-sr-only">Authorize</span>
              </Button>
              <Button
                v-if="!item.encryptionKeyMismatch && types.get(item.type)?.testable"
                variant="outline"
                size="sm"
                @click="check(item, false)"
              >
                <Activity aria-hidden="true" /> Test
              </Button>
              <Button
                variant="ghost"
                size="icon-sm"
                class="text-destructive hover:bg-destructive/10 dark:hover:bg-destructive/15"
                :aria-label="`Delete ${item.name}`"
                title="Delete credential"
                :disabled="deleting"
                @click="remove(item)"
              >
                <Trash2 aria-hidden="true" />
              </Button>
            </div>
          </TableCell>
        </TableRow>
      </TableBody>
    </Table>
    <p
      v-else-if="!loading && !loadError"
      class="rounded-md border px-4 py-10 text-center text-sm text-muted-foreground"
    >
      {{ items.length ? 'No credentials match your filters.' : 'No credentials yet.' }}
      <template v-if="!items.length && auth.administrator">
        Add one to use it in a flow.
      </template>
    </p>
    <CredentialEditor
      v-model:open="open"
      :credential="editing"
      @saved="load"
    />
    <Dialog
      :open="operationOpen"
      @update:open="closeOperation"
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{{ operationTitle }}</DialogTitle>
          <DialogDescription>Credential operations are performed by a worker.</DialogDescription>
        </DialogHeader>
        <div
          role="status"
          class="flex items-start gap-3 rounded-lg border border-current/20 p-4 text-sm"
          :class="operationAppearance.badge"
        >
          <component
            :is="operationAppearance.icon"
            aria-hidden="true"
            class="size-5 shrink-0"
            :class="[operationAppearance.color, { 'motion-safe:animate-spin': operationAppearance.spin }]"
          />
          <div class="min-w-0 text-foreground">
            <p class="font-semibold">
              {{ operation.title }}
            </p>
            <p
              v-if="operation.kind === 'failed' && operation.detail"
              class="mt-1 wrap-anywhere"
            >
              {{ operation.detail }}
            </p>
          </div>
        </div>
        <dl
          v-if="hostKeyPrompt"
          class="grid gap-1 rounded-md border p-3 text-sm"
        >
          <dt class="font-medium">
            Host
          </dt>
          <dd class="break-all">
            {{ hostKeyPrompt.credential.publicMeta.host }} (port {{ hostKeyPrompt.credential.publicMeta.port || '22' }})
          </dd>
          <dt class="mt-2 font-medium">
            SHA256 fingerprint
          </dt>
          <dd class="font-mono break-all">
            {{ hostKeyPrompt.approval.fingerprint }}
          </dd>
        </dl>
        <DialogFooter>
          <Button
            variant="outline"
            @click="closeOperation(false)"
          >
            Close
          </Button>
          <Button
            v-if="hostKeyPrompt"
            @click="check(hostKeyPrompt.credential, false, hostKeyPrompt.approval)"
          >
            Trust host key and retest
          </Button>
          <Button
            v-if="providerUrl"
            as="a"
            :href="providerUrl"
            target="_blank"
            rel="noopener noreferrer"
          >
            <ExternalLink aria-hidden="true" /> Open provider
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </section>
</template>
