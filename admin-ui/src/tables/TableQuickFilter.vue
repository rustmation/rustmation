<script setup lang="ts">
import { create } from '@bufbuild/protobuf'
import { Filter } from '@lucide/vue'
import { PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from 'reka-ui'
import { computed, ref, watch } from 'vue'

import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { InternalRowFilterSchema, type InternalColumn, type InternalRowFilter } from '@/gen/wormation/v1/table_pb'
import TableValueInput from '@/tables/TableValueInput.vue'
import { controlValue, encodeValue, filterTakesValue, Kind, Op, tableFilterOptions } from '@/tables/values'

const props = defineProps<{ column: InternalColumn; active?: InternalRowFilter; disabled?: boolean }>()
const emit = defineEmits<{ apply: [filter: InternalRowFilter | undefined] }>()
const kind = computed(() => props.column.spec?.kind ?? Kind.UNSPECIFIED)
const operator = ref(Op.UNSPECIFIED)
const value = ref('')
const upper = ref('')
const error = ref('')
const expanded = ref(false)
const options = computed(() => [{ value: String(Op.UNSPECIFIED), label: 'No filter' }, ...tableFilterOptions(kind.value)])

watch(() => props.active, (active) => {
  operator.value = active?.operator ?? Op.UNSPECIFIED
  value.value = controlValue(active?.valueJson || undefined, kind.value)
  upper.value = controlValue(active?.upperJson || undefined, kind.value)
}, { immediate: true })

function apply() {
  error.value = ''
  try {
    if (kind.value === Kind.BOOLEAN && operator.value === Op.EQUAL && !value.value) {
      throw new Error('Choose yes or no.')
    }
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
  <PopoverRoot
    v-if="column.spec"
    v-model:open="expanded"
  >
    <PopoverTrigger as-child>
      <Button
        size="icon"
        variant="ghost"
        class="size-7"
        :class="active ? 'bg-primary/15 text-primary-text' : 'text-muted-foreground'"
        :disabled="disabled"
        :aria-label="`Filter ${column.spec.name}`"
        :title="`Filter ${column.spec.name}`"
      >
        <Filter aria-hidden="true" />
      </Button>
    </PopoverTrigger>
    <PopoverPortal>
      <PopoverContent
        align="end"
        :side-offset="6"
        :collision-padding="8"
        class="z-40 w-64 max-w-[calc(100vw-1rem)] rounded-md border bg-popover p-3 text-popover-foreground shadow-lg"
        :aria-label="`Filter ${column.spec.name}`"
      >
        <form
          class="space-y-2.5"
          @submit.prevent="apply"
        >
          <p class="truncate text-sm font-medium">
            Filter {{ column.spec.name }}
          </p>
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
      </PopoverContent>
    </PopoverPortal>
  </PopoverRoot>
</template>
