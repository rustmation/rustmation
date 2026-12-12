<script setup lang="ts">
import { create } from '@bufbuild/protobuf'
import { Filter } from '@lucide/vue'
import { computed, ref, watch } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { InternalRowFilterSchema, type InternalColumn, type InternalRowFilter } from '@/gen/wormation/v1/table_pb'
import TableValueInput from '@/tables/TableValueInput.vue'
import { controlValue, encodeValue, filterOptions, filterTakesValue, Kind, Op } from '@/tables/values'

const props = defineProps<{ column: InternalColumn; active?: InternalRowFilter }>()
const emit = defineEmits<{ apply: [filter: InternalRowFilter | undefined] }>()
const kind = computed(() => props.column.spec?.kind ?? Kind.UNSPECIFIED)
const operator = ref(Op.UNSPECIFIED)
const value = ref('')
const upper = ref('')
const error = ref('')
const expanded = ref(false)
const options = computed(() => filterOptions(kind.value))

watch(() => props.active, (active) => {
  operator.value = active?.operator ?? Op.UNSPECIFIED
  value.value = controlValue(active?.valueJson || undefined, kind.value)
  upper.value = controlValue(active?.upperJson || undefined, kind.value)
}, { immediate: true })

function apply() {
  error.value = ''
  try {
    if (operator.value === Op.UNSPECIFIED) emit('apply', undefined)
    else emit('apply', create(InternalRowFilterSchema, {
      columnId: props.column.id,
      operator: operator.value,
      valueJson: filterTakesValue(operator.value) ? encodeValue(value.value, kind.value) : '',
      upperJson: operator.value === Op.RANGE ? encodeValue(upper.value, kind.value) : '',
    }))
    expanded.value = false
  } catch (failure) {
    error.value = failure instanceof Error ? failure.message : 'Invalid filter value.'
  }
}
</script>

<template>
  <div v-if="column.spec">
    <Button
      size="icon-sm"
      type="button"
      :variant="active ? 'secondary' : 'ghost'"
      :aria-expanded="expanded"
      :aria-label="`Filter ${column.spec.name}`"
      @click="expanded = !expanded"
    >
      <Filter aria-hidden="true" />
    </Button>
    <form
      v-if="expanded"
      class="min-w-40 space-y-2 py-2"
      @submit.prevent="apply"
    >
      <SimpleSelect
        :model-value="String(operator)"
        :options="options"
        :aria-label="`Filter operator for ${column.spec.name}`"
        @update:model-value="operator = Number($event ?? 0)"
      />
      <TableValueInput
        v-if="filterTakesValue(operator)"
        v-model="value"
        :spec="column.spec"
        label="Filter value"
      />
      <TableValueInput
        v-if="operator === Op.RANGE"
        v-model="upper"
        :spec="column.spec"
        label="Upper bound"
      />
      <p
        v-if="error"
        role="alert"
        class="text-sm text-destructive"
      >
        {{ error }}
      </p>
      <Button
        size="sm"
        type="submit"
      >
        Apply filter
      </Button>
    </form>
  </div>
</template>
