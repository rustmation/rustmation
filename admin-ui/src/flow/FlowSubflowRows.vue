<script setup lang="ts">
import { CornerDownRight } from '@lucide/vue'
import { computed, reactive, watch } from 'vue'

import { Button } from '@/components/ui/button'
import { TableCell, TableRow } from '@/components/ui/table'
import { SubflowTargetStatus } from '@/gen/wormation/v1/flow_pb'
import FlowIcon from './FlowIcon.vue'
import { flowEditorLocation } from './breadcrumbs'
import { folderPath, type SubflowPage } from './directory'

const props = defineProps<{
  ancestors: readonly string[]
  indent: number
  selectionColumn: boolean
  pages: ReadonlyMap<string, SubflowPage>
  load: (id: string, offset?: number) => Promise<void>
}>()
const source = computed(() => props.ancestors.at(-1) ?? '')
const page = computed(() => props.pages.get(source.value))
const expanded = reactive(new Set<string>())
const targetStates = {
  [SubflowTargetStatus.UNSPECIFIED]: 'Unavailable sub-flow',
  [SubflowTargetStatus.AVAILABLE]: '',
  [SubflowTargetStatus.UNAVAILABLE]: 'Unavailable sub-flow',
  [SubflowTargetStatus.UNPUBLISHED]: 'Not published',
  [SubflowTargetStatus.MISSING_TRIGGER]: 'Missing Sub-flow trigger',
}
watch([source, () => props.pages], ([id]) => {
  if (id && !page.value) void props.load(id)
}, { immediate: true })

function toggle(id: string) {
  if (!expanded.delete(id)) expanded.add(id)
}
</script>

<template>
  <template
    v-for="(row, index) in page?.rows ?? []"
    :key="row.id || index"
  >
    <TableRow class="bg-muted/25">
      <TableCell v-if="selectionColumn" />
      <TableCell
        :colspan="5"
        :style="{ paddingInlineStart: `${Math.min(indent, 12) * 1.15 + 0.6}rem` }"
      >
        <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
          <CornerDownRight
            aria-hidden="true"
            class="size-4 shrink-0 text-muted-foreground"
          />
          <RouterLink
            v-if="row.id"
            :to="flowEditorLocation(row.id, ancestors)"
            class="inline-flex items-center gap-1.5 font-medium text-primary-text hover:underline"
          >
            <FlowIcon />
            {{ row.name }}
          </RouterLink>
          <span v-else>Unavailable sub-flow</span>
          <span
            v-if="row.id && row.folderPath.length"
            class="text-xs text-muted-foreground"
          >{{ folderPath(row.folderPath) }}</span>
          <span
            v-if="row.callSites > 1"
            class="text-xs text-muted-foreground"
          >{{ row.callSites }} call sites</span>
          <span
            v-if="row.id && targetStates[row.status]"
            class="text-xs text-muted-foreground"
          >{{ targetStates[row.status] }}</span>
          <span
            v-if="row.id && ancestors.includes(row.id)"
            class="text-xs text-muted-foreground"
          >Circular reference</span>
          <span
            v-else-if="row.subflowCount && ancestors.length >= 10"
            class="text-xs text-muted-foreground"
          >Open this flow to see more calls</span>
          <Button
            v-else-if="row.id && row.subflowCount"
            size="sm"
            variant="ghost"
            :aria-label="`Sub-flows called by ${row.name}`"
            :aria-expanded="expanded.has(row.id)"
            @click="toggle(row.id)"
          >
            {{ row.subflowCount }} {{ row.subflowCount === 1 ? 'sub-flow' : 'sub-flows' }}
          </Button>
        </div>
      </TableCell>
    </TableRow>
    <FlowSubflowRows
      v-if="row.id && row.subflowCount && ancestors.length < 10 && !ancestors.includes(row.id) && expanded.has(row.id)"
      :ancestors="[...ancestors, row.id]"
      :indent="indent + 1"
      :selection-column="selectionColumn"
      :pages="pages"
      :load="load"
    />
  </template>
  <TableRow v-if="!page || page.loading || page.error || page.nextOffset !== undefined || page.rows.length === 0">
    <TableCell v-if="selectionColumn" />
    <TableCell
      :colspan="5"
      :style="{ paddingInlineStart: `${Math.min(indent, 12) * 1.15 + 0.6}rem` }"
      class="text-sm text-muted-foreground"
    >
      <span
        v-if="!page || page.loading"
        role="status"
      >Loading sub-flows…</span>
      <template v-else-if="page.error">
        {{ page.error }}
        <Button
          size="sm"
          variant="ghost"
          @click="load(source, page.nextOffset)"
        >
          Retry
        </Button>
      </template>
      <Button
        v-else-if="page.nextOffset !== undefined"
        size="sm"
        variant="ghost"
        @click="load(source, page.nextOffset)"
      >
        Show more sub-flows
      </Button>
      <span v-else>No sub-flow calls in this version.</span>
    </TableCell>
  </TableRow>
</template>
