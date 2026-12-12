<script setup lang="ts">
import { clone, create } from '@bufbuild/protobuf'
import { computed, ref, useId, watch } from 'vue'

import { errorMessage, flowClient } from '@/api/client'
import SubflowInputSchemaField from '@/flow/fields/SubflowInputSchemaField.vue'
import { readInputSchema } from '@/flow/fields/subflowInputSchema'
import { groupBy } from '@/flow/directory'
import type { Flow } from '@/gen/wormation/v1/flow_pb'
import { PackageDraftEntrySchema, type PackageDraftEntry, type PackageMember } from '@/gen/wormation/v1/flow_package_pb'

import SimpleSelect from './SimpleSelect.vue'
import { Button } from './ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from './ui/dialog'
import { Input } from './ui/input'

const props = defineProps<{
  entries: Record<string, PackageDraftEntry>
  members: PackageMember[]
  originalKey?: string
  preferredMember?: string
}>()
const emit = defineEmits<{ close: []; save: [key: string, entry: PackageDraftEntry]; 'close-auto-focus': [event: Event] }>()
const dialogId = useId()
const original = props.originalKey === undefined ? undefined : props.entries[props.originalKey]
const key = ref(props.originalKey ?? '')
const entry = ref(original ? clone(PackageDraftEntrySchema, original) : create(PackageDraftEntrySchema, {
  memberKey: props.preferredMember ?? (props.members.length === 1 ? props.members[0]?.key : undefined),
  outputSchemaJson: '{ "type": "object" }',
}))
const flow = ref<Flow>()
const ports = ref<string[]>([])
const loadingFlow = ref(false)
const loadingPorts = ref(false)
const flowError = ref('')
const portError = ref('')
const formError = ref('')

const triggers = computed(() => (flow.value?.nodes ?? [])
  .filter((node) => !node.disabled && node.type === 'trigger.subflow')
  .map((node) => ({ value: node.id, label: node.name || `Sub-flow (${node.id})` })))
const resultNodes = computed(() => {
  if (!flow.value || !triggers.value.some(({ value }) => value === entry.value.triggerNode)) return []
  const outgoing = groupBy(flow.value.edges, (edge) => edge.from)
  const reachable = new Set([entry.value.triggerNode])
  for (const id of reachable) {
    for (const { to } of outgoing.get(id) ?? []) reachable.add(to)
  }
  return flow.value.nodes.filter((node) => !node.disabled && reachable.has(node.id))
    .map((node) => ({
      value: node.id,
      label: node.name || (node.id === entry.value.triggerNode ? `Sub-flow (${node.id})` : node.id),
    }))
})

watch(() => entry.value.memberKey, async (memberKey, _, invalidate) => {
  const controller = new AbortController()
  invalidate(() => controller.abort())
  flow.value = undefined
  flowError.value = ''
  const member = props.members.find((member) => member.key === memberKey)
  loadingFlow.value = !!member
  if (!member) return
  try {
    const result = await flowClient.getFlow({ id: member.id }, { signal: controller.signal })
    if (!controller.signal.aborted) flow.value = result.flow
  } catch (failure) {
    if (!controller.signal.aborted) flowError.value = errorMessage(failure)
  } finally {
    if (!controller.signal.aborted) loadingFlow.value = false
  }
}, { immediate: true })

watch(triggers, (options) => {
  if (!flow.value || options.some(({ value }) => value === entry.value.triggerNode)) return
  entry.value.triggerNode = options.length === 1 ? options[0]?.value ?? '' : ''
})

watch(resultNodes, (options) => {
  if (!flow.value || options.some(({ value }) => value === entry.value.resultNode)) return
  entry.value.resultNode = options.length === 1 ? options[0]?.value ?? '' : ''
  entry.value.resultPort = ''
})

watch([flow, () => entry.value.resultNode], async ([member, nodeId], _, invalidate) => {
  const controller = new AbortController()
  invalidate(() => controller.abort())
  ports.value = []
  portError.value = ''
  const node = member?.nodes.find((node) => node.id === nodeId)
  loadingPorts.value = !!node
  if (!node) return
  try {
    const { outputs } = await flowClient.inspectNodePorts({ type: node.type, configJson: node.configJson }, { signal: controller.signal })
    if (controller.signal.aborted) return
    ports.value = outputs
    if (!outputs.includes(entry.value.resultPort)) entry.value.resultPort = outputs.length === 1 ? outputs[0] ?? '' : ''
  } catch (failure) {
    if (!controller.signal.aborted) portError.value = errorMessage(failure)
  } finally {
    if (!controller.signal.aborted) loadingPorts.value = false
  }
})

function selectMember(value?: string) {
  entry.value.memberKey = value ?? ''
  entry.value.triggerNode = ''
  entry.value.resultNode = ''
  entry.value.resultPort = ''
}

const canSave = computed(() => resultNodes.value.some(({ value }) => value === entry.value.resultNode)
  && ports.value.includes(entry.value.resultPort) && !loadingFlow.value && !loadingPorts.value)

