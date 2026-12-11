<script setup lang="ts">
import { Code, ConnectError } from '@connectrpc/connect'
import { Plus, Trash2 } from '@lucide/vue'
import { onMounted, onUnmounted, ref } from 'vue'
import { toast } from 'vue-sonner'

import { credentialClient, errorMessage } from '@/api/client'
import CredentialEditor from '@/components/CredentialEditor.vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Table, TableBody, TableCell, TableEmpty, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { useConfirm } from '@/composables/useConfirm'
import { formatTime } from '@/flow/runview'
import type { Credential, CredentialType, SftpHostKeyApproval } from '@/gen/rustmation/v1/credential_pb'
import { useAuthStore } from '@/stores/auth'

type HostKeyApproval = Pick<SftpHostKeyApproval, 'jobId' | 'fingerprint'>

const auth = useAuthStore()
const confirm = useConfirm()
const items = ref<Credential[]>([])
const types = ref<Record<string, CredentialType>>({})
const open = ref(false)
const editing = ref<Credential>()
const loading = ref(true)
const deleting = ref(false)
const operationOpen = ref(false)
const operationTitle = ref('')
const operationStatus = ref('')
const providerUrl = ref('')
const hostKeyPrompt = ref<{ credential: Credential; approval: HostKeyApproval }>()
let controller: AbortController | undefined

onUnmounted(() => controller?.abort())

async function load() {
  loading.value = true
  try {
    const [credentials, descriptors] = await Promise.all([
      credentialClient.listCredentials({}),
      credentialClient.listCredentialTypes({}),
    ])
    items.value = credentials.credentials
    types.value = Object.fromEntries(descriptors.types.map((type) => [type.type, type]))
  } catch (err) {
    toast.error('Could not load credentials', { description: errorMessage(err) })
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
  operationStatus.value = 'Starting…'
  providerUrl.value = ''
  hostKeyPrompt.value = undefined
  operationOpen.value = true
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
          operationStatus.value = 'Open the provider and complete authorization.'
          break
        case 'succeeded':
          operationStatus.value = authorize ? 'Credential authorized.' : 'Connection test passed.'
          providerUrl.value = ''
          break
        case 'failed':
          operationStatus.value = job.error || 'The credential operation failed.'
          if (job.sftpHostKeyFingerprint) {
            hostKeyPrompt.value = {
              credential: item,
              approval: { jobId: job.id, fingerprint: job.sftpHostKeyFingerprint },
            }
            operationStatus.value = 'Verify the fingerprint with your SFTP server administrator before trusting this host key.'
          }
          providerUrl.value = ''
          break
        default:
          operationStatus.value = 'Waiting for the worker…'
          providerUrl.value = ''
      }
    }
  } catch (err) {
    if (!request.signal.aborted) {
      providerUrl.value = ''
      operationStatus.value = errorMessage(err)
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
    toast.error('Could not delete credential', { description: errorMessage(err) })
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
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>Name</TableHead>
          <TableHead>Type</TableHead>
          <TableHead>Updated</TableHead>
          <TableHead class="w-24">
            <span class="sr-only">Actions</span>
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        <TableRow
          v-for="item in items"
          :key="item.id"
        >
          <TableCell class="font-medium">
            {{ item.name }}
          </TableCell>
          <TableCell>{{ types[item.type]?.displayName ?? item.type }}</TableCell>
          <TableCell>{{ formatTime(item.updatedAt) }}</TableCell>
          <TableCell>
            <div
              v-if="auth.administrator"
              class="flex items-center gap-2"
            >
              <Button
                variant="ghost"
                size="sm"
                @click="edit(item)"
              >
                Edit
              </Button>
              <Button
                v-if="item.type === 'oauth2AuthorizationCode'"
                variant="ghost"
                size="sm"
                @click="check(item, true)"
              >
                Authorize
              </Button>
              <Button
                v-if="types[item.type]?.testable"
                variant="ghost"
                size="sm"
                @click="check(item, false)"
              >
                Test
              </Button>
              <Button
                variant="ghost"
                size="icon-sm"
                class="text-destructive"
                aria-label="Delete credential"
                :disabled="deleting"
                @click="remove(item)"
              >
                <Trash2 />
              </Button>
            </div>
          </TableCell>
        </TableRow>
        <TableEmpty
          v-if="!loading && !items.length"
          :colspan="4"
        >
          No credentials yet. Add one to use it in a flow.
        </TableEmpty>
      </TableBody>
    </Table>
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
        <p
          role="status"
          class="text-sm"
        >
          {{ operationStatus }}
        </p>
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
            variant="ghost"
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
            Open provider
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </section>
</template>
