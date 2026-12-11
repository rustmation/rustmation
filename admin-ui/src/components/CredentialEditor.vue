<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { credentialClient, errorMessage } from '@/api/client'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import type { Credential, CredentialType } from '@/gen/rustmation/v1/credential_pb'

import SimpleSelect from './SimpleSelect.vue'

const props = defineProps<{ credential?: Credential; allowedTypes?: readonly string[] }>()
const open = defineModel<boolean>('open', { required: true })
const emit = defineEmits<{ saved: [credential: Credential] }>()
const types = ref<CredentialType[]>([])
const name = ref('')
const typeId = ref<string>()
const values = ref<Record<string, string>>({})
const externalFields = ref<Record<string, string>>({})
const sources = ref<Record<string, 'sealed' | 'external'>>({})
const error = ref('')
const loading = ref(false)
const saving = ref(false)
const fixedFields = new Set([
  'origin', 'baseUrl', 'authorizationUrl', 'tokenUrl', 'clientId', 'scope',
  'host', 'port', 'database', 'tls', 'bucket', 'fingerprint',
])
const mqttVersions = ['3.1', '3.1.1', '5.0'].map((version) => ({ value: version, label: version }))

const available = computed(() => types.value.filter((type) => !props.allowedTypes || props.allowedTypes.includes(type.type)))
const options = computed(() => available.value.map((type) => ({ value: type.type, label: type.displayName })))
const selected = computed(() => available.value.find((type) => type.type === typeId.value))
const replacingSecrets = computed(() => props.credential?.encryptionKeyMismatch ?? false)
const sourceOptions = [
  { value: 'sealed', label: 'Stored in Rustmation' },
  { value: 'external', label: 'External secret alias' },
]
const editableFields = computed(() => selected.value?.fields.filter((field) => !replacingSecrets.value || field.secret))

watch(open, async (visible, _, cleanup) => {
  if (!visible) {
    values.value = {}
    return
  }
  const controller = new AbortController()
  cleanup(() => controller.abort())
  name.value = props.credential?.name ?? ''
  typeId.value = props.credential?.type
  values.value = { ...props.credential?.publicMeta }
  externalFields.value = { ...props.credential?.externalFields }
  sources.value = {}
  for (const field of Object.keys(externalFields.value)) sources.value[field] = 'external'
  error.value = ''
  loading.value = true
  try {
    const list = await credentialClient.listCredentialTypes({}, { signal: controller.signal })
    if (controller.signal.aborted) return
    types.value = list.types
    if (!typeId.value && available.value.length === 1) typeId.value = available.value[0]?.type
  } catch (err) {
    if (!controller.signal.aborted) error.value = errorMessage(err)
  } finally {
    if (!controller.signal.aborted) loading.value = false
  }
})

function chooseType(type: string | undefined) {
  values.value = {}
  externalFields.value = {}
  sources.value = {}
  typeId.value = type
}

function changeSource(field: string, value?: string) {
  if (value !== 'sealed' && value !== 'external') return
  sources.value[field] = value
  values.value[field] = ''
}

