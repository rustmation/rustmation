<script setup lang="ts">
import { Check, FolderOpen } from '@lucide/vue'
import { DropdownMenuItem, DropdownMenuSeparator } from 'reka-ui'
import { onMounted, onUnmounted, shallowRef } from 'vue'
import type { RouteLocationRaw } from 'vue-router'

import { flowClient } from '@/api/client'
import type { Flow } from '@/gen/wormation/v1/flow_pb'
import FlowIcon from './FlowIcon.vue'
import { flowEditorLocation } from './breadcrumbs'

const props = defineProps<{ folderId: string; folderLocation: RouteLocationRaw; currentFlowId: string }>()
type MenuState =
  | { status: 'loading' }
  | { status: 'error' }
  | { status: 'ready'; flows: Flow[] }

const state = shallowRef<MenuState>({ status: 'loading' })
let request: AbortController | undefined

async function load() {
  request?.abort()
  const controller = new AbortController()
  request = controller
  state.value = { status: 'loading' }
  try {
    const { flows } = await flowClient.listFlows({
      filters: { folderId: props.folderId, includeSubfolders: false },
    }, { signal: controller.signal })
    if (!controller.signal.aborted) state.value = { status: 'ready', flows }
  } catch {
    if (!controller.signal.aborted) state.value = { status: 'error' }
  }
}

onMounted(load)
onUnmounted(() => request?.abort())
</script>

<template>
  <DropdownMenuItem as-child>
    <RouterLink
      :to="folderLocation"
      class="folder-menu-item"
    >
      <FolderOpen
        aria-hidden="true"
        class="size-4 shrink-0"
      />
      Open folder in Flows
    </RouterLink>
  </DropdownMenuItem>
  <DropdownMenuSeparator class="my-1 h-px bg-border" />
  <p
    v-if="state.status === 'loading'"
    role="status"
    class="px-2 py-1.5 text-muted-foreground"
  >
    Loading flows…
  </p>
  <template v-else-if="state.status === 'error'">
    <p
      role="status"
      class="px-2 py-1.5 text-muted-foreground"
    >
      Could not load flows.
    </p>
    <DropdownMenuItem
      class="folder-menu-item"
      @select.prevent="load"
    >
      Retry
    </DropdownMenuItem>
  </template>
  <p
    v-else-if="!state.flows.length"
    role="status"
    class="px-2 py-1.5 text-muted-foreground"
  >
    No flows in this folder.
  </p>
  <template v-else>
    <DropdownMenuItem
      v-for="flow in state.flows"
      :key="flow.id"
      :as-child="flow.id !== currentFlowId"
      :disabled="flow.id === currentFlowId"
      :aria-current="flow.id === currentFlowId ? 'page' : undefined"
      class="folder-menu-item"
    >
      <RouterLink
        v-if="flow.id !== currentFlowId"
        :to="flowEditorLocation(flow.id, [])"
      >
        <FlowIcon />
        <span>{{ flow.name }}</span>
      </RouterLink>
      <template v-else>
        <FlowIcon />
        <span>{{ flow.name }}</span>
        <Check
          aria-hidden="true"
          class="ms-auto size-4 shrink-0"
        />
      </template>
    </DropdownMenuItem>
  </template>
</template>

<style scoped>
@reference "../style.css";

.folder-menu-item {
  @apply flex items-center gap-2 rounded-sm px-2 py-1.5 wrap-anywhere outline-none data-highlighted:bg-accent data-disabled:text-muted-foreground;
}
</style>
