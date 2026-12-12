<script setup lang="ts">
import { ChevronDown, ChevronRight, Ellipsis, FolderClosed } from '@lucide/vue'
import { useMediaQuery } from '@vueuse/core'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuSub, DropdownMenuSubContent, DropdownMenuSubTrigger, DropdownMenuTrigger } from 'reka-ui'
import { computed, shallowRef, watch } from 'vue'
import { useRoute, type RouteLocationRaw } from 'vue-router'

import { flowClient } from '@/api/client'
import { Button } from '@/components/ui/button'
import type { FlowFolder } from '@/gen/wormation/v1/flow_pb'
import FlowFolderMenuItems from './FlowFolderMenuItems.vue'
import { flowBreadcrumbTrail, flowEditorLocation } from './breadcrumbs'

type Breadcrumb = { kind: 'flow' | 'folder'; id: string; name: string; to: RouteLocationRaw }
const menuClass = 'z-50 max-h-(--reka-dropdown-menu-content-available-height) w-max min-w-40 max-w-[calc(100vw-1rem)] overflow-y-auto rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md'

const props = withDefaults(defineProps<{
  id: string
  name: string
  folderId?: string
  folders?: readonly FlowFolder[]
}>(), { folderId: '', folders: () => [] })
const route = useRoute()
const wide = useMediaQuery('(min-width: 48rem)')
const ancestors = shallowRef<{ id: string; name: string }[]>([])
const callerLinks = computed<Breadcrumb[]>(() => {
  const ids = ancestors.value.map(({ id }) => id)
  return ancestors.value.map(({ id, name }, index) => ({
    kind: 'flow', id, name, to: flowEditorLocation(id, ids.slice(0, index)),
  }))
})
const folderLinks = computed<Breadcrumb[]>(() => {
  const byId = new Map(props.folders.map((folder) => [folder.id, folder]))
  const links: Breadcrumb[] = []
  for (let folder = byId.get(props.folderId); folder; folder = byId.get(folder.parentId)) {
    links.push({
      kind: 'folder',
      id: folder.id,
      name: folder.name,
      to: { name: 'flows', query: { view: 'folders', folder: folder.id } },
    })
  }
  return links.reverse()
})
const collapse = computed(() => {
  // Keep the immediate caller and the current folder visible, even on narrow screens.
  const narrowLimit = callerLinks.value.length && folderLinks.value.length ? 2 : 1
  const limit = wide.value ? 3 : narrowLimit
  return callerLinks.value.length + folderLinks.value.length > limit
})
const hiddenLinks = computed(() => collapse.value ? [...callerLinks.value.slice(0, -1), ...folderLinks.value.slice(0, -1)] : [])
const visibleLinks = computed(() => collapse.value
  ? [...callerLinks.value.slice(-1), ...folderLinks.value.slice(-1)]
  : [...callerLinks.value, ...folderLinks.value])
const menuLabel = computed(() => {
  if (hiddenLinks.value.every((link) => link.kind === 'flow')) return 'Show ancestor flows'
  if (hiddenLinks.value.every((link) => link.kind === 'folder')) return 'Show parent folders'
  return 'Show ancestor flows and parent folders'
})

watch([() => route.query.via, () => props.id], async ([via, id], _, onCleanup) => {
  ancestors.value = []
  const trail = flowBreadcrumbTrail(via, id)
  if (!trail.length) return

  const controller = new AbortController()
  onCleanup(() => controller.abort())
  const results = await Promise.all(trail.map(async (ancestorId) => {
    try {
      const { flow } = await flowClient.getFlow({ id: ancestorId }, { signal: controller.signal })
      if (flow) return { id: ancestorId, name: flow.name.trim() || 'Untitled flow' }
    } catch {
      // The trail can outlive a flow or the current user's access to it.
    }
  }))
  if (!controller.signal.aborted) ancestors.value = results.filter((result) => result !== undefined)
}, { immediate: true })
</script>

