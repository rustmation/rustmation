<script setup lang="ts">
import { Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

import ExpressionModeField from './ExpressionModeField.vue'

defineProps<{ nodeId: string; runId?: string; readonly?: boolean }>()
type Assignment = { name: string; value: string; type?: string }
const TYPES = ['auto', 'string', 'number', 'boolean', 'json'].map((t) => ({ value: t, label: t }))

const model = defineModel<Assignment[] | undefined>()
const rows = computed(() => model.value ?? [])

function update(i: number, patch: Partial<Assignment>) {
  model.value = rows.value.map((r, j) => (j === i ? { ...r, ...patch } : r))
}
</script>

<template>
  <div class="assignments flex flex-col items-start gap-2">
    <div
      v-for="(row, i) in rows"
      :key="i"
      class="flex w-full flex-col gap-1.5 rounded-md border border-dashed p-2"
    >
      <div class="grid grid-cols-[1fr_7rem_auto] gap-1.5">
        <Input
          :model-value="row.name"
          placeholder="field.path"
          class="h-8"
          @update:model-value="update(i, { name: String($event) })"
        />
        <SimpleSelect
          :model-value="row.type ?? 'auto'"
          :options="TYPES"
          @update:model-value="update(i, { type: $event })"
        />
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Remove field"
          @click="model = rows.filter((_, j) => j !== i)"
        >
          <X />
        </Button>
      </div>
      <ExpressionModeField
        v-if="!readonly"
        :model-value="row.value"
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${nodeId}-assignment-${i}`"
        :label="row.name || `Assignment ${i + 1}`"
        placeholder="Value"
        @update:model-value="update(i, { value: String($event) })"
      />
      <template v-else>
        <Input
          :model-value="row.value"
          class="h-8 font-mono"
          readonly
        />
      </template>
    </div>
    <Button
      variant="ghost"
      size="sm"
      class="text-primary-text"
      @click="model = [...rows, { name: '', value: '', type: 'auto' }]"
    >
      <Plus /> Add field
    </Button>
  </div>
</template>
