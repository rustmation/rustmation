<script lang="ts">
import type { Component } from 'vue'

export interface RowAction {
  label: string
  icon: Component
  run: () => void | Promise<void>
  disabled?: boolean
  destructive?: boolean
}
</script>

<script setup lang="ts">
import { Ellipsis } from '@lucide/vue'
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuSeparator, DropdownMenuTrigger } from 'reka-ui'

import { Button } from '@/components/ui/button'

defineProps<{ label: string; actions: RowAction[] }>()
</script>

<template>
  <DropdownMenuRoot :modal="false">
    <DropdownMenuTrigger as-child>
      <Button
        type="button"
        size="icon-sm"
        variant="ghost"
        :aria-label="label"
        :title="label"
        class="text-muted-foreground"
      >
        <Ellipsis />
      </Button>
    </DropdownMenuTrigger>
    <DropdownMenuPortal>
      <DropdownMenuContent
        align="end"
        :side-offset="4"
        :collision-padding="8"
        class="z-50 max-h-(--reka-dropdown-menu-content-available-height) min-w-40 overflow-y-auto rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md"
      >
        <template
          v-for="action in actions"
          :key="action.label"
        >
          <DropdownMenuSeparator
            v-if="action.destructive"
            class="my-1 h-px bg-border"
          />
          <DropdownMenuItem
            :class="{ 'text-destructive': action.destructive }"
            :disabled="action.disabled"
            class="flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-accent data-disabled:opacity-50 [&>svg]:size-4"
            @select="action.run()"
          >
            <component :is="action.icon" />
            {{ action.label }}
          </DropdownMenuItem>
        </template>
      </DropdownMenuContent>
    </DropdownMenuPortal>
  </DropdownMenuRoot>
</template>
