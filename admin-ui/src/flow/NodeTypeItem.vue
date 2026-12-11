<script setup lang="ts">
import { computed } from 'vue'

import NodeIcon from '@/components/NodeIcon.vue'
import type { NodeType } from '@/gen/rustmation/v1/flow_pb'

import { categoryStyle } from './nodeCategories'
import { type MatchRange, highlightParts } from './nodeSearch'

const props = defineProps<{ type: NodeType; ranges?: MatchRange[]; active?: boolean }>()
const parts = computed(() => highlightParts(props.type.displayName, props.ranges ?? []))
const accent = computed(() => categoryStyle(props.type.category).accent)
</script>

<template>
  <span
    class="node-type-item"
    :class="{ active }"
    :style="{ '--cat': accent }"
  >
    <span class="tile">
      <NodeIcon
        :name="type.icon"
        class="size-4"
      />
    </span>
    <span class="min-w-0 flex-1">
      <span class="flex items-center gap-1.5">
        <span class="name">
          <template
            v-for="(part, i) in parts"
            :key="i"
          >
            <mark v-if="part.match">{{ part.text }}</mark>
            <template v-else>{{ part.text }}</template>
          </template>
        </span>
        <span
          v-if="type.trigger"
          class="badge"
        >Trigger</span>
      </span>
      <span
        v-if="type.description"
        class="description"
      >{{ type.description }}</span>
    </span>
  </span>
</template>

<style scoped>
.node-type-item {
  display: flex;
  align-items: center;
  gap: 0.6rem;
  width: 100%;
  min-width: 0;
  padding: 0.4rem 0.5rem;
  border: 1px solid transparent;
  border-radius: 8px;
  text-align: left;
}
.node-type-item.active {
  border-color: var(--border);
  background: var(--accent);
}
.tile {
  display: grid;
  flex: none;
  place-items: center;
  width: 2rem;
  height: 2rem;
  border-radius: 8px;
  background: color-mix(in srgb, var(--cat) 16%, transparent);
  color: var(--cat);
}
.name {
  overflow: hidden;
  font-size: 0.85rem;
  font-weight: 500;
  line-height: 1.25;
  text-overflow: ellipsis;
  white-space: nowrap;
}
mark {
  border-radius: 2px;
  background: color-mix(in srgb, var(--primary) 22%, transparent);
  color: inherit;
}
.badge {
  flex: none;
  padding: 0 0.3rem;
  border-radius: 4px;
  background: var(--muted);
  color: var(--muted-foreground);
  font-size: 0.65rem;
  font-weight: 600;
  line-height: 1.4;
  text-transform: uppercase;
}
.description {
  display: block;
  overflow: hidden;
  color: var(--muted-foreground);
  font-size: 0.75rem;
  line-height: 1.3;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
