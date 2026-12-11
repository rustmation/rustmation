<script setup lang="ts">
import { Copy, CopyPlus, Ellipsis, PanelRight, Play, Power, PowerOff, StepForward, Trash2 } from '@lucide/vue'
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuPortal,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from 'reka-ui'
import { computed } from 'vue'

import { Button } from '@/components/ui/button'

const props = defineProps<{
  open: boolean
  point: { x: number; y: number } | undefined
  readonly: boolean
  runnable: boolean
  runBusy: boolean
  canReuseRun: boolean
  protectFromDelete: boolean
  canToggleDisabled: boolean
  nodeDisabled: boolean
}>()
const emit = defineEmits<{
  'update:open': [open: boolean]
  details: []
  run: [reuse: boolean]
  copy: []
  duplicate: []
  'toggle-disabled': []
  delete: []
}>()

const reference = computed(() => {
  const { point } = props
  return point ? { getBoundingClientRect: () => new DOMRect(point.x, point.y) } : undefined
})
const runOnlyHint = computed(() => props.canReuseRun
  ? 'Uses input from the completed run.'
  : 'Run through this node first to save its input.')
const itemClass = 'flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-accent data-disabled:opacity-50 [&>svg]:size-4'
</script>

<template>
  <div
    class="nodrag nopan absolute right-0.5 top-0.5"
    @click.stop
    @dblclick.stop
    @keydown.enter.space.up.down.left.right.stop
  >
    <DropdownMenuRoot
      :open="open"
      @update:open="emit('update:open', $event)"
    >
      <DropdownMenuTrigger as-child>
        <Button
          variant="ghost"
          size="icon-sm"
          class="text-muted-foreground opacity-0 group-hover/canvas-node:opacity-100 group-focus-within/canvas-node:opacity-100 in-[.vue-flow__node:focus-visible]:opacity-100 data-[state=open]:opacity-100 [@media(any-pointer:coarse)]:opacity-100"
          aria-label="Node actions"
          title="Node actions"
        >
          <Ellipsis />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuPortal>
        <DropdownMenuContent
          :reference="reference"
          :side-offset="4"
          :collision-padding="8"
          :align="point ? 'start' : 'end'"
          class="z-50 max-h-(--reka-dropdown-menu-content-available-height) min-w-40 overflow-y-auto rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md"
        >
          <DropdownMenuItem
            :class="itemClass"
            @select="emit('details')"
          >
            <PanelRight /> Open details
          </DropdownMenuItem>
          <template v-if="!readonly">
            <template v-if="runnable">
              <DropdownMenuItem
                :class="itemClass"
                :disabled="runBusy"
                aria-label="Run through this node"
                aria-description="Starts at the trigger and stops after this node."
                @select="emit('run', false)"
              >
                <Play class="mt-0.5 shrink-0 self-start" />
                <span>
                  Run through this node
                  <span class="block max-w-56 text-xs text-muted-foreground">
                    Starts at the trigger and stops after this node.
                  </span>
                </span>
              </DropdownMenuItem>
              <DropdownMenuItem
                :class="itemClass"
                :disabled="runBusy || !canReuseRun"
                aria-label="Run only this node"
                :aria-description="runOnlyHint"
                @select="emit('run', true)"
              >
                <StepForward class="mt-0.5 shrink-0 self-start" />
                <span>
                  Run only this node
                  <span class="block max-w-56 text-xs text-muted-foreground">{{ runOnlyHint }}</span>
                </span>
              </DropdownMenuItem>
              <DropdownMenuSeparator class="my-1 h-px bg-border" />
            </template>
            <DropdownMenuItem
              :class="itemClass"
              @select="emit('copy')"
            >
              <Copy /> Copy node
            </DropdownMenuItem>
            <DropdownMenuItem
              :class="itemClass"
              @select="emit('duplicate')"
            >
              <CopyPlus /> Duplicate node
            </DropdownMenuItem>
            <DropdownMenuItem
              v-if="canToggleDisabled"
              :class="itemClass"
              @select="emit('toggle-disabled')"
            >
              <component :is="nodeDisabled ? Power : PowerOff" />
              {{ nodeDisabled ? 'Enable node' : 'Disable node' }}
            </DropdownMenuItem>
            <DropdownMenuSeparator class="my-1 h-px bg-border" />
            <DropdownMenuItem
              :class="[itemClass, 'text-destructive']"
              :disabled="protectFromDelete"
              :aria-description="protectFromDelete ? 'A flow needs at least one trigger.' : undefined"
              @select="emit('delete')"
            >
              <Trash2 /> Delete node
            </DropdownMenuItem>
            <p
              v-if="protectFromDelete"
              class="px-2 pb-1.5 pl-8 text-xs text-muted-foreground"
            >
              A flow needs at least one trigger.
            </p>
          </template>
        </DropdownMenuContent>
      </DropdownMenuPortal>
    </DropdownMenuRoot>
  </div>
</template>
