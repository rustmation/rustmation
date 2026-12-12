<script setup lang="ts">
import { Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import SegmentedControl from '@/components/SegmentedControl.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

import ExpressionModeField from './ExpressionModeField.vue'
import { type Condition, type ConditionGroup, OPERATORS, isUnary, newCondition } from './operators'

defineProps<{ inputId: string; nodeId: string; runId?: string; readonly?: boolean }>()
const model = defineModel<ConditionGroup | undefined>()
const conditions = computed(() => model.value?.conditions ?? [])
const combinator = computed(() => model.value?.combinator ?? 'and')

function set(patch: Partial<ConditionGroup>) {
  model.value = { combinator: combinator.value, conditions: conditions.value, ...patch }
}

function update(i: number, patch: Partial<Condition>) {
  set({ conditions: conditions.value.map((c, j) => (j === i ? { ...c, ...patch } : c)) })
}
</script>

<template>
  <div class="flex flex-col items-start gap-2">
    <SegmentedControl
      v-if="conditions.length > 1"
      :model-value="combinator"
      :options="[
        { label: 'All (AND)', value: 'and' },
        { label: 'Any (OR)', value: 'or' },
      ]"
      @update:model-value="set({ combinator: $event as 'and' | 'or' })"
    />
    <div
      v-for="(c, i) in conditions"
      :key="i"
      class="condition flex w-full flex-col gap-1.5 rounded-md border border-dashed p-2"
    >
      <ExpressionModeField
        v-if="!readonly"
        :model-value="c.left"
        :node-id="nodeId"
        :run-id="runId"
        :input-id="`${inputId}-${i}-left`"
        :label="`Condition ${i + 1} left value`"
        placeholder="Left value"
        @update:model-value="update(i, { left: String($event) })"
      />
      <Input
        v-else
        :model-value="c.left"
        class="h-8 font-mono"
        readonly
      />
      <div class="flex items-center justify-between gap-1.5">
        <div class="w-36">
          <SimpleSelect
            :aria-label="`Condition ${i + 1} operator`"
            :model-value="c.operator"
            :options="OPERATORS"
            @update:model-value="update(i, { operator: $event ?? 'equals' })"
          />
        </div>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Remove condition"
          @click="set({ conditions: conditions.filter((_, j) => j !== i) })"
        >
          <X />
        </Button>
      </div>
      <template v-if="!isUnary(c.operator)">
        <ExpressionModeField
          v-if="!readonly"
          :model-value="c.right"
          :node-id="nodeId"
          :run-id="runId"
          :input-id="`${inputId}-${i}-right`"
          :label="`Condition ${i + 1} right value`"
          placeholder="Right value"
          @update:model-value="update(i, { right: String($event) })"
        />
        <Input
          v-else
          :model-value="c.right"
          class="h-8 font-mono"
          readonly
        />
      </template>
    </div>
    <Button
      variant="ghost"
      size="sm"
      class="text-primary-text"
      @click="set({ conditions: [...conditions, newCondition()] })"
    >
      <Plus /> Add condition
    </Button>
  </div>
</template>
