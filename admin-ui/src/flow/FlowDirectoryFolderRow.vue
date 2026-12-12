<script setup lang="ts">
import { ChevronRight, FolderClosed } from '@lucide/vue'

import { Button } from '@/components/ui/button'
import { TableCell, TableRow } from '@/components/ui/table'

import { directoryIndent } from './directory'

defineProps<{
  name: string
  depth: number
  expanded: boolean
  dropActive: boolean
  colspan?: number
  hint?: string
}>()
const emit = defineEmits<{ toggle: [] }>()
</script>

<template>
  <TableRow
    class="bg-muted/45 data-[drop-active=true]:bg-primary/15 data-[drop-active=true]:outline data-[drop-active=true]:-outline-offset-1 data-[drop-active=true]:outline-primary/60"
    :data-drop-active="dropActive ? true : undefined"
  >
    <slot name="leading" />
    <TableCell
      :colspan="colspan"
      :style="{ paddingInlineStart: directoryIndent(depth) }"
    >
      <div class="flex flex-wrap items-center gap-x-1.5">
        <slot name="handle" />
        <Button
          size="sm"
          variant="ghost"
          class="font-semibold"
          :aria-expanded="expanded"
          @click="emit('toggle')"
        >
          <ChevronRight :class="{ 'rotate-90': expanded }" />
          <FolderClosed class="text-muted-foreground" />
          {{ name }}
        </Button>
        <small
          v-if="hint"
          class="text-muted-foreground"
        >{{ hint }}</small>
      </div>
    </TableCell>
    <TableCell class="text-right">
      <slot name="actions" />
    </TableCell>
  </TableRow>
</template>
