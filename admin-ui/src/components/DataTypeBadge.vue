<script setup lang="ts">
import { Badge } from '@/components/ui/badge'

defineProps<{ type: string }>()
</script>

<template>
  <Badge
    variant="outline"
    class="data-type"
    :data-type="type"
  >
    <slot>{{ type }}</slot>
  </Badge>
</template>

<style scoped>
.data-type {
  --type-color: var(--json-key);
  color: color-mix(in oklab, var(--type-color) 65%, var(--foreground));
  background-color: color-mix(in oklab, var(--type-color) 10%, var(--background));
  border-color: color-mix(in oklab, var(--type-color) 24%, var(--background));
}

.data-type[data-type='string'] {
  --type-color: var(--json-string);
}

.data-type:is([data-type='number'], [data-type='integer']) {
  --type-color: var(--json-number);
}

.data-type:is([data-type='boolean'], [data-type='null']) {
  --type-color: var(--json-literal);
}
</style>
