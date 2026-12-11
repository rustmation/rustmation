<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { credentialClient, errorMessage, importClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import type { Credential } from '@/gen/rustmation/v1/credential_pb'
import type { ImportCredential, ImportN8nResponse } from '@/gen/rustmation/v1/import_pb'

const open = defineModel<boolean>('open', { required: true })
const emit = defineEmits<{ imported: [id: string] }>()
const workflow = ref('')
const report = ref<ImportN8nResponse>()
const credentials = ref<Credential[]>([])
const selected = ref<Record<string, string>>({})
const error = ref('')
const busy = ref(false)
const ready = computed(() => report.value && report.value.credentials.every(
  (item) => !item.required || selected.value[key(item)],
))

function key(item: ImportCredential) {
  return `${item.nodeId}:${item.field}`
}

function options(item: ImportCredential) {
  return credentials.value
    .filter((credential) => item.allowedTypes.includes(credential.type))
    .map((credential) => ({ value: credential.id, label: credential.name }))
}

watch(open, (value) => {
  if (!value) {
    workflow.value = ''
    report.value = undefined
    selected.value = {}
    error.value = ''
  }
})

async function load(event: Event) {
  const target = event.target
  if (!(target instanceof HTMLInputElement)) return
  const file = target.files?.[0]
  if (!file) return
  busy.value = true
  error.value = ''
  report.value = undefined
  selected.value = {}
  try {
    if (file.size > 2 * 1024 * 1024) throw new Error('n8n import is limited to 2 MiB')
    workflow.value = await file.text()
    report.value = await importClient.importN8n({ workflowJson: workflow.value })
    if (report.value.credentials.length) {
      credentials.value = (await credentialClient.listCredentials({})).credentials
    }
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}

async function save() {
  if (!ready.value || busy.value) return
  busy.value = true
  error.value = ''
  try {
    const mapped = Object.fromEntries(Object.entries(selected.value).filter(([, value]) => value))
    const { flow } = await importClient.importN8n({ workflowJson: workflow.value, credentials: mapped, save: true })
    if (!flow?.id) throw new Error('Import did not return a flow')
    open.value = false
    emit('imported', flow.id)
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
      <DialogHeader>
        <DialogTitle>Import n8n workflow (experimental)</DialogTitle>
        <DialogDescription>
          Node and expression support varies. Review the conversion report, map credentials, and test the draft before publishing.
        </DialogDescription>
      </DialogHeader>
      <Input
        type="file"
        accept=".json,application/json"
        aria-label="n8n workflow file"
        :disabled="busy"
        @change="load"
      />
      <Alert
        v-if="error"
        variant="destructive"
      >
        <AlertDescription>{{ error }}</AlertDescription>
      </Alert>
      <div
        v-if="report"
        class="space-y-4"
      >
        <h3 class="font-semibold">
          {{ report.flow?.name }}
        </h3>
        <div
          v-if="report.issues.length || report.validationError"
          class="rounded-md border p-3 text-sm"
        >
          <p
            v-for="issue in report.issues"
            :key="issue"
          >
            {{ issue }}
          </p>
          <p v-if="report.validationError">
            Preview validation: {{ report.validationError }}
          </p>
        </div>
        <div
          v-if="report.credentials.length"
          class="space-y-2"
        >
          <h4 class="text-sm font-semibold">
            Map credentials
          </h4>
          <div
            v-for="item in report.credentials"
            :key="key(item)"
            class="grid gap-1"
          >
            <label
              class="text-sm"
              :for="`n8n-${key(item)}`"
            >{{ item.name || item.sourceType }}{{ item.required ? ' (required)' : '' }}</label>
            <SimpleSelect
              :id="`n8n-${key(item)}`"
              :model-value="selected[key(item)]"
              :options="options(item)"
              :placeholder="options(item).length ? 'Select credential' : 'No matching credential'"
              @update:model-value="selected[key(item)] = $event ?? ''"
            />
          </div>
        </div>
        <ul class="max-h-60 divide-y overflow-y-auto rounded-md border">
          <li
            v-for="node in report.nodes"
            :key="node.nodeId"
            class="space-y-1 px-3 py-2 text-sm"
          >
            <div class="flex items-center justify-between gap-2">
              <span class="font-medium">{{ node.name }}</span>
              <Badge variant="outline">
                {{ node.status }}
              </Badge>
            </div>
            <p
              v-for="(issue, index) in node.issues"
              :key="index"
              class="text-muted-foreground"
            >
              {{ issue }}
            </p>
          </li>
        </ul>
      </div>
      <DialogFooter>
        <Button
          type="button"
          variant="outline"
          :disabled="busy"
          @click="open = false"
        >
          Cancel
        </Button>
        <Button
          type="button"
          :disabled="!ready || busy"
          @click="save"
        >
          Save imported draft
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
