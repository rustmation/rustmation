<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue'

import { errorMessage } from '@/api/client'
import FilterBuilder from '@/components/FilterBuilder.vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import type { InternalColumn } from '@/gen/wormation/v1/table_pb'
import { type GridFilters, gridFilterOperands, readGridFilters, writeGridFilters } from '@/tables/gridFilters'
import TableValueInput from '@/tables/TableValueInput.vue'
import { filterTakesValue, Op, tableFilterOptions } from '@/tables/values'

const props = defineProps<{
  columns: InternalColumn[]; active: GridFilters; column?: string
  apply: (filters: GridFilters, signal: AbortSignal) => Promise<boolean>
}>()
const emit = defineEmits<{ close: [] }>()
const specs = new Map(props.columns.flatMap(({ id, spec }) => spec ? [[id, spec]] : []))
const fields = [...specs].map(([value, spec]) => ({ value, label: spec.name }))
const tree = ref(readGridFilters(props.active, specs))
const applying = ref(false)
const error = ref('')
const abort = new AbortController()
onBeforeUnmount(() => abort.abort())

function operators(field: string) {
  const spec = specs.get(field)
  return spec ? tableFilterOptions(spec.kind) : []
}

function focusColumn(event: Event) {
  if (!props.column || !(event.target instanceof HTMLElement)) return
  const row = event.target.querySelector(`[data-filter-field="${CSS.escape(props.column)}"]`)
  const control = row?.querySelector('button[aria-label$=" field"]')
  if (control instanceof HTMLElement) {
    event.preventDefault()
    control.focus()
  }
}

async function submit() {
  if (applying.value) return
  applying.value = true
  error.value = ''
  try {
    if (await props.apply(writeGridFilters(tree.value, specs), abort.signal)) emit('close')
  } catch (failure) {
    if (!abort.signal.aborted) error.value = errorMessage(failure)
  } finally {
    applying.value = false
  }
}
</script>

<template>
  <Dialog
    :open="true"
    @update:open="(open) => { if (!open) emit('close') }"
  >
    <DialogContent
      class="max-h-[90dvh] overflow-y-auto sm:max-w-2xl"
      @open-auto-focus="focusColumn"
    >
      <DialogHeader>
        <DialogTitle>Filter rows</DialogTitle>
        <DialogDescription>Combine conditions to choose which rows appear in this table.</DialogDescription>
      </DialogHeader>
      <form
        class="space-y-4"
        @submit.prevent="submit"
      >
        <FilterBuilder
          v-model="tree"
          title="Row filters"
          empty-text="Without conditions, all rows match."
          :fields="fields"
          :operators="operators"
          :limits="{ conditions: 64, groups: 16, depth: 4 }"
          :defaults="{ field: column }"
          :readonly="applying"
        >
          <template #operands="{ condition, label, update }">
            <p
              v-if="condition.field && !specs.has(condition.field)"
              role="alert"
              class="text-xs text-destructive"
            >
              This column no longer exists. Choose another column or remove the condition.
            </p>
            <template
              v-for="spec in [specs.get(condition.field ?? '')]"
              :key="spec?.kind"
            >
              <template v-if="spec && condition.operator && filterTakesValue(Number(condition.operator))">
                <TableValueInput
                  :spec="spec"
                  :label="`${label} value`"
                  :link-label="`${label} value`"
                  :model-value="gridFilterOperands(condition).value ?? ''"
                  :disabled="applying"
                  @update:model-value="update({ ...gridFilterOperands(condition), value: $event })"
                />
                <TableValueInput
                  v-if="Number(condition.operator) === Op.RANGE"
                  :spec="spec"
                  :label="`${label} upper bound`"
                  :model-value="gridFilterOperands(condition).upper ?? ''"
                  :disabled="applying"
                  @update:model-value="update({ ...gridFilterOperands(condition), upper: $event })"
                />
              </template>
            </template>
          </template>
        </FilterBuilder>
        <p
          v-if="error"
          role="alert"
          class="text-sm text-destructive"
        >
          {{ error }}
        </p>
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            @click="emit('close')"
          >
            Cancel
          </Button>
          <Button
            type="submit"
            :disabled="applying"
          >
            {{ applying ? 'Applying…' : 'Apply filters' }}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
