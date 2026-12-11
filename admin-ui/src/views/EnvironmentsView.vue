<script setup lang="ts">
import { create } from '@bufbuild/protobuf'
import { computed, onMounted, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import JsonTextarea from '@/components/JsonTextarea.vue'
import JsonView from '@/components/JsonView.vue'
import { credentialClient, errorMessage, versionClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import type { EnvironmentVariable, GitSyncJob } from '@/gen/rustmation/v1/version_pb'
import { GitConfigSchema, GitSyncDirection } from '@/gen/rustmation/v1/version_pb'
import { useAuthStore } from '@/stores/auth'
import { useFlowStore } from '@/stores/flows'

const auth = useAuthStore()
const store = useFlowStore()
const variables = ref<EnvironmentVariable[]>([])
const environment = ref('default')
const name = ref('')
const valueJson = ref('""')
const target = ref('default')
const includeVariables = ref(false)
const selection = ref<string[]>([])
const bundleFile = ref<HTMLInputElement>()
const busy = ref(false)
const git = ref(create(GitConfigSchema, { branch: 'main', environment: 'default' }))
const credentialId = computed({
  get: () => git.value.credentialId || undefined,
  set: (id: string | undefined) => { git.value.credentialId = id ?? '' },
})
const credentials = ref<{ label: string; value: string }[]>([])
const job = ref<GitSyncJob>()
const gitRunning = computed(() => job.value?.status === 'queued' || job.value?.status === 'running')

async function loadVariables() {
  variables.value = (await versionClient.listVariables({})).variables
}

async function action(work: () => Promise<void>) {
  if (busy.value) return
  busy.value = true
  try {
    await work()
  } catch (error) {
    toast.error(errorMessage(error))
  } finally {
    busy.value = false
  }
}

onMounted(() => action(async () => {
  await Promise.all([loadVariables(), store.load()])
  if (auth.administrator) {
    const [remote, list] = await Promise.all([versionClient.getGitConfig({}), credentialClient.listCredentials({})])
    git.value = remote.config ?? git.value
    job.value = remote.lastJob
    credentials.value = list.credentials.filter(({ type }) => type === 'httpBasic')
      .map(({ id, name }) => ({ label: name, value: id }))
  }
}))

function edit(variable: EnvironmentVariable) {
  environment.value = variable.environment
  name.value = variable.name
  valueJson.value = variable.valueJson
}

function saveVariable() {
  return action(async () => {
    await versionClient.setVariable({ variable: { environment: environment.value, name: name.value, valueJson: valueJson.value } })
    await loadVariables()
    toast.success('Variable saved')
  })
}

function removeVariable(variable: EnvironmentVariable) {
  return action(async () => {
    await versionClient.setVariable({ variable, remove: true })
    await loadVariables()
  })
}

function exportBundle() {
  return action(async () => {
    const { bundleJson } = await versionClient.exportBundle({
      flowIds: selection.value, environment: includeVariables.value ? environment.value : '',
    })
    const url = URL.createObjectURL(new Blob([bundleJson], { type: 'application/json' }))
    const link = document.createElement('a')
    link.href = url
    link.download = 'rustmation-bundle.json'
    link.click()
    URL.revokeObjectURL(url)
  })
}

function importBundle() {
  return action(async () => {
    const file = bundleFile.value?.files?.[0]
    if (!file) return
    if (file.size > 2 * 1024 * 1024) throw new Error('Bundles are limited to 2 MiB.')
    const { flowIds } = await versionClient.importBundle({ bundleJson: await file.text(), environment: target.value })
    if (bundleFile.value) bundleFile.value.value = ''
    await Promise.all([loadVariables(), store.load()])
    toast.success(`Imported ${flowIds.length} inactive draft(s)`)
  })
}

function saveGit() {
  return action(async () => {
    await versionClient.saveGitConfig({ config: git.value })
    toast.success('Git repository saved')
  })
}

function sync(direction: GitSyncDirection) {
  return action(async () => {
    const { jobId } = await versionClient.startGitSync({ direction })
    job.value = (await versionClient.getGitSync({ jobId })).job
  })
}

watch([() => job.value?.id, gitRunning], ([jobId, running], _, cleanup) => {
  if (!jobId || !running) return
  const controller = new AbortController()
  let timer: ReturnType<typeof setTimeout>
  async function refresh(id: string) {
    try {
      const { job: state } = await versionClient.getGitSync({ jobId: id }, { signal: controller.signal })
      if (controller.signal.aborted) return
      job.value = state
      if (gitRunning.value) timer = setTimeout(() => void refresh(id), 1000)
      else if (state?.direction === 'pull' && state.status === 'succeeded') await store.load()
    } catch (error) {
      if (!controller.signal.aborted) toast.error(errorMessage(error))
    }
  }
  timer = setTimeout(() => void refresh(jobId), 1000)
  cleanup(() => { controller.abort(); clearTimeout(timer) })
})
</script>

<template>
  <div class="h-full overflow-auto">
    <div class="mx-auto max-w-5xl space-y-8 p-6">
      <h1 class="text-2xl font-semibold">
        Environments
      </h1>
      <section class="space-y-3">
        <h2 class="text-lg font-semibold">
          Variables
        </h2>
        <p class="text-sm text-muted-foreground">
          Use $vars in expressions. Store secrets in Credentials.
        </p>
        <div class="max-w-xs space-y-2">
          <Label for="variables-environment">Environment</Label>
          <Input
            id="variables-environment"
            v-model="environment"
            required
            maxlength="64"
          />
        </div>
        <ul class="divide-y rounded border">
          <li
            v-for="variable in variables.filter((entry) => entry.environment === environment)"
            :key="variable.name"
            class="flex items-center gap-3 p-3"
          >
            <code class="font-medium">{{ variable.name }}</code>
            <JsonView
              inline
              class="min-w-0 flex-1 truncate text-sm"
              :text="variable.valueJson"
            />
            <Button
              v-if="auth.administrator"
              variant="ghost"
              size="sm"
              @click="edit(variable)"
            >
              Edit
            </Button>
            <Button
              v-if="auth.administrator"
              variant="outline"
              size="sm"
              :disabled="busy"
              @click="removeVariable(variable)"
            >
              Remove
            </Button>
          </li>
          <li
            v-if="variables.every((entry) => entry.environment !== environment)"
            class="p-3 text-sm text-muted-foreground"
          >
            No variables in this environment.
          </li>
        </ul>
        <form
          v-if="auth.administrator"
          class="space-y-3"
          @submit.prevent="saveVariable"
        >
          <div class="max-w-xs space-y-2">
            <Label for="variable-name">Variable name</Label>
            <Input
              id="variable-name"
              v-model="name"
              required
              maxlength="64"
            />
          </div>
          <div class="space-y-2">
            <Label for="variable-value">Value (JSON)</Label>
            <JsonTextarea
              id="variable-value"
              v-model="valueJson"
              required
              maxlength="4096"
              class="h-32"
            />
          </div>
          <Button
            type="submit"
            :disabled="busy"
          >
            Save variable
          </Button>
        </form>
      </section>
      <section class="space-y-3">
        <h2 class="text-lg font-semibold">
          Flow bundles
        </h2>
        <p class="text-sm text-muted-foreground">
          Export selected drafts and credential names. Leave the selection empty to export all drafts.
        </p>
        <fieldset
          v-if="store.flows.length"
          class="max-h-40 space-y-1 overflow-auto rounded border p-3"
        >
          <legend class="px-1 text-sm">
            Flows to export
          </legend>
          <label
            v-for="flow in store.flows"
            :key="flow.id"
            class="flex items-center gap-2 text-sm"
          >
            <input
              v-model="selection"
              type="checkbox"
              :value="flow.id"
            >{{ flow.name }}
          </label>
        </fieldset>
        <label class="flex items-center gap-2 text-sm">
          <input
            v-model="includeVariables"
            type="checkbox"
          > Include variables from {{ environment }}
        </label>
        <Button
          variant="outline"
          :disabled="busy"
          @click="exportBundle"
        >
          Export bundle
        </Button>
        <form
          class="flex flex-wrap items-end gap-3"
          @submit.prevent="importBundle"
        >
          <div class="space-y-2">
            <Label for="bundle-target">Target environment</Label>
            <Input
              id="bundle-target"
              v-model="target"
              required
              maxlength="64"
            />
          </div>
          <div class="space-y-2">
            <Label for="bundle-file">Bundle JSON</Label>
            <input
              id="bundle-file"
              ref="bundleFile"
              type="file"
              accept=".json,application/json"
              required
              class="block text-sm"
            >
          </div>
          <Button
            type="submit"
            :disabled="busy"
          >
            Import bundle
          </Button>
        </form>
      </section>
      <section
        v-if="auth.administrator"
        class="space-y-3"
      >
        <h2 class="text-lg font-semibold">
          Git sync
        </h2>
        <p class="text-sm text-muted-foreground">
          Push published flows. Pull remote changes into drafts. Use an HTTP Basic credential with a repository token as the password.
        </p>
        <form
          class="grid gap-3 sm:grid-cols-2"
          @submit.prevent="saveGit"
        >
          <div class="space-y-2 sm:col-span-2">
            <Label for="git-url">Repository HTTPS URL</Label>
            <Input
              id="git-url"
              v-model="git.repositoryUrl"
              type="url"
              required
            />
          </div>
          <div class="space-y-2">
            <Label for="git-branch">Branch</Label>
            <Input
              id="git-branch"
              v-model="git.branch"
              required
              maxlength="128"
            />
          </div>
          <div class="space-y-2">
            <Label for="git-credential">Repository credential</Label>
            <SimpleSelect
              id="git-credential"
              v-model="credentialId"
              :options="credentials"
              size="default"
            />
          </div>
          <div class="space-y-2">
            <Label for="git-environment">Environment for new drafts</Label>
            <Input
              id="git-environment"
              v-model="git.environment"
              required
              maxlength="64"
            />
          </div>
          <label class="flex items-center gap-2 text-sm">
            <Switch v-model="git.pushOnPublish" /> Push on publish
          </label>
          <div>
            <Button
              type="submit"
              :disabled="busy || gitRunning || !credentialId"
            >
              Save Git configuration
            </Button>
          </div>
        </form>
        <div class="flex gap-2">
          <Button
            variant="outline"
            :disabled="busy || gitRunning"
            @click="sync(GitSyncDirection.PUSH)"
          >
            Push published flows
          </Button>
          <Button
            variant="outline"
            :disabled="busy || gitRunning"
            @click="sync(GitSyncDirection.PULL)"
          >
            Pull drafts
          </Button>
        </div>
        <p
          v-if="job"
          role="status"
          class="text-sm"
        >
          {{ job.direction }}: {{ job.status }}{{ job.result ? ` — ${job.result}` : '' }}
        </p>
      </section>
    </div>
  </div>
</template>
