<script setup lang="ts">
import { Copy, KeyRound, Trash2 } from '@lucide/vue'
import { onMounted, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import { authClient, errorMessage } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { useConfirm } from '@/composables/useConfirm'
import { formatTime } from '@/flow/runview'
import type { ApiToken } from '@/gen/wormation/v1/auth_pb'

const tokens = ref<ApiToken[]>([])
const available = ref<string[]>([])
const canIssueService = ref(false)
const loading = ref(false)
const busy = ref(false)
const open = ref(false)
const error = ref('')
const createError = ref('')
const name = ref('')
const service = ref(false)
const expires = ref('')
const scopes = ref<string[]>([])
const secret = ref('')
const confirm = useConfirm()

async function load() {
  loading.value = true
  error.value = ''
  try {
    const response = await authClient.listApiTokens({})
    tokens.value = response.tokens
    available.value = response.availableScopes
    canIssueService.value = response.canIssueServiceTokens
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    loading.value = false
  }
}

function openEditor() {
  name.value = ''
  service.value = false
  expires.value = ''
  scopes.value = available.value.filter((scope) => scope === 'flows:read')
  createError.value = ''
  open.value = true
}

watch(open, (visible) => {
  if (!visible) secret.value = ''
})

async function issue() {
  if (!name.value.trim() || !scopes.value.length || busy.value) return
  busy.value = true
  createError.value = ''
  try {
    const expiresAt = expires.value ? new Date(expires.value).toISOString() : ''
    const response = await authClient.issueApiToken({
      name: name.value, service: service.value, scopes: scopes.value, expiresAt,
    })
    if (open.value) secret.value = response.token
    await load()
  } catch (err) {
    createError.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}

async function revoke(token: ApiToken) {
  const accepted = await confirm({
    title: 'Revoke API token?',
    message: `Clients using ${token.name} will no longer be able to authenticate.`,
    confirmLabel: 'Revoke token',
    destructive: true,
  })
  if (!accepted) return
  try {
    await authClient.revokeApiToken({ id: token.id })
    toast.success('Token revoked')
    await load()
  } catch (err) {
    error.value = errorMessage(err)
  }
}

async function copyToken() {
  try {
    await navigator.clipboard.writeText(secret.value)
    toast.success('Token copied')
  } catch {
    notifyError('Could not copy the token', { message: 'Check whether this browser allows clipboard access.' })
  }
}

onMounted(load)
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-5 p-8">
    <header class="flex items-start justify-between gap-5">
      <div>
        <h1 class="text-2xl font-semibold">
          API tokens
        </h1>
        <p class="text-sm text-muted-foreground">
          Manage scoped bearer tokens for API and MCP clients.
        </p>
      </div>
      <Button
        :disabled="loading || busy || available.length === 0"
        @click="openEditor"
      >
        <KeyRound /> Create token
      </Button>
    </header>
    <p
      v-if="error"
      role="alert"
      class="text-destructive"
    >
      {{ error }}
    </p>
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>Name</TableHead>
          <TableHead>Scopes</TableHead>
          <TableHead>Last used</TableHead>
          <TableHead>Expiry</TableHead>
          <TableHead><span class="sr-only">Actions</span></TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        <TableRow
          v-for="token in tokens"
          :key="token.id"
        >
          <TableCell>
            <p class="font-medium">
              {{ token.name }}
            </p>
            <p class="text-xs text-muted-foreground">
              {{ token.service ? 'Service' : 'Personal' }}
            </p>
          </TableCell>
          <TableCell>{{ token.scopes.join(', ') }}</TableCell>
          <TableCell>{{ token.lastUsedAt ? formatTime(token.lastUsedAt) : 'Never' }}</TableCell>
          <TableCell>{{ token.expiresAt ? formatTime(token.expiresAt) : 'No expiry' }}</TableCell>
          <TableCell>
            <Button
              variant="ghost"
              size="icon-sm"
              class="text-destructive"
              :aria-label="`Revoke ${token.name}`"
              @click="revoke(token)"
            >
              <Trash2 />
            </Button>
          </TableCell>
        </TableRow>
      </TableBody>
    </Table>
    <p
      v-if="!loading && !error && !tokens.length"
      class="text-sm text-muted-foreground"
    >
      No API tokens yet.
    </p>
    <Dialog v-model:open="open">
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{{ secret ? 'Copy the token' : 'Create API token' }}</DialogTitle>
          <DialogDescription>{{ secret ? 'The token is only shown here.' : 'Select the permissions this client needs.' }}</DialogDescription>
        </DialogHeader>
        <template v-if="secret">
          <Input
            :model-value="secret"
            readonly
            aria-label="New API token"
            class="font-mono"
          />
          <DialogFooter>
            <Button @click="copyToken">
              <Copy /> Copy token
            </Button>
          </DialogFooter>
        </template>
        <form
          v-else
          class="space-y-4"
          @submit.prevent="issue"
        >
          <div class="space-y-1">
            <Label for="token-name">Name</Label>
            <Input
              id="token-name"
              v-model="name"
              required
              maxlength="120"
            />
          </div>
          <div class="space-y-1">
            <Label for="token-expiry">Expiry (optional)</Label>
            <Input
              id="token-expiry"
              v-model="expires"
              type="datetime-local"
            />
          </div>
          <div
            v-if="canIssueService"
            class="flex items-center gap-2"
          >
            <Switch
              id="token-service"
              v-model="service"
            />
            <Label for="token-service">Service token</Label>
          </div>
          <fieldset class="flex flex-wrap gap-3">
            <legend class="mb-1 text-sm font-medium">
              Scopes
            </legend>
            <label
              v-for="scope in available"
              :key="scope"
              class="flex items-center gap-1 text-sm"
            >
              <input
                v-model="scopes"
                type="checkbox"
                :value="scope"
              >
              {{ scope }}
            </label>
          </fieldset>
          <p
            v-if="createError"
            role="alert"
            class="text-sm text-destructive"
          >
            {{ createError }}
          </p>
          <DialogFooter>
            <Button
              type="submit"
              :disabled="busy || scopes.length === 0"
            >
              Create token
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
