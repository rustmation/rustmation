<script setup lang="ts">
import { Pencil, Plus, Trash2 } from '@lucide/vue'
import { computed, ref } from 'vue'

import DataTypeBadge from '@/components/DataTypeBadge.vue'
import JsonTextarea from '@/components/JsonTextarea.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'

import {
  inputFieldTypes, isInputFieldType, isTextLength, MAX_INPUT_FIELDS, MAX_TEXT_LENGTH,
  readInputSchema, writeInputSchema, type InputField,
} from './subflowInputSchema'

const props = withDefaults(defineProps<{ inputId: string; readonly?: boolean; direction?: 'input' | 'output' }>(), {
  direction: 'input',
})
const model = defineModel<unknown>()
const parsed = computed(() => readInputSchema(model.value))
const fields = computed(() => 'fields' in parsed.value ? parsed.value.fields : [])
const schemaError = computed(() => 'error' in parsed.value ? parsed.value.error : '')
const typeOptions = Object.entries(inputFieldTypes).map(([value, label]) => ({ value, label }))

const editing = ref<{ originalName?: string; field: InputField; limit: string }>()
const fieldError = ref('')
const jsonOpen = ref(false)
const jsonText = ref('')
const jsonError = ref('')
let dialogTrigger: HTMLElement | undefined

function rememberTrigger(event: MouseEvent) {
  dialogTrigger = event.currentTarget instanceof HTMLElement ? event.currentTarget : undefined
}

function restoreFocus(event: Event) {
  event.preventDefault()
  const addButton = document.getElementById(`${props.inputId}-add`)
  const trigger = dialogTrigger?.isConnected ? dialogTrigger : addButton
  trigger?.focus()
}

function openField(event: MouseEvent, field?: InputField) {
  rememberTrigger(event)
  fieldError.value = ''
  editing.value = {
    originalName: field?.name,
    field: field ? { ...field } : { name: '', type: 'string', required: false, description: '' },
    limit: String(field?.maxLength ?? ''),
  }
}

function saveField() {
  if (props.readonly || !editing.value || schemaError.value) return
  const { originalName, field, limit } = editing.value
  if (!field.name.trim()) {
    fieldError.value = 'Enter a field name.'
    return
  }
  if (field.name !== originalName && fields.value.some(({ name }) => name === field.name)) {
    fieldError.value = 'This field name is already in use.'
    return
  }
  const maxLength = field.type === 'string' && limit !== '' ? Number(limit) : undefined
  if (maxLength !== undefined && (!/^\d+$/.test(limit) || !isTextLength(maxLength))) {
    fieldError.value = `Enter a whole number from 0 to ${MAX_TEXT_LENGTH}, or leave the limit blank.`
    return
  }
  const next = { ...field, maxLength }
  model.value = writeInputSchema(originalName === undefined
    ? [...fields.value, next]
    : fields.value.map((row) => row.name === originalName ? next : row))
  editing.value = undefined
}

function removeField() {
  if (props.readonly || editing.value?.originalName === undefined || schemaError.value) return
  const name = editing.value.originalName
  model.value = writeInputSchema(fields.value.filter((field) => field.name !== name))
  editing.value = undefined
}

function openJson(event: MouseEvent) {
  rememberTrigger(event)
  jsonText.value = typeof model.value === 'string'
    ? model.value
    : JSON.stringify(model.value === undefined ? writeInputSchema([]) : model.value, null, 2)
  jsonError.value = ''
  jsonOpen.value = true
}

function saveJson() {
  if (props.readonly) return
  const result = readInputSchema(jsonText.value)
  if ('error' in result) {
    jsonError.value = result.error
    return
  }
  model.value = writeInputSchema(result.fields)
  jsonOpen.value = false
}
</script>

