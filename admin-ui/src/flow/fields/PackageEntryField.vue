<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { errorMessage, packageClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type { PackageEntryContract, PackageReleaseSummary } from '@/gen/wormation/v1/flow_package_pb'
import { formatPackageVersion } from '@/lib/packageVersion'

import SubflowItemMapping from './SubflowItemMapping.vue'

type Target = { release: { package: string; version: string; digest: string }; entry: string }
type Choice = { id: string; label: string; target: Target; contract: PackageEntryContract; deprecated: boolean }

const props = defineProps<{
  inputId: string; nodeId: string; runId?: string; target?: unknown; mapping?: unknown; readonly?: boolean
}>()
const emit = defineEmits<{
  'update:target': [Target]
  'update:mapping': [{ name: string; value: string }[]]
}>()
const search = ref('')
const results = ref<PackageReleaseSummary[]>([])
const pinned = ref<Choice>()
const changes = ref<{ previous: Choice; next: Choice }>()
const nextOffset = ref<number>()
const busy = ref(false)
const error = ref('')

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function readTarget(value: unknown): Target | undefined {
  if (!record(value) || typeof value.entry !== 'string' || !record(value.release)) return
  const { package: name, version, digest } = value.release
  if (typeof name !== 'string' || typeof version !== 'string' || typeof digest !== 'string') return
  return { release: { package: name, version, digest }, entry: value.entry }
}

function key({ release, entry }: Target) {
  return `${release.package}@${release.version}/${entry}:${release.digest}`
}

function choices(releases: PackageReleaseSummary[]): Choice[] {
  return releases.flatMap(({ release, entries, deprecated }) => {
    if (!release) return []
    return entries.map((contract) => {
      const target = { release: { package: release.packageName, version: release.version, digest: release.digest }, entry: contract.key }
      return {
        target, contract, deprecated, id: key(target),
        label: `${release.packageName}@${formatPackageVersion(release.version)} / ${contract.key}${deprecated ? ' (deprecated)' : ''}`,
      }
    })
  })
}

const selected = computed(() => readTarget(props.target))
const selectedKey = computed(() => selected.value && key(selected.value))
const listed = computed(() => choices(results.value))
const options = computed(() => {
  const options = listed.value.filter((choice) => !choice.deprecated || choice.id === selectedKey.value)
  const current = pinned.value
  if (current && !options.some((choice) => choice.id === current.id)) options.unshift(current)
  return options.map((choice) => ({ value: choice.id, label: choice.label }))
})
const inputSchema = computed<unknown>(() => {
  if (!pinned.value) return undefined
  try {
    return JSON.parse(pinned.value.contract.inputSchemaJson)
  } catch {
    return undefined
  }
})

watch(search, async (value, _, invalidate) => {
  if (props.readonly) return
  const controller = new AbortController()
  invalidate(() => controller.abort())
  error.value = ''
  results.value = []
  nextOffset.value = undefined
  busy.value = true
  try {
    const page = await packageClient.listPackageReleases({ search: value }, { signal: controller.signal })
    if (controller.signal.aborted) return
    results.value = page.releases
    nextOffset.value = page.nextOffset
  } catch (failure) {
    if (!controller.signal.aborted) error.value = errorMessage(failure)
  } finally {
    if (!controller.signal.aborted) busy.value = false
  }
}, { immediate: true })

watch(selectedKey, async (id, _, invalidate) => {
  const current = selected.value
  pinned.value = undefined
  if (!current || !id) return
  const controller = new AbortController()
  invalidate(() => controller.abort())
  try {
    let offset: number | undefined = 0
    while (offset !== undefined) {
      const page = await packageClient.listPackageReleases({ search: current.release.package, offset }, { signal: controller.signal })
      if (controller.signal.aborted) return
      const match = choices(page.releases).find((choice) => choice.id === id)
      if (match) {
        pinned.value = match
        return
      }
      offset = page.nextOffset
    }
  } catch (failure) {
    if (!controller.signal.aborted) error.value = errorMessage(failure)
  }
}, { immediate: true })

async function more() {
  if (nextOffset.value === undefined || busy.value) return
  const query = search.value
  busy.value = true
  try {
    const page = await packageClient.listPackageReleases({ search: query, offset: nextOffset.value })
    if (query !== search.value) return
    results.value.push(...page.releases)
    nextOffset.value = page.nextOffset
  } catch (failure) {
    if (query === search.value) error.value = errorMessage(failure)
  } finally {
    if (query === search.value) busy.value = false
  }
}

function select(id: string | undefined) {
  const choice = listed.value.find((candidate) => candidate.id === id)
  if (!choice || choice.id === selectedKey.value) return
  if (pinned.value) changes.value = { previous: pinned.value, next: choice }
  else apply(choice)
}

function apply(choice: Choice) {
  pinned.value = choice
  changes.value = undefined
  emit('update:target', choice.target)
}
</script>

<template>
  <div class="space-y-2">
    <Input
      v-if="!readonly"
      v-model="search"
      aria-label="Search installed packages"
      placeholder="Search installed packages"
      class="h-8"
    />
    <SimpleSelect
      :id="inputId"
      :model-value="selectedKey"
      :options="options"
      :disabled="readonly"
      placeholder="Select an exact package release and entry"
      @update:model-value="select"
    />
    <Button
      v-if="nextOffset !== undefined && !readonly"
      variant="ghost"
      size="sm"
      :disabled="busy"
      @click="more"
    >
      Show more releases
    </Button>
    <p
      v-if="error"
      class="text-xs text-destructive"
    >
      {{ error }}
    </p>
    <p
      v-else-if="selected && !pinned"
      class="text-xs text-muted-foreground"
    >
      Selected: {{ selected.release.package }}@{{ formatPackageVersion(selected.release.version) }} / {{ selected.entry }}.
    </p>
    <div
      v-if="changes"
      class="space-y-2 rounded-md border p-3 text-xs"
    >
      <p class="font-semibold">
        Switch to {{ changes.next.label }}?
      </p>
      <p>{{ changes.previous.contract.inputSchemaJson === changes.next.contract.inputSchemaJson ? 'The input contract has not changed.' : 'The input contract changed. Review the existing mappings.' }}</p>
      <p>{{ changes.previous.contract.outputSchemaJson === changes.next.contract.outputSchemaJson ? 'The output contract has not changed.' : 'The output contract changed. Review downstream nodes.' }}</p>
      <details>
        <summary>Compare contracts</summary>
        <p>Current input</p><pre class="overflow-auto">{{ changes.previous.contract.inputSchemaJson }}</pre>
        <p>New input</p><pre class="overflow-auto">{{ changes.next.contract.inputSchemaJson }}</pre>
        <p>Current output</p><pre class="overflow-auto">{{ changes.previous.contract.outputSchemaJson }}</pre>
        <p>New output</p><pre class="overflow-auto">{{ changes.next.contract.outputSchemaJson }}</pre>
      </details>
      <div class="flex gap-2">
        <Button
          size="sm"
          @click="apply(changes.next)"
        >
          Switch entry
        </Button>
        <Button
          size="sm"
          variant="ghost"
          @click="changes = undefined"
        >
          Cancel
        </Button>
      </div>
    </div>
    <template v-if="pinned">
      <p class="text-xs text-muted-foreground">
        {{ pinned.contract.description }}
      </p>
      <details class="text-xs">
        <summary>Output contract</summary>
        <pre class="overflow-auto">{{ pinned.contract.outputSchemaJson }}</pre>
      </details>
      <SubflowItemMapping
        :input-id="inputId"
        :node-id="nodeId"
        :run-id="runId"
        :schema="inputSchema"
        :mapping="mapping"
        :readonly="readonly"
        @update:mapping="emit('update:mapping', $event)"
      />
    </template>
  </div>
</template>
