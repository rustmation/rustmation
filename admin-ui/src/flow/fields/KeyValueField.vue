<script setup lang="ts">
import { Plus, X } from '@lucide/vue'
import { computed } from 'vue'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

type Pair = { name: string; value: string }
const model = defineModel<Pair[] | undefined>()
const rows = computed(() => model.value ?? [])

function update(i: number, key: keyof Pair, value: string | number) {
  model.value = rows.value.map((r, j) => (j === i ? { ...r, [key]: String(value) } : r))
}
</script>

<template>
  <div class="flex flex-col items-start gap-1.5">
    <div
      v-for="(row, i) in rows"
      :key="i"
      class="grid w-full grid-cols-[1fr_1fr_auto] gap-1.5"
    >
      <Input
        :model-value="row.name"
        placeholder="Name"
        class="h-8"
        @update:model-value="update(i, 'name', $event)"
      />
      <Input
        :model-value="row.value"
        placeholder="Value"
        class="h-8"
        @update:model-value="update(i, 'value', $event)"
      />
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Remove"
        @click="model = rows.filter((_, j) => j !== i)"
      >
        <X />
      </Button>
    </div>
    <Button
      variant="ghost"
      size="sm"
      class="text-primary-text"
      @click="model = [...rows, { name: '', value: '' }]"
    >
      <Plus /> Add
    </Button>
  </div>
</template>