<template>
  <section
    class="grid min-w-0 gap-2"
    :aria-labelledby="`${inputId}-heading`"
  >
    <h3
      :id="`${inputId}-heading`"
      class="text-sm font-medium"
    >
      {{ direction === 'output' ? 'Output fields' : 'Input fields' }}
    </h3>
    <p class="text-xs text-muted-foreground">
      {{ direction === 'output' ? 'Define the fields this entry returns on each item. Other fields are allowed.' : 'Define the fields callers send on each item. Other fields are allowed.' }}
    </p>
    <p
      v-if="schemaError"
      class="text-xs text-destructive"
      role="alert"
    >
      {{ schemaError }} {{ readonly ? 'Open the JSON schema to inspect it.' : 'Open the JSON schema to fix it.' }}
    </p>
    <p
      v-else-if="!fields.length"
      class="rounded-md border border-dashed p-2 text-xs text-muted-foreground"
    >
      {{ direction === 'output' ? 'No fields defined. The result can contain any item fields.' : 'No fields defined. Callers can pass any item without mapping specific fields.' }}
    </p>
    <ul
      v-else
      class="divide-y rounded-md border"
    >
      <li
        v-for="field in fields"
        :key="field.name"
        class="flex items-start gap-2 p-2"
      >
        <div class="min-w-0 flex-1 space-y-1.5">
          <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
            <span class="break-all font-mono text-xs font-semibold">{{ field.name }}</span>
            <DataTypeBadge :type="field.type">
              {{ inputFieldTypes[field.type] }}
            </DataTypeBadge>
            <Badge
              v-if="field.required"
              variant="secondary"
            >
              Required
            </Badge>
          </div>
          <p
            v-if="field.description"
            class="border-s-2 ps-2 text-xs leading-relaxed whitespace-pre-line break-words text-muted-foreground"
          >
            {{ field.description }}
          </p>
          <p
            v-if="field.maxLength !== undefined"
            class="text-xs text-muted-foreground"
          >
            Maximum {{ field.maxLength }} characters
          </p>
        </div>
        <Button
          v-if="!readonly"
          type="button"
          size="icon-sm"
          variant="ghost"
          :aria-label="`Edit ${direction} field ${field.name}`"
          @click="openField($event, field)"
        >
          <Pencil />
        </Button>
      </li>
    </ul>
    <div class="flex flex-wrap gap-2">
      <Button
        v-if="!readonly"
        :id="`${inputId}-add`"
        type="button"
        size="sm"
        variant="outline"
        :disabled="!!schemaError || fields.length >= MAX_INPUT_FIELDS"
        @click="openField($event)"
      >
        <Plus /> Add {{ direction }} field
      </Button>
      <Button
        type="button"
        size="sm"
        variant="ghost"
        @click="openJson"
      >
        {{ readonly ? 'View JSON schema' : 'Edit JSON schema' }}
      </Button>
    </div>

    <Dialog
      :open="!!editing"
      @update:open="(open) => { if (!open) editing = undefined }"
    >
      <DialogContent
        v-if="editing"
        class="max-h-[calc(100dvh-2rem)] overflow-y-auto"
        @close-auto-focus="restoreFocus"
      >
        <DialogHeader>
          <DialogTitle>{{ editing.originalName === undefined ? 'Add' : 'Edit' }} {{ direction }} field</DialogTitle>
          <DialogDescription>
            {{ direction === 'output' ? 'Use the exact field name returned by the result node.' : 'Use the exact field name that the caller will send on each item.' }}
          </DialogDescription>
        </DialogHeader>
        <form
          class="space-y-4"
          @submit.prevent="saveField"
        >
          <label class="grid gap-1 text-sm">
            Field name
            <Input v-model="editing.field.name" />
          </label>
          <div class="grid gap-1 text-sm">
            <label :for="`${inputId}-type`">Type</label>
            <SimpleSelect
              :id="`${inputId}-type`"
              :model-value="editing.field.type"
              :options="typeOptions"
              @update:model-value="(value) => { if (editing && isInputFieldType(value)) editing.field.type = value }"
            />
          </div>
          <label class="flex items-center gap-2 text-sm">
            <input
              v-model="editing.field.required"
              type="checkbox"
              class="size-4 accent-primary"
            >
            Required on every item
          </label>
          <div class="grid gap-1 text-sm">
            <label :for="`${inputId}-description`">Description (optional)</label>
            <Input
              :id="`${inputId}-description`"
              v-model="editing.field.description"
              :aria-describedby="`${inputId}-description-hint`"
            />
            <span
              :id="`${inputId}-description-hint`"
              class="text-xs text-muted-foreground"
            >{{ direction === 'output' ? 'Shown in the entry’s output contract.' : 'Shown to people mapping this field in the calling flow.' }}</span>
          </div>
          <label
            v-if="editing.field.type === 'string'"
            class="grid gap-1 text-sm"
          >
            Maximum characters (optional)
            <Input
              v-model="editing.limit"
              inputmode="numeric"
            />
          </label>
          <p
            v-if="fieldError"
            role="alert"
            class="text-sm text-destructive"
          >
            {{ fieldError }}
          </p>
          <DialogFooter>
            <Button
              v-if="editing.originalName !== undefined"
              type="button"
              variant="ghost"
              class="text-destructive sm:me-auto"
              @click="removeField"
            >
              <Trash2 /> Remove field
            </Button>
            <Button
              type="button"
              variant="outline"
              @click="editing = undefined"
            >
              Cancel
            </Button>
            <Button type="submit">
              {{ editing.originalName === undefined ? 'Add field' : 'Save field' }}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>

    <Dialog v-model:open="jsonOpen">
      <DialogContent
        class="max-h-[calc(100dvh-2rem)] overflow-y-auto"
        @close-auto-focus="restoreFocus"
      >
        <DialogHeader>
          <DialogTitle>{{ readonly ? 'View JSON schema' : 'Edit JSON schema' }}</DialogTitle>
          <DialogDescription>This contract describes the top-level fields on each {{ direction === 'output' ? 'returned' : 'incoming' }} item.</DialogDescription>
        </DialogHeader>
        <pre
          v-if="readonly"
          class="max-h-80 overflow-auto rounded-md border p-3 text-xs"
        >{{ jsonText }}</pre>
        <form
          v-else
          class="space-y-4"
          @submit.prevent="saveJson"
        >
          <JsonTextarea
            v-model="jsonText"
            :aria-label="`${direction === 'output' ? 'Output' : 'Input'} JSON schema`"
            :aria-invalid="!!jsonError"
            class="min-h-60"
          />
          <p
            v-if="jsonError"
            role="alert"
            class="text-sm text-destructive"
          >
            {{ jsonError }}
          </p>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              @click="jsonOpen = false"
            >
              Cancel
            </Button>
            <Button type="submit">
              Apply JSON
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
