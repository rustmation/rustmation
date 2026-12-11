<script setup lang="ts">
import { onScopeDispose, ref, watch } from 'vue'

import { credentialClient, errorMessage } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

const props = defineProps<{
  inputId?: string
  credential?: string
  namespace?: string
  relation?: string
  label: string
  readonly?: boolean
}>()
const model = defineModel<string>()
const open = ref(false)
const search = ref('')
const names = ref<string[]>([])
const currentOffset = ref(0)
const nextOffset = ref<number>()
const loading = ref(false)
const message = ref('')
let request: AbortController | undefined
let activeSearch = ''

function reset() {
  request?.abort()
  open.value = false
  search.value = ''
  names.value = []
  currentOffset.value = 0
  nextOffset.value = undefined
  loading.value = false
  message.value = ''
}

watch([() => props.credential, () => props.namespace, () => props.relation], reset, { flush: 'sync' })
onScopeDispose(() => request?.abort())

function pause(signal: AbortSignal) {
  return new Promise<void>((resolve) => {
    const resume = () => {
      clearTimeout(timer)
      signal.removeEventListener('abort', resume)
      resolve()
    }
    const timer = setTimeout(resume, 500)
    if (signal.aborted) resume()
    else signal.addEventListener('abort', resume, { once: true })
  })
}

async function load(offset = 0) {
  const { credential, namespace, relation } = props
  if (!credential) return
  request?.abort()
  request = new AbortController()
  const { signal } = request
  const options = { signal, timeoutMs: 12000 }
  const deadline = Date.now() + 15000
  if (offset === 0) {
    activeSearch = search.value
    names.value = []
    nextOffset.value = undefined
  }
  open.value = true
  loading.value = true
  message.value = ''
  try {
    const { jobId } = await credentialClient.beginDatabaseCatalog({
      credentialId: credential,
      namespace,
      relation,
      search: activeSearch,
      offset,
    }, options)
    while (!signal.aborted && Date.now() < deadline) {
      const job = await credentialClient.getDatabaseCatalog({ jobId }, options)
      if (signal.aborted) return
      if (job.status === 'failed') throw new Error(job.error || 'Could not load database objects.')
      if (job.status === 'succeeded') {
        names.value = job.names
        currentOffset.value = offset
        nextOffset.value = job.nextOffset
        if (!names.value.length) message.value = 'No matching database objects.'
        return
      }
      await pause(signal)
    }
    if (!signal.aborted) throw new Error('Database lookup timed out. You can enter the name manually.')
  } catch (failure) {
    if (!signal.aborted) message.value = errorMessage(failure)
  } finally {
    if (!signal.aborted) loading.value = false
  }
}

function choose(value: string | undefined) {
  if (value !== undefined) model.value = value
  reset()
}
</script>

<template>
  <div class="grid min-w-0 gap-1">
    <div class="flex items-center gap-2">
      <Input
        :id="inputId"
        :aria-label="label"
        :model-value="model ?? ''"
        :placeholder="label"
        :disabled="readonly"
        class="h-8"
        @update:model-value="model = String($event)"
      />
      <Button
        v-if="!readonly"
        type="button"
        variant="outline"
        size="sm"
        :disabled="!credential || loading"
        :aria-label="`Browse ${label.toLowerCase()}`"
        :aria-expanded="open"
        @click="open ? reset() : load()"
      >
        {{ loading ? 'Loading…' : open ? 'Close' : 'Browse' }}
      </Button>
    </div>
    <div
      v-if="open && !readonly"
      class="grid gap-1 rounded-md border p-2"
    >
      <div class="flex items-center gap-2">
        <Input
          v-model="search"
          :aria-label="`Search ${label.toLowerCase()}`"
          placeholder="Search by name"
          maxlength="64"
          class="h-8"
          @keydown.enter.prevent.stop="load()"
        />
        <Button
          type="button"
          variant="outline"
          size="sm"
          @click="load()"
        >
          Search
        </Button>
      </div>
      <SimpleSelect
        v-if="names.length"
        :aria-label="`Choose ${label.toLowerCase()}`"
        :options="names.map((name) => ({ value: name, label: name }))"
        :placeholder="`Choose ${label.toLowerCase()}`"
        @update:model-value="choose"
      />
      <div
        v-if="currentOffset > 0 || nextOffset !== undefined"
        class="flex justify-between"
      >
        <Button
          type="button"
          variant="ghost"
          size="sm"
          :disabled="loading || currentOffset === 0"
          @click="load(Math.max(currentOffset - 50, 0))"
        >
          Previous page
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          :disabled="loading || nextOffset === undefined"
          @click="load(nextOffset)"
        >
          Next page
        </Button>
      </div>
      <p
        v-if="message"
        role="status"
        class="break-words text-xs text-muted-foreground"
      >
        {{ message }}
      </p>
    </div>
  </div>
</template>
