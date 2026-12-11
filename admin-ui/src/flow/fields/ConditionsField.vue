<script setup lang="ts">
import { Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import SegmentedControl from '@/components/SegmentedControl.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

import { type Condition, type ConditionGroup, OPERATORS, isUnary, newCondition } from './operators'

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
      <Input
        :model-value="c.left"
        placeholder="{{ $json.field }}"
        class="h-8 font-mono"
        @update:model-value="update(i, { left: String($event) })"
      />
      <div class="grid grid-cols-[auto_1fr_auto] gap-1.5">
        <div class="w-36">
          <SimpleSelect
            :model-value="c.operator"
            :options="OPERATORS"
            @update:model-value="update(i, { operator: $event ?? 'equals' })"
          />
        </div>
        <Input
          v-if="!isUnary(c.operator)"
          :model-value="c.right"
          placeholder="value"
          class="h-8 font-mono"
          @update:model-value="update(i, { right: String($event) })"
        />
        <span v-else />
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Remove condition"
          @click="set({ conditions: conditions.filter((_, j) => j !== i) })"
        >
          <X />
        </Button>
      </div>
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
