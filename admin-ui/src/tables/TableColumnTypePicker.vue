<script setup lang="ts">
import { AlignLeft, Braces, Calculator, CalendarClock, CalendarDays, Check, Clock, Coins, Globe, Hash, Link2, ListOrdered, ToggleLeft, Type, type LucideIcon } from '@lucide/vue'
import { useId } from 'vue'

import { Kind, kindLabels } from '@/tables/values'

defineProps<{ disabled: boolean }>()
const model = defineModel<Kind>({ required: true })
const id = useId()

const groups = [
  {
    label: 'Text and choices',
    types: [
      { kind: Kind.VARCHAR, icon: Type, example: 'Maya Patel' },
      { kind: Kind.TEXT, icon: AlignLeft, example: 'Please call after 3 pm.' },
      { kind: Kind.BOOLEAN, icon: ToggleLeft, example: 'Yes' },
    ],
  },
  {
    label: 'Numbers and money',
    types: [
      { kind: Kind.INT, icon: Hash, example: '42' },
      { kind: Kind.BIGINT, icon: ListOrdered, example: '9223372036854775807' },
      { kind: Kind.FLOAT, icon: Calculator, example: '3.14' },
      { kind: Kind.MONEY, icon: Coins, example: '19.9900' },
    ],
  },
  {
    label: 'Dates and times',
    types: [
      { kind: Kind.DATE, icon: CalendarDays, example: '2026-03-19' },
      { kind: Kind.DATETIME, icon: CalendarClock, example: '2026-03-19T14:30:00' },
      { kind: Kind.TIMESTAMP, icon: Globe, example: '2026-03-19T14:30:00+01:00' },
      { kind: Kind.TIME, icon: Clock, example: '14:30:00' },
    ],
  },
  {
    label: 'Links and structured data',
    types: [
      { kind: Kind.LINK, icon: Link2, example: 'Customers → Maya Patel' },
      { kind: Kind.JSON, icon: Braces, example: '{"priority":"high"}' },
    ],
  },
] satisfies { label: string; types: { kind: Exclude<Kind, Kind.UNSPECIFIED>; icon: LucideIcon; example: string }[] }[]
</script>

<template>
  <div
    role="radiogroup"
    :aria-labelledby="`${id}-title`"
    class="space-y-2.5"
  >
    <h3
      :id="`${id}-title`"
      class="text-sm font-medium"
    >
      Column type
    </h3>
    <div class="grid gap-x-6 gap-y-3 sm:grid-cols-2">
      <div
        v-for="(group, index) in groups"
        :key="group.label"
        role="group"
        :aria-labelledby="`${id}-group-${index}`"
        class="min-w-0 space-y-0.5"
      >
        <h4
          :id="`${id}-group-${index}`"
          class="border-b px-1 pb-1 text-xs font-medium text-muted-foreground"
        >
          {{ group.label }}
        </h4>
        <label
          v-for="type in group.types"
          :key="type.kind"
          class="relative block"
        >
          <input
            v-model="model"
            :name="id"
            type="radio"
            :value="type.kind"
            :disabled="disabled"
            :aria-labelledby="`${id}-name-${type.kind}`"
            :aria-describedby="`${id}-example-${type.kind}`"
            class="peer absolute inset-0 m-0 size-full cursor-pointer opacity-0 disabled:cursor-default"
          >
          <span class="flex min-h-11 items-center gap-2 rounded-md border border-transparent px-2 py-1 peer-hover:bg-muted peer-checked:border-primary/40 peer-checked:bg-primary/10 peer-focus-visible:outline-2 peer-focus-visible:outline-offset-1 peer-focus-visible:outline-ring peer-disabled:opacity-70">
            <span
              class="grid size-7 shrink-0 place-items-center rounded-sm bg-muted text-muted-foreground"
              :class="{ 'bg-primary/15 text-primary-text': model === type.kind }"
            >
              <component
                :is="type.icon"
                class="size-4"
                aria-hidden="true"
              />
            </span>
            <span class="min-w-0 flex-1">
              <span
                :id="`${id}-name-${type.kind}`"
                class="block text-sm leading-5 font-medium"
              >{{ kindLabels[type.kind] }}</span>
              <span
                :id="`${id}-example-${type.kind}`"
                class="block font-mono text-xs leading-4 break-words text-muted-foreground"
              ><span class="sr-only">Example: </span>{{ type.example }}</span>
            </span>
            <Check
              class="size-4 shrink-0 text-primary-text"
              :class="{ invisible: model !== type.kind }"
              aria-hidden="true"
            />
          </span>
        </label>
      </div>
    </div>
  </div>
</template>
