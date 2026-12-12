<script setup lang="ts">
import { Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

import ConditionsField from './ConditionsField.vue'
import { type ConditionGroup, newCondition } from './operators'

type Rule = { name?: string; conditions?: ConditionGroup }
defineProps<{ inputId: string; nodeId: string; runId?: string; readonly?: boolean }>()
const model = defineModel<Rule[] | undefined>()
const rules = computed(() => model.value ?? [])

function update(i: number, patch: Partial<Rule>) {
  model.value = rules.value.map((r, j) => (j === i ? { ...r, ...patch } : r))
}
</script>

<template>
  <div class="flex flex-col items-start gap-2.5">
    <div
      v-for="(rule, i) in rules"
      :key="i"
      role="group"
      :aria-label="`Rule ${i + 1}${rule.name ? `: ${rule.name}` : ''}`"
      class="w-full rounded-md border p-2"
    >
      <div class="mb-1.5 grid grid-cols-[auto_1fr_auto] items-center gap-1.5">
        <span class="font-semibold text-muted-foreground">{{ i + 1 }}</span>
        <Input
          :model-value="rule.name ?? ''"
          :placeholder="`Rule ${i + 1}`"
          :aria-label="`Rule ${i + 1} name`"
          :readonly="readonly"
          class="h-8"
          @update:model-value="update(i, { name: String($event) })"
        />
        <Button
          v-if="!readonly"
          variant="ghost"
          size="icon-sm"
          :aria-label="`Remove rule ${i + 1}`"
          @click="model = rules.filter((_, j) => j !== i)"
        >
          <X />
        </Button>
      </div>
      <ConditionsField
        :model-value="rule.conditions"
        :input-id="`${inputId}-${i}`"
        :node-id="nodeId"
        :run-id="runId"
        :readonly="readonly"
        @update:model-value="update(i, { conditions: $event })"
      />
    </div>
    <Button
      v-if="!readonly"
      variant="ghost"
      size="sm"
      class="text-primary-text"
      @click="model = [...rules, { name: '', conditions: { combinator: 'and', conditions: [newCondition()] } }]"
    >
      <Plus /> Add rule
    </Button>
  </div>
</template>