async function submit() {
  if (!selected.value || saving.value) return
  saving.value = true
  error.value = ''
  try {
    const fields = Object.fromEntries((editableFields.value ?? []).flatMap((field) => {
      if (props.credential && fixedFields.has(field.name)) return []
      if (sources.value[field.name] === 'external') return []
      const value = values.value[field.name]
      if (props.credential && field.name === 'protocolVersion'
        && (value ?? '3.1.1') === (props.credential.publicMeta[field.name] ?? '3.1.1')) return []
      return value === undefined ? [] : [[field.name, value]]
    }))
    const references = Object.fromEntries(Object.entries(externalFields.value)
      .filter(([field, alias]) => sources.value[field] === 'external' && alias !== props.credential?.externalFields[field]))
    const payload = { name: name.value.trim(), fields, externalFields: references }
    const credential = props.credential
    const response = credential
      ? await credentialClient.updateCredential(replacingSecrets.value
        ? { id: credential.id, fields, replaceSecretsAt: credential.updatedAt }
        : { id: credential.id, ...payload })
      : await credentialClient.createCredential({ type: selected.value.type, ...payload })
    if (!response.credential) throw new Error('The server did not return the saved credential.')
    open.value = false
    emit('saved', response.credential)
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent>
      <DialogHeader>
        <DialogTitle>{{ replacingSecrets ? 'Re-enter credential secrets' : credential ? 'Edit credential' : 'New credential' }}</DialogTitle>
        <DialogDescription v-if="replacingSecrets">
          {{ credential?.name }} was saved under a different encryption key. If the original key is unavailable,
          replace the saved secrets here. Existing flow references and connection settings stay the same.
        </DialogDescription>
        <DialogDescription v-else>
          Secret values are write-only.
        </DialogDescription>
      </DialogHeader>
      <form
        class="grid max-h-[65vh] gap-3 overflow-y-auto pe-1"
        @submit.prevent="submit"
      >
        <Alert
          v-if="error"
          variant="destructive"
        >
          <AlertDescription>{{ error }}</AlertDescription>
        </Alert>
        <p
          v-if="replacingSecrets"
          class="text-sm text-muted-foreground"
        >
          All previous secrets will be replaced. Leave optional fields blank only if they are no longer needed.
          <template v-if="typeId === 'oauth2AuthorizationCode'">
            Authorize this credential again after saving.
          </template>
        </p>
        <label
          v-if="!replacingSecrets"
          class="grid gap-1 text-sm font-medium"
        >
          Name
          <Input
            v-model="name"
            required
            maxlength="200"
          />
        </label>
        <div
          v-if="!replacingSecrets"
          class="grid gap-1"
        >
          <label
            for="credential-editor-type"
            class="text-sm font-medium"
          >Type</label>
          <SimpleSelect
            id="credential-editor-type"
            :model-value="typeId"
            :options="options"
            :disabled="loading || !!credential"
            @update:model-value="chooseType"
          />
        </div>
        <div
          v-for="field in editableFields"
          :key="field.name"
          class="grid gap-1 text-sm font-medium"
        >
          <label :for="`credential-${field.name}`">{{ field.label }}</label>
          <SimpleSelect
            v-if="field.secret && selected?.supportsExternalFields && !replacingSecrets"
            :aria-label="`${field.label} source`"
            :model-value="sources[field.name] ?? 'sealed'"
            :options="sourceOptions"
            @update:model-value="changeSource(field.name, $event)"
          />
          <template v-if="sources[field.name] === 'external'">
            <Input
              :id="`credential-${field.name}`"
              :model-value="externalFields[field.name] ?? ''"
              :disabled="replacingSecrets"
              required
              autocomplete="off"
              placeholder="Alias configured by your deployment operator"
              maxlength="100"
              pattern="[A-Za-z0-9_\-]+"
              @update:model-value="externalFields[field.name] = String($event)"
            />
          </template>
          <SimpleSelect
            v-else-if="field.name === 'protocolVersion'"
            :id="`credential-${field.name}`"
            :model-value="values[field.name] ?? '3.1.1'"
            :options="mqttVersions"
            @update:model-value="values[field.name] = $event ?? '3.1.1'"
          />
          <Input
            v-else
            :id="`credential-${field.name}`"
            :model-value="values[field.name] ?? ''"
            :type="field.secret ? 'password' : 'text'"
            :autocomplete="field.secret ? 'new-password' : 'off'"
            :required="!!credential?.externalFields[field.name] || (field.required && (replacingSecrets || !credential || !field.secret))"
            :disabled="!!credential && fixedFields.has(field.name)"
            :placeholder="credential && field.secret && !replacingSecrets ? 'Leave blank to keep current value' : undefined"
            @update:model-value="values[field.name] = String($event)"
          />
          <span
            v-if="field.name === 'fingerprint' && !values[field.name]"
            class="text-xs font-normal text-muted-foreground"
          >
            {{ credential ? 'Use Test in Credentials to verify and trust the server key.' : 'Leave blank to verify and trust the server key during a connection test.' }}
          </span>
          <span
            v-else-if="field.name === 'testPath'"
            class="text-xs font-normal text-muted-foreground"
          >
            Use a read-only endpoint that requires authentication, such as /api/v1/me. Leave blank to test /.
          </span>
          <span
            v-else-if="field.name === 'tls' && typeId === 'mqtt'"
            class="text-xs font-normal text-muted-foreground"
          >
            A blank value uses verified TLS, even on port 1883. For a plain TCP listener, set this to <code>disable</code> when creating the credential.
          </span>
        </div>
        <DialogFooter>
          <Button
            type="button"
            variant="ghost"
            :disabled="saving"
            @click="open = false"
          >
            Cancel
          </Button>
          <Button
            type="submit"
            :disabled="!selected || loading || saving"
          >
            {{ saving ? 'Saving…' : replacingSecrets ? 'Replace secrets' : 'Save credential' }}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
