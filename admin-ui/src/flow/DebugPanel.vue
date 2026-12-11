<script setup lang="ts">
import { ScrollText, X } from '@lucide/vue'
import { ref } from 'vue'

import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'

import { type DebugEntry, formatTime } from './runview'

const props = defineProps<{
  id: string
  entries: readonly DebugEntry[]
  inspectable: ReadonlySet<string>
  emptyMessage: string
  initialTab?: 'logs' | 'trace'
}>()
const emit = defineEmits<{ inspect: [nodeId: string]; close: [] }>()
const tab = ref(props.initialTab ?? 'logs')
</script>

<template>
  <Tabs
    :id="id"
    v-model="tab"
    :aria-labelledby="`${id}-title`"
    class="flex min-w-0 flex-col gap-0 border-t bg-card"
    :class="tab === 'trace' ? 'h-[min(24rem,50dvh)]' : 'h-[min(12rem,35dvh)]'"
    @keydown.esc.stop="emit('close')"
  >
    <header class="flex shrink-0 items-center gap-2 border-b px-3 py-1 md:px-5">
      <ScrollText
        class="size-4 text-muted-foreground"
        aria-hidden="true"
      />
      <h2
        :id="`${id}-title`"
        class="text-sm font-semibold"
      >
        Debug
      </h2>
      <TabsList>
        <TabsTrigger value="logs">
          Logs
        </TabsTrigger>
        <TabsTrigger value="trace">
          Trace
        </TabsTrigger>
      </TabsList>
      <p
        class="flex-1 text-xs text-muted-foreground"
        role="status"
      >
        {{ tab === 'logs' && entries.length ? `${entries.length} ${entries.length === 1 ? 'entry' : 'entries'}` : '' }}
      </p>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Close Debug"
        title="Close Debug"
        @click="emit('close')"
      >
        <X />
      </Button>
    </header>
    <TabsContent
      class="min-h-0 overflow-auto"
      value="logs"
    >
      <ol
        v-if="entries.length"
        class="divide-y overscroll-contain"
      >
        <li
          v-for="entry in entries"
          :key="entry.nodeId"
        >
          <button
            type="button"
            class="flex w-full flex-wrap items-baseline gap-x-3 gap-y-1 px-3 py-2 text-left text-sm not-disabled:hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset outline-none disabled:text-muted-foreground md:px-5"
            :disabled="!inspectable.has(entry.nodeId)"
            :title="inspectable.has(entry.nodeId) ? 'Open node output' : 'Node is no longer on the canvas'"
            @click="emit('inspect', entry.nodeId)"
          >
            <strong class="max-w-full truncate font-medium">{{ entry.name }}</strong>
            <span class="max-w-full truncate text-xs text-muted-foreground">{{ entry.nodeId }}</span>
            <time
              :datetime="entry.finishedAt"
              class="ml-auto whitespace-nowrap text-xs text-muted-foreground tabular-nums"
            >{{ formatTime(entry.finishedAt) }}</time>
            <span class="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-foreground tabular-nums">
              {{ entry.count }} {{ entry.count === 1 ? 'item' : 'items' }}
            </span>
          </button>
        </li>
      </ol>
      <p
        v-else
        class="px-3 py-3 text-sm text-muted-foreground md:px-5"
      >
        {{ emptyMessage }}
      </p>
    </TabsContent>
    <TabsContent
      v-if="tab === 'trace'"
      class="min-h-0 overflow-auto"
      value="trace"
    >
      <slot name="trace" />
    </TabsContent>
  </Tabs>
</template>
