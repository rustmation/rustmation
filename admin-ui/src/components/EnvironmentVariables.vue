<script setup lang="ts">
import { Check, Database, Plus, Search } from '@lucide/vue'
import { computed, onScopeDispose, ref, useId, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { toast } from 'vue-sonner'

import { errorMessage, versionClient } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import JsonTextarea from '@/components/JsonTextarea.vue'
import JsonView from '@/components/JsonView.vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useConfirm } from '@/composables/useConfirm'
import type { EnvironmentVariable } from '@/gen/wormation/v1/version_pb'
import { useAuthStore } from '@/stores/auth'
import { useEnvironmentStore } from '@/stores/environments'

const props = defineProps<{ editable?: boolean }>()
const auth = useAuthStore()
const store = useEnvironmentStore()
const route = useRoute()
const router = useRouter()
const confirm = useConfirm()
const id = useId()
const search = ref('')
const revision = ref(0)
const busy = ref(false)
const saveError = ref('')
const tenant = computed(() => store.tenantId)
const canEdit = computed(() => props.editable && auth.administrator && !!tenant.value)
const environment = computed(() => {
  const requested = route.query.environment
  if (requested === undefined) return 'default'
  return typeof requested === 'string' ? requested : ''
})
const available = computed(() => store.catalog.status === 'ready' && store.catalog.names.includes(environment.value))
const names = computed(() => {
  const filter = search.value.trim().toLowerCase()
  return store.catalog.status === 'ready'
    ? store.catalog.names.filter((name) => name.toLowerCase().includes(filter))
    : []
})

type VariableList =
  | { status: 'idle' | 'loading' }
  | { status: 'ready'; rows: EnvironmentVariable[] }
  | { status: 'error'; message: string }

type Draft =
  | { kind: 'environment'; name: string }
  | { kind: 'add' | 'edit'; name: string; valueJson: string }

const variables = ref<VariableList>({ status: 'idle' })
const editor = ref<Draft>()
let disposed = false
onScopeDispose(() => { disposed = true })

watch(tenant, () => store.load(true), { immediate: true })
watch([tenant, environment], () => { editor.value = undefined }, { flush: 'sync' })
watch([tenant, environment, available, revision], async ([tenantId, name, exists], _, cleanup) => {
  if (!tenantId || !exists) {
    variables.value = { status: 'idle' }
    return
  }
  const controller = new AbortController()
  const { signal } = controller
  cleanup(() => controller.abort())
  variables.value = { status: 'loading' }
  try {
    const result = await versionClient.listVariables({ environment: name }, { signal })
    if (!signal.aborted) variables.value = { status: 'ready', rows: result.variables }
  } catch (failure) {
    if (!signal.aborted) variables.value = { status: 'error', message: errorMessage(failure) }
  }
}, { immediate: true })

function reloadVariables() {
  revision.value += 1
}

function choose(name: string) {
  return router.push({ query: { ...route.query, environment: name } })
}

function begin(draft: Draft) {
  saveError.value = ''
  editor.value = draft
}

function close(open: boolean) {
  if (!open && !busy.value) editor.value = undefined
}

async function save() {
  const draft = editor.value
  const tenantId = tenant.value
  const name = environment.value
  if (!draft || !tenantId || !canEdit.value || busy.value) return

  saveError.value = ''
  if (!/^[a-zA-Z_][a-zA-Z0-9_-]{0,63}$/.test(draft.name)) {
    saveError.value = 'Use up to 64 letters, digits, underscores or hyphens, starting with a letter or underscore.'
    return
  }

  busy.value = true
  try {
    if (draft.kind === 'environment') {
      await versionClient.createEnvironment({ name: draft.name })
      if (disposed || tenantId !== tenant.value) return
      const refresh = store.load(true)
      if (editor.value === draft) {
        editor.value = undefined
        search.value = ''
        await choose(draft.name)
      }
      await refresh
      if (!disposed && tenantId === tenant.value) toast.success('Environment created')
    } else {
      await versionClient.setVariable({
        variable: { environment: name, name: draft.name, valueJson: draft.valueJson },
        createOnly: draft.kind === 'add',
      })
      if (disposed || tenantId !== tenant.value) return
      if (editor.value === draft) editor.value = undefined
      if (environment.value === name) reloadVariables()
      toast.success('Variable saved')
    }
  } catch (failure) {
    if (editor.value === draft) saveError.value = errorMessage(failure)
  } finally {
    busy.value = false
  }
}

async function remove(variable: EnvironmentVariable) {
  const tenantId = tenant.value
  if (busy.value || !canEdit.value) return
  const confirmed = await confirm({
    title: 'Remove variable?',
    message: `Remove ${variable.name} from ${variable.environment}? Future runs will no longer receive this value.`,
    confirmLabel: 'Remove variable',
    destructive: true,
  })
  if (!confirmed || disposed || busy.value || !canEdit.value
      || tenantId !== tenant.value || environment.value !== variable.environment) return
  busy.value = true
  try {
    await versionClient.setVariable({ variable: { environment: variable.environment, name: variable.name }, remove: true })
    if (disposed || tenantId !== tenant.value) return
    if (environment.value === variable.environment) reloadVariables()
    toast.success('Variable removed')
  } catch (failure) {
    if (!disposed && tenantId === tenant.value) notifyError('Could not remove the variable', { error: failure })
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="grid overflow-hidden rounded-lg border md:grid-cols-[minmax(12rem,1fr)_minmax(0,3fr)]">
    <aside class="min-w-0 space-y-3 border-b bg-muted/35 p-3 md:border-r md:border-b-0">
      <div class="flex items-center justify-between gap-2">
        <h2 class="flex items-center gap-2 text-sm font-medium">
          <Database class="size-4 text-muted-foreground" /> Environments
        </h2>
        <Button
          v-if="canEdit"
          size="icon-sm"
          variant="outline"
          aria-label="New environment"
          title="New environment"
          :disabled="busy"
          @click="begin({ kind: 'environment', name: '' })"
        >
          <Plus />
        </Button>
      </div>
      <div class="relative">
        <Search class="pointer-events-none absolute start-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
        <Input
          v-model="search"
          type="search"
          class="bg-background ps-8"
          aria-label="Search environments"
          placeholder="Search environments"
        />
      </div>
      <div
        v-if="store.catalog.status === 'error'"
        class="space-y-2"
      >
        <p
          class="text-sm text-destructive"
          role="alert"
        >
          Could not load environments. {{ store.catalog.message }}
        </p>
        <Button
          variant="outline"
          size="sm"
          @click="store.load()"
        >
          Retry
        </Button>
      </div>
      <p
        v-else-if="store.catalog.status !== 'ready'"
        class="text-sm text-muted-foreground"
        role="status"
      >
        Loading environments…
      </p>
      <p
        v-else-if="!names.length"
        class="text-sm text-muted-foreground"
      >
        No matching environments.
      </p>
      <nav
        v-else
        aria-label="Environments"
        class="max-h-64 space-y-0.5 overflow-auto p-0.5 md:max-h-[28rem]"
      >
        <RouterLink
          v-for="name in names"
          :key="name"
          v-slot="{ href, navigate }"
          :to="{ query: { ...route.query, environment: name } }"
          custom
        >
          <a
            :href="href"
            :aria-current="environment === name ? 'page' : undefined"
            class="flex items-center justify-between gap-2 rounded-md border-s-2 px-2.5 py-2 text-sm outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
            :class="environment === name ? 'border-primary bg-accent font-medium' : 'border-transparent'"
            @click="navigate"
          >
            <span class="min-w-0 wrap-anywhere">{{ name }}</span>
            <Check
              v-if="environment === name"
              class="size-4 shrink-0 text-primary-text"
            />
          </a>
        </RouterLink>
      </nav>
    </aside>

    <section
      class="min-w-0 px-4 py-4 sm:px-5"
      :aria-labelledby="`${id}-environment`"
    >
      <header class="mb-4 flex flex-wrap items-start justify-between gap-2">
        <div class="min-w-0">
          <h2
            :id="`${id}-environment`"
            class="text-lg font-semibold wrap-anywhere"
          >
            {{ environment || 'Environment' }}
          </h2>
          <p
            v-if="variables.status === 'ready'"
            class="mt-0.5 text-sm text-muted-foreground"
          >
            {{ variables.rows.length }} {{ variables.rows.length === 1 ? 'variable' : 'variables' }}
          </p>
        </div>
        <template v-if="available">
          <Button
            v-if="canEdit"
            size="sm"
            variant="outline"
            :disabled="busy || variables.status !== 'ready'"
            @click="begin({ kind: 'add', name: '', valueJson: '&quot;&quot;' })"
          >
            <Plus /> Add variable
          </Button>
          <slot
            name="actions"
            :environment="environment"
          />
        </template>
      </header>
      <p
        v-if="!available && store.catalog.status === 'ready'"
        class="text-sm text-muted-foreground"
      >
        This environment is unavailable. Choose an environment from the list.
      </p>
      <p
        v-else-if="variables.status === 'loading'"
        class="text-sm text-muted-foreground"
        role="status"
      >
        Loading variables…
      </p>
      <div
        v-else-if="variables.status === 'error'"
        class="flex flex-wrap items-center gap-2"
      >
        <p
          class="text-sm text-destructive"
          role="alert"
        >
          Could not load variables. {{ variables.message }}
        </p>
        <Button
          variant="outline"
          size="sm"
          @click="reloadVariables"
        >
          Retry
        </Button>
      </div>
      <template v-else-if="variables.status === 'ready'">
        <p
          v-if="!variables.rows.length"
          class="rounded-md border border-dashed p-4 text-sm text-muted-foreground"
        >
          No variables in this environment.
        </p>
        <div
          v-else
          class="overflow-x-auto rounded-md border"
        >
          <table class="w-full text-start text-sm">
            <thead class="border-b bg-muted/50 text-muted-foreground">
              <tr>
                <th
                  scope="col"
                  class="px-3 py-2 text-start font-medium"
                >
                  Name
                </th>
                <th
                  scope="col"
                  class="w-full px-3 py-2 text-start font-medium"
                >
                  Value
                </th>
                <th
                  v-if="canEdit"
                  scope="col"
                  class="px-3 py-2"
                >
                  <span class="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody class="divide-y">
              <tr
                v-for="variable in variables.rows"
                :key="variable.name"
              >
                <th
                  scope="row"
                  class="min-w-24 px-3 py-2 text-start font-medium wrap-anywhere"
                >
                  <code>{{ variable.name }}</code>
                </th>
                <td class="px-3 py-2 wrap-anywhere">
                  <JsonView
                    inline
                    class="whitespace-pre-wrap"
                    :text="variable.valueJson"
                  />
                </td>
                <td
                  v-if="canEdit"
                  class="px-2 py-1"
                >
                  <div class="flex flex-wrap justify-end gap-1">
                    <Button
                      size="sm"
                      variant="ghost"
                      :disabled="busy"
                      :aria-label="`Edit ${variable.name}`"
                      @click="begin({ kind: 'edit', name: variable.name, valueJson: variable.valueJson })"
                    >
                      Edit
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      :disabled="busy"
                      :aria-label="`Remove ${variable.name}`"
                      @click="remove(variable)"
                    >
                      Remove
                    </Button>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </template>
    </section>
  </div>

  <Dialog
    :open="!!editor"
    @update:open="close"
  >
    <DialogContent :show-close-button="!busy">
      <template v-if="editor">
        <DialogHeader>
          <DialogTitle>{{ editor.kind === 'environment' ? 'New environment' : editor.kind === 'add' ? 'Add variable' : 'Edit variable' }}</DialogTitle>
          <DialogDescription>
            {{ editor.kind === 'environment' ? 'Variables can be added after the environment is created.' : `Non-secret variable for ${environment}. Enter a JSON value, using quotes for strings.` }}
          </DialogDescription>
        </DialogHeader>
        <form @submit.prevent="save">
          <fieldset
            class="space-y-4"
            :disabled="busy"
          >
            <div class="space-y-2">
              <Label :for="`${id}-name`">{{ editor.kind === 'environment' ? 'Environment name' : 'Variable name' }}</Label>
              <Input
                :id="`${id}-name`"
                v-model="editor.name"
                required
                maxlength="64"
                :readonly="editor.kind === 'edit'"
                autocomplete="off"
                spellcheck="false"
              />
            </div>
            <div
              v-if="editor.kind !== 'environment'"
              class="space-y-2"
            >
              <Label :for="`${id}-json`">Value (JSON)</Label>
              <JsonTextarea
                :id="`${id}-json`"
                v-model="editor.valueJson"
                required
              />
            </div>
            <p
              v-if="saveError"
              role="alert"
              class="text-sm text-destructive"
            >
              {{ saveError }}
            </p>
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                @click="close(false)"
              >
                Cancel
              </Button>
              <Button type="submit">
                {{ editor.kind === 'environment' ? 'Create environment' : 'Save variable' }}
              </Button>
            </DialogFooter>
          </fieldset>
        </form>
      </template>
    </DialogContent>
  </Dialog>
</template>
