<script setup lang="ts">
import { ChevronDown } from '@lucide/vue'
import { PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from 'reka-ui'
import { computed, onScopeDispose, ref, watch } from 'vue'

import { credentialClient, errorMessage } from '@/api/client'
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
const selectColumn = computed(() => !!props.credential && !!props.relation && !props.readonly)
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

watch([() => props.credential, () => props.namespace, () => props.relation, () => props.readonly], reset, { flush: 'sync' })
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

function setOpen(value: boolean) {
  if (!value) {
    reset()
    return
  }
  open.value = true
  void load()
}

function choose(value: string) {
  model.value = value
  reset()
}
</script>

<template>
  <div class="grid min-w-0">
    <PopoverRoot
      :open="open"
      @update:open="setOpen"
    >
      <div class="flex items-center gap-2">
        <Input
          v-if="!selectColumn"
          :id="inputId"
          :aria-label="label"
          :model-value="model ?? ''"
          :placeholder="label"
          :disabled="readonly"
          class="h-8"
          @update:model-value="model = String($event)"
        />
        <PopoverTrigger
          v-if="!readonly"
          as-child
        >
          <Button
            :id="selectColumn ? inputId : undefined"
            type="button"
            variant="outline"
            size="sm"
            :class="selectColumn ? 'min-w-0 w-full justify-between' : ''"
            :disabled="!credential"
            :aria-label="selectColumn ? label : `Browse ${label.toLowerCase()}`"
            :aria-description="selectColumn && model ? `Selected: ${model}` : undefined"
          >
            <template v-if="selectColumn">
              <span
                class="truncate"
                :class="{ 'text-muted-foreground': !model }"
              >{{ model || 'Select column' }}</span>
              <ChevronDown aria-hidden="true" />
            </template>
            <template v-else>
              Browse
            </template>
          </Button>
        </PopoverTrigger>
      </div>
      <PopoverPortal>
        <PopoverContent
          align="start"
          :side-offset="4"
          :collision-padding="8"
          class="z-50 grid w-64 max-w-[calc(100vw-1rem)] gap-2 rounded-md border bg-popover p-2 text-popover-foreground shadow-md"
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
          <p
            v-if="loading"
            role="status"
            class="px-1 text-xs text-muted-foreground"
          >
            {{ selectColumn ? 'Loading columns…' : 'Loading…' }}
          </p>
          <ul
            v-else-if="names.length"
            :aria-label="selectColumn ? 'Columns' : 'Catalog results'"
            class="max-h-48 space-y-0.5 overflow-y-auto"
          >
            <li
              v-for="name in names"
              :key="name"
            >
              <Button
                type="button"
                :variant="name === model ? 'secondary' : 'ghost'"
                size="sm"
                class="w-full justify-start"
                :title="name"
                :aria-pressed="name === model"
                @click="choose(name)"
              >
                <span class="truncate">{{ name }}</span>
              </Button>
            </li>
          </ul>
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
          <details
            v-if="selectColumn"
            class="border-t pt-1.5"
          >
            <summary class="cursor-pointer text-xs text-muted-foreground">
              Enter column name manually
            </summary>
            <Input
              :aria-label="label"
              :model-value="model ?? ''"
              placeholder="Column name"
              class="mt-1 h-8"
              @update:model-value="model = String($event)"
              @keydown.enter.prevent.stop="reset"
            />
          </details>
        </PopoverContent>
      </PopoverPortal>
    </PopoverRoot>
  </div>
</template>