<template>
  <nav
    aria-label="Flow breadcrumbs"
    class="min-w-0 px-3 py-1 md:px-5"
  >
    <ol class="flex min-h-7 min-w-0 items-center gap-1 text-sm text-muted-foreground">
      <li class="shrink-0">
        <RouterLink
          :to="{ name: 'flows' }"
          class="breadcrumb-link"
        >Flows</RouterLink>
      </li>
      <li
        v-if="hiddenLinks.length"
        class="flex shrink-0 items-center gap-1"
      >
        <ChevronRight
          aria-hidden="true"
          class="size-3.5"
        />
        <DropdownMenuRoot :modal="false">
          <DropdownMenuTrigger as-child>
            <Button
              type="button"
              size="icon-xs"
              variant="ghost"
              :aria-label="menuLabel"
            >
              <Ellipsis />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuPortal>
            <DropdownMenuContent
              align="start"
              :side-offset="4"
              :collision-padding="8"
              :class="menuClass"
            >
              <template
                v-for="link in hiddenLinks"
                :key="`${link.kind}:${link.id}`"
              >
                <DropdownMenuSub v-if="link.kind === 'folder'">
                  <DropdownMenuSubTrigger class="flex items-center justify-between gap-2 rounded-sm px-2 py-1.5 wrap-anywhere outline-none data-highlighted:bg-accent data-[state=open]:bg-accent">
                    {{ link.name }}
                    <ChevronRight
                      aria-hidden="true"
                      class="size-3.5 shrink-0"
                    />
                  </DropdownMenuSubTrigger>
                  <DropdownMenuPortal>
                    <DropdownMenuSubContent
                      :side-offset="4"
                      :collision-padding="8"
                      :class="menuClass"
                    >
                      <FlowFolderMenuItems
                        :folder-id="link.id"
                        :folder-location="link.to"
                        :current-flow-id="id"
                      />
                    </DropdownMenuSubContent>
                  </DropdownMenuPortal>
                </DropdownMenuSub>
                <DropdownMenuItem
                  v-else
                  as-child
                >
                  <RouterLink
                    :to="link.to"
                    class="block rounded-sm px-2 py-1.5 wrap-anywhere outline-none data-highlighted:bg-accent"
                  >{{ link.name }}</RouterLink>
                </DropdownMenuItem>
              </template>
            </DropdownMenuContent>
          </DropdownMenuPortal>
        </DropdownMenuRoot>
      </li>
      <li
        v-for="link in visibleLinks"
        :key="`${link.kind}:${link.id}`"
        class="flex min-w-0 items-center gap-1"
      >
        <ChevronRight
          aria-hidden="true"
          class="size-3.5 shrink-0"
        />
        <RouterLink
          :to="link.to"
          :title="link.name"
          class="breadcrumb-link flex min-w-0 max-w-[24vw] items-center gap-1 md:max-w-44"
        >
          <FolderClosed
            v-if="link.kind === 'folder'"
            aria-hidden="true"
            class="size-3.5 shrink-0"
          />
          <span class="truncate">{{ link.name }}</span>
        </RouterLink>
        <DropdownMenuRoot
          v-if="link.kind === 'folder'"
          :modal="false"
        >
          <DropdownMenuTrigger as-child>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              :aria-label="`Show flows in ${link.name}`"
              :title="`Show flows in ${link.name}`"
              class="-ms-1"
            >
              <ChevronDown aria-hidden="true" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuPortal>
            <DropdownMenuContent
              align="start"
              :side-offset="4"
              :collision-padding="8"
              :class="menuClass"
            >
              <FlowFolderMenuItems
                :folder-id="link.id"
                :folder-location="link.to"
                :current-flow-id="id"
              />
            </DropdownMenuContent>
          </DropdownMenuPortal>
        </DropdownMenuRoot>
      </li>
      <li class="flex min-w-0 items-center gap-1">
        <ChevronRight
          aria-hidden="true"
          class="size-3.5 shrink-0"
        />
        <span
          aria-current="page"
          :title="name"
          class="truncate font-medium text-foreground"
        >{{ name }}</span>
      </li>
    </ol>
  </nav>
</template>

<style scoped>
@reference "../style.css";

.breadcrumb-link {
  @apply rounded-sm px-1 hover:text-foreground hover:underline focus-visible:outline-2 focus-visible:outline-ring;
}
</style>
