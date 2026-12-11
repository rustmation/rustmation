<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, versionClient } from '@/api/client'
import JsonTextarea from '@/components/JsonTextarea.vue'
import JsonView from '@/components/JsonView.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import type { EnvironmentVariable } from '@/gen/rustmation/v1/version_pb'

defineProps<{ editable?: boolean }>()
const environment = defineModel<string>({ required: true })
const variables = ref<EnvironmentVariable[]>([])
const name = ref('')
const valueJson = ref('""')
const loading = ref(true)
const busy = ref(false)
const loadError = ref('')
const matching = computed(() => variables.value.filter((entry) => entry.environment === environment.value))
const names = computed(() => [...new Set(['default', ...variables.value.map((entry) => entry.environment)])])
let request: AbortController | undefined
let disposed = false

watch(environment, () => {
  name.value = ''
  valueJson.value = '""'
})

async function load() {
  if (disposed) return
  request?.abort()
  request = new AbortController()
  const { signal } = request
  loading.value = true
  loadError.value = ''
  try {
    const result = await versionClient.listVariables({}, { signal })
    if (!signal.aborted) variables.value = result.variables
  } catch (error) {
    if (!signal.aborted) loadError.value = errorMessage(error)
  } finally {
    if (!signal.aborted) loading.value = false
  }
}

onMounted(load)
onUnmounted(() => {
  disposed = true
  request?.abort()
})
defineExpose({ load })

function edit(variable: EnvironmentVariable) {
  name.value = variable.name
  valueJson.value = variable.valueJson
}

async function change(variable: Pick<EnvironmentVariable, 'environment' | 'name' | 'valueJson'>, remove = false) {
  if (busy.value) return
  busy.value = true
  try {
    await versionClient.setVariable({ variable, remove })
    toast.success(remove ? 'Variable removed' : 'Variable saved')
    if (remove && name.value === variable.name) {
      name.value = ''
      valueJson.value = '""'
    }
    await load()
  } catch (error) {
    toast.error(errorMessage(error))
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="space-y-3">
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div class="w-full max-w-xs space-y-2">
        <Label for="variables-environment">Environment</Label>
        <Input
          id="variables-environment"
          v-model="environment"
          list="variable-environments"
          maxlength="64"
          :disabled="busy"
        />
        <datalist id="variable-environments">
          <option
            v-for="entry in names"
            :key="entry"
            :value="entry"
          />
        </datalist>
      </div>
      <slot name="actions" />
    </div>
    <p
      v-if="loading"
      class="text-sm text-muted-foreground"
      role="status"
    >
      Loading variables…
    </p>
    <div
      v-else-if="loadError"
      class="flex flex-wrap items-center gap-3"
    >
      <p
        class="text-sm text-destructive"
        role="alert"
      >
        Could not load variables. {{ loadError }}
      </p>
      <Button
        variant="outline"
        size="sm"
        @click="load"
      >
        Retry
      </Button>
    </div>
    <ul
      v-else
      class="divide-y rounded-md border"
    >
      <li
        v-for="variable in matching"
        :key="variable.name"
        class="flex flex-wrap items-center gap-2 p-3 sm:flex-nowrap"
      >
        <code class="min-w-0 max-w-full font-medium wrap-anywhere">{{ variable.name }}</code>
        <JsonView
          inline
          class="min-w-24 flex-1 truncate text-sm"
          :text="variable.valueJson"
        />
        <template v-if="editable">
          <Button
            variant="ghost"
            size="sm"
            :disabled="busy"
            :aria-label="`Edit ${variable.name}`"
            @click="edit(variable)"
          >
            Edit
          </Button>
          <Button
            variant="outline"
            size="sm"
            :disabled="busy"
            :aria-label="`Remove ${variable.name}`"
            @click="change(variable, true)"
          >
            Remove
          </Button>
        </template>
      </li>
      <li
        v-if="!matching.length"
        class="p-3 text-sm text-muted-foreground"
      >
        {{ environment ? 'No variables in this environment.' : 'Enter an environment name to look up its variables.' }}
      </li>
    </ul>
    <form
      v-if="editable"
      @submit.prevent="change({ environment, name, valueJson })"
    >
      <fieldset
        :disabled="!environment || busy"
        class="space-y-3"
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
        <Button type="submit">
          Save variable
        </Button>
      </fieldset>
    </form>
  </div>
</template>