function save() {
  if (!canSave.value) return
  if (!/^[a-z0-9-]{1,64}$/.test(key.value) || key.value.startsWith('-') || key.value.endsWith('-')) {
    formError.value = 'Use up to 64 lowercase letters, digits or hyphens. Start and end with a letter or digit.'
    return
  }
  if (key.value !== props.originalKey && Object.hasOwn(props.entries, key.value)) {
    formError.value = 'An entry point already uses that key.'
    return
  }
  const schema = readInputSchema(entry.value.outputSchemaJson)
  if ('error' in schema) {
    formError.value = schema.error
    return
  }
  emit('save', key.value, clone(PackageDraftEntrySchema, entry.value))
}
</script>

<template>
  <Dialog
    :open="true"
    @update:open="(open) => { if (!open) emit('close') }"
  >
    <DialogContent
      class="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-2xl"
      @close-auto-focus="emit('close-auto-focus', $event)"
    >
      <DialogHeader>
        <DialogTitle>{{ originalKey === undefined ? 'New entry point' : 'Edit entry point' }}</DialogTitle>
        <DialogDescription>Choose what callers run and which result they receive.</DialogDescription>
      </DialogHeader>
      <form
        class="space-y-5"
        @submit.prevent="save"
      >
        <div class="grid gap-3 sm:grid-cols-2">
          <label class="grid content-start gap-1 text-sm">
            Entry key
            <Input
              v-model.trim="key"
              :readonly="originalKey !== undefined"
              :aria-describedby="`${dialogId}-key-help`"
              maxlength="64"
              required
            />
          </label>
          <label class="grid content-start gap-1 text-sm">
            Entry title
            <Input
              v-model.trim="entry.title"
              maxlength="120"
              required
            />
          </label>
          <p
            :id="`${dialogId}-key-help`"
            class="text-xs text-muted-foreground sm:col-span-2"
          >
            Callers use the entry key to identify this entry. The title is the name people see.
          </p>
          <label class="grid gap-1 text-sm sm:col-span-2">
            Description (optional)
            <Input
              v-model="entry.description"
              maxlength="4096"
            />
          </label>
        </div>

        <fieldset class="space-y-2 border-t pt-3">
          <legend class="pr-2 text-sm font-medium">
            Start the flow
          </legend>
          <p class="text-xs text-muted-foreground">
            The selected Sub-flow trigger defines what callers send.
          </p>
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="space-y-1 text-sm">
              <label :for="`${dialogId}-member`">Member flow</label>
              <SimpleSelect
                :id="`${dialogId}-member`"
                :model-value="entry.memberKey"
                :options="members.map(({ key, name }) => ({ value: key, label: name }))"
                placeholder="Select member flow"
                @update:model-value="selectMember"
              />
            </div>
            <div class="space-y-1 text-sm">
              <label :for="`${dialogId}-trigger`">Sub-flow trigger</label>
              <SimpleSelect
                :id="`${dialogId}-trigger`"
                v-model="entry.triggerNode"
                :options="triggers"
                :disabled="!triggers.length"
                :placeholder="loadingFlow ? 'Loading flow…' : 'Select trigger'"
              />
            </div>
          </div>
          <p
            v-if="flowError"
            role="alert"
            class="text-sm text-destructive"
          >
            {{ flowError }}
          </p>
          <p
            v-else-if="flow && !triggers.length"
            class="text-xs text-muted-foreground"
          >
            This member needs an enabled Sub-flow trigger. Add one in the flow editor or choose another member.
          </p>
        </fieldset>

        <fieldset class="space-y-2 border-t pt-3">
          <legend class="pr-2 text-sm font-medium">
            Return the result
          </legend>
          <p class="text-xs text-muted-foreground">
            The caller receives the items that leave the selected node through this port.
          </p>
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="space-y-1 text-sm">
              <label :for="`${dialogId}-result`">Result node</label>
              <SimpleSelect
                :id="`${dialogId}-result`"
                v-model="entry.resultNode"
                :options="resultNodes"
                :disabled="!resultNodes.length"
                placeholder="Select result node"
              />
            </div>
            <div class="space-y-1 text-sm">
              <label :for="`${dialogId}-port`">Result port</label>
              <SimpleSelect
                :id="`${dialogId}-port`"
                v-model="entry.resultPort"
                :options="ports.map((port) => ({ value: port, label: port }))"
                :disabled="!ports.length"
                :placeholder="loadingPorts ? 'Loading ports…' : 'Select port'"
              />
            </div>
          </div>
          <p
            v-if="portError"
            role="alert"
            class="text-sm text-destructive"
          >
            {{ portError }}
          </p>
          <p
            v-else-if="entry.resultNode && !loadingPorts && !ports.length"
            class="text-xs text-muted-foreground"
          >
            This node has no output port. Select another result node.
          </p>
          <SubflowInputSchemaField
            :input-id="`${dialogId}-output`"
            :model-value="entry.outputSchemaJson"
            direction="output"
            class="mt-4"
            @update:model-value="entry.outputSchemaJson = JSON.stringify($event) ?? '{}'"
          />
        </fieldset>
        <p
          v-if="formError"
          role="alert"
          class="text-sm text-destructive"
        >
          {{ formError }}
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
            :disabled="!canSave"
          >
            {{ originalKey === undefined ? 'Add entry point' : 'Save entry point' }}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
