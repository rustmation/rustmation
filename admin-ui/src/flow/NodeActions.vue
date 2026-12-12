<script setup lang="ts">
import { CircleDot, Copy, CopyPlus, Ellipsis, PanelRight, Play, Power, PowerOff, StepForward, Trash2 } from '@lucide/vue'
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
  canTest: boolean
  testPackageFlow?: boolean
  canLoadInput: boolean
  protectFromDelete: boolean
  canToggleDisabled: boolean
  nodeDisabled: boolean
  canBreak?: boolean
  breakpoint?: boolean
}>()
const emit = defineEmits<{
  'update:open': [open: boolean]
  details: []
  run: [action: 'input' | 'test']
  copy: []
  duplicate: []
  'toggle-disabled': []
  'toggle-breakpoint': []
  delete: []
}>()

const reference = computed(() => {
  const { point } = props
  return point ? { getBoundingClientRect: () => new DOMRect(point.x, point.y) } : undefined
})
const runOnlyHint = computed(() => {
  if (props.testPackageFlow) return 'Run the saved package flow from this trigger.'
  return props.canTest ? 'Run the current node.' : 'Load input before testing this node.'
})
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
            <DropdownMenuItem
              v-if="canBreak"
              :class="itemClass"
              @select="emit('toggle-breakpoint')"
            >
              <CircleDot /> {{ breakpoint ? 'Remove breakpoint' : 'Set breakpoint' }}
            </DropdownMenuItem>
            <template v-if="runnable && (canLoadInput || canTest)">
              <DropdownMenuItem
                v-if="canLoadInput"
                :class="itemClass"
                :disabled="runBusy"
                aria-label="Load input"
                aria-description="Run upstream steps and stop before this node."
                @select="emit('run', 'input')"
              >
                <StepForward class="mt-0.5 shrink-0 self-start" />
                <span>
                  Load input
                  <span class="block max-w-56 text-xs text-muted-foreground">
                    Run upstream steps and stop before this node.
                  </span>
                </span>
              </DropdownMenuItem>
              <DropdownMenuItem
                :class="itemClass"
                :disabled="runBusy || !canTest"
                :aria-label="testPackageFlow ? 'Test flow from here' : 'Test this node'"
                :aria-description="runOnlyHint"
                @select="emit('run', 'test')"
              >
                <Play class="mt-0.5 shrink-0 self-start" />
                <span>
                  {{ testPackageFlow ? 'Test flow from here' : 'Test this node' }}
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
