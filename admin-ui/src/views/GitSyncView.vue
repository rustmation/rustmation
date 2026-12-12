<script setup lang="ts">
import { create } from '@bufbuild/protobuf'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import { credentialClient, errorMessage, versionClient } from '@/api/client'
import EnvironmentSelect from '@/components/EnvironmentSelect.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { GitConfigSchema, GitSyncDirection, GitSyncJobSchema, type GitSyncJob } from '@/gen/wormation/v1/version_pb'
import { notifyError } from '@/lib/errorNotifications'
import { useFlowStore } from '@/stores/flows'

const store = useFlowStore()
const lifetime = new AbortController()
const git = ref(create(GitConfigSchema, { branch: 'main', environment: 'default' }))
const credentialId = computed({
  get: () => git.value.credentialId || undefined,
  set: (id: string | undefined) => { git.value.credentialId = id ?? '' },
})
const credentials = ref<{ label: string; value: string }[]>([])
const job = ref<GitSyncJob>()
const running = computed(() => job.value?.status === 'queued' || job.value?.status === 'running')
const configured = ref(false)
const loading = ref(true)
const busy = ref(false)
const loadError = ref('')
const statusError = ref('')

async function load() {
  const { signal } = lifetime
  loading.value = true
  loadError.value = ''
  try {
    const [remote, list] = await Promise.all([
      versionClient.getGitConfig({}, { signal }),
      credentialClient.listCredentials({}, { signal }),
    ])
    if (signal.aborted) return
    git.value = remote.config ?? git.value
    configured.value = !!remote.config
    job.value = remote.lastJob
    credentials.value = list.credentials.filter(({ type }) => type === 'httpBasic')
      .map(({ id, name }) => ({ label: name, value: id }))
  } catch (error) {
    if (!signal.aborted) loadError.value = errorMessage(error)
  } finally {
    loading.value = false
  }
}

onMounted(load)
onUnmounted(() => lifetime.abort())

async function action(title: string, work: () => Promise<void>) {
  if (busy.value || running.value) return
  busy.value = true
  try {
    await work()
  } catch (error) {
    if (!lifetime.signal.aborted) notifyError(title, { error })
  } finally {
    busy.value = false
  }
}

function save() {
  return action('Could not save the Git repository settings', async () => {
    await versionClient.saveGitConfig({ config: git.value })
    if (lifetime.signal.aborted) return
    configured.value = true
    toast.success('Git repository saved')
  })
}

function sync(direction: GitSyncDirection) {
  return action(direction === GitSyncDirection.PUSH ? 'Could not start the Git push' : 'Could not start the Git pull', async () => {
    const { jobId } = await versionClient.startGitSync({ direction })
    if (lifetime.signal.aborted) return
    job.value = create(GitSyncJobSchema, {
      id: jobId, direction: direction === GitSyncDirection.PUSH ? 'push' : 'pull', status: 'queued',
    })
  })
}

watch([() => job.value?.id, running], ([jobId, active], _, cleanup) => {
  if (!jobId || !active) return
  const controller = new AbortController()
  const { signal } = controller
  let timer: ReturnType<typeof setTimeout>
  statusError.value = ''

  async function refresh(id: string) {
    try {
      const { job: state } = await versionClient.getGitSync({ jobId: id }, { signal })
      if (signal.aborted) return
      if (!state) throw new Error('Git sync did not return a job status.')
      statusError.value = ''
      job.value = state
      if (running.value) timer = setTimeout(() => void refresh(id), 1000)
      else if (state.direction === 'pull' && state.status === 'succeeded') {
        void store.load().catch((error: unknown) => {
          if (!lifetime.signal.aborted) notifyError('Could not reload flows after pulling from Git', { error })
        })
      }
    } catch (error) {
      if (signal.aborted) return
      statusError.value = errorMessage(error)
      timer = setTimeout(() => void refresh(id), 3000)
    }
  }

  timer = setTimeout(() => void refresh(jobId), 1000)
  cleanup(() => {
    controller.abort()
    clearTimeout(timer)
  })
})
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-6 p-5">
    <header>
      <h1 class="text-2xl font-semibold">
        Git sync
      </h1>
      <p class="mt-1 text-sm text-muted-foreground">
        Push published flows to this tenant's repository or pull remote changes into drafts.
      </p>
    </header>
    <p
      v-if="loading"
      class="text-sm text-muted-foreground"
      role="status"
    >
      Loading Git configuration…
    </p>
    <div
      v-else-if="loadError"
      class="space-y-3"
    >
      <p
        class="text-sm text-destructive"
        role="alert"
      >
        Could not load Git configuration. {{ loadError }}
      </p>
      <Button
        variant="outline"
        size="sm"
        @click="load"
      >
        Retry
      </Button>
    </div>
    <template v-else>
      <section class="rounded-lg border">
        <div class="space-y-1 border-b bg-muted/40 p-4">
          <h2 class="font-semibold">
            Repository
          </h2>
          <p class="text-sm text-muted-foreground">
            Use an HTTP Basic credential for the repository origin, with a repository token as the password.
          </p>
        </div>
        <form @submit.prevent="save">
          <fieldset
            :disabled="busy || running"
            class="grid gap-4 p-4 sm:grid-cols-2"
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
                :disabled="busy || running"
                size="default"
              />
              <p
                v-if="!credentials.length"
                class="text-xs text-muted-foreground"
              >
                Add an HTTP Basic credential under
                <RouterLink
                  to="/credentials"
                  class="text-primary-text underline underline-offset-2"
                >Credentials</RouterLink>.
              </p>
            </div>
            <div class="space-y-2">
              <Label for="git-environment">Environment for new drafts</Label>
              <EnvironmentSelect
                id="git-environment"
                v-model="git.environment"
                :disabled="busy || running"
              />
            </div>
            <div class="flex items-center gap-2 self-end pb-2">
              <Switch
                id="git-push-on-publish"
                v-model="git.pushOnPublish"
                :disabled="busy || running"
              />
              <Label for="git-push-on-publish">Push on publish</Label>
            </div>
            <div>
              <Button
                type="submit"
                :disabled="!credentialId"
              >
                Save Git configuration
              </Button>
            </div>
          </fieldset>
        </form>
      </section>
      <section class="space-y-3">
        <h2 class="text-lg font-semibold">
          Sync now
        </h2>
        <p
          v-if="!configured"
          class="text-sm text-muted-foreground"
        >
          Save a repository configuration to start a sync.
        </p>
        <div class="flex flex-wrap gap-2">
          <Button
            variant="outline"
            :disabled="!configured || busy || running"
            @click="sync(GitSyncDirection.PUSH)"
          >
            Push published flows
          </Button>
          <Button
            variant="outline"
            :disabled="!configured || busy || running"
            @click="sync(GitSyncDirection.PULL)"
          >
            Pull drafts
          </Button>
        </div>
        <p
          v-if="job"
          role="status"
          class="text-sm wrap-anywhere"
        >
          Last sync ({{ job.direction }}): {{ job.status }}{{ job.result ? ` — ${job.result}` : '' }}
        </p>
        <p
          v-if="statusError"
          role="alert"
          class="text-sm text-destructive"
        >
          Could not refresh sync status. Retrying… {{ statusError }}
        </p>
      </section>
    </template>
  </section>
</template>
