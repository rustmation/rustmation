<script setup lang="ts">
import { create } from '@bufbuild/protobuf'
import { Copy, Plus } from '@lucide/vue'
import { computed, onMounted, ref } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, flowClient, workflowEndpointClient } from '@/api/client'
import { notifyError } from '@/lib/errorNotifications'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { useConfirm } from '@/composables/useConfirm'
import { formatTime } from '@/flow/runview'
import type { Flow } from '@/gen/wormation/v1/flow_pb'
import {
  type InspectWorkflowEndpointTargetResponse,
  type WorkflowEndpoint,
  type WorkflowEndpointToken,
  type WorkflowEndpointTool,
  WorkflowEndpointToolSchema,
} from '@/gen/wormation/v1/workflow_endpoint_pb'

const emptySchema = '{\n  "type": "object",\n  "additionalProperties": false\n}'
const rows = ref<WorkflowEndpoint[]>([])
const nextCursor = ref('')
const flows = ref<Flow[]>([])
const loading = ref(false)
const busy = ref(false)
const error = ref('')
const selected = ref<WorkflowEndpoint>()
const name = ref('')
const tools = ref<WorkflowEndpointTool[]>([])
const editing = ref(false)
const targets = ref(new Map<string, InspectWorkflowEndpointTargetResponse>())
const tokens = ref<WorkflowEndpointToken[]>([])
const tokenCursor = ref('')
const tokenName = ref('')
const tokenExpiry = ref('')
const secret = ref('')
const confirm = useConfirm()

const flowOptions = computed(() => flows.value.map((flow) => ({
  value: flow.id, label: `${flow.name} (version ${flow.publishedVersion})`,
})))
const canPublish = computed(() => name.value.trim() && tools.value.length > 0 && tools.value.every((tool) =>
  tool.name.trim() && tool.description.trim() && tool.flowId && tool.triggerNode && tool.resultNode && tool.resultPort,
))

async function load(cursor = '') {
  loading.value = true
  error.value = ''
  try {
    const response = await workflowEndpointClient.listWorkflowEndpoints({ cursor })
    rows.value = cursor ? [...rows.value, ...response.endpoints] : response.endpoints
    nextCursor.value = response.nextCursor
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    loading.value = false
  }
}

function targetKey(tool: WorkflowEndpointTool) {
  return `${tool.flowId}:${tool.flowVersion}`
}

function target(tool: WorkflowEndpointTool) {
  return targets.value.get(targetKey(tool))
}

function resultPorts(tool: WorkflowEndpointTool) {
  return target(tool)?.results.find((node) => node.id === tool.resultNode)?.ports ?? []
}

async function loadTarget(tool: WorkflowEndpointTool) {
  const key = targetKey(tool)
  if (!tool.flowId || targets.value.has(key)) return
  try {
    const response = await workflowEndpointClient.inspectWorkflowEndpointTarget({
      flowId: tool.flowId, flowVersion: tool.flowVersion,
    })
    targets.value.set(key, response)
  } catch (err) {
    error.value = errorMessage(err)
  }
}

function currentVersion(tool: WorkflowEndpointTool) {
  return flows.value.find((flow) => flow.id === tool.flowId)?.publishedVersion
}

async function selectFlow(tool: WorkflowEndpointTool, id: string | undefined) {
  const flow = flows.value.find((row) => row.id === id)
  if (!flow) return
  tool.flowId = flow.id
  tool.flowVersion = flow.publishedVersion
  tool.triggerNode = ''
  tool.resultNode = ''
  tool.resultPort = ''
  await loadTarget(tool)
  const triggers = target(tool)?.triggers ?? []
  if (triggers.length === 1 && triggers[0]) tool.triggerNode = triggers[0].id
}

function selectResult(tool: WorkflowEndpointTool, node: string | undefined) {
  tool.resultNode = node ?? ''
  const ports = resultPorts(tool)
  tool.resultPort = ports.includes('main') ? 'main' : (ports[0] ?? '')
}

function addTool() {
  tools.value.push(create(WorkflowEndpointToolSchema, { inputSchemaJson: emptySchema }))
}

async function loadTokens(endpoint: WorkflowEndpoint, cursor = '') {
  const response = await workflowEndpointClient.listWorkflowEndpointTokens({ endpointId: endpoint.id, cursor })
  if (selected.value?.id !== endpoint.id) return
  tokens.value = cursor ? [...tokens.value, ...response.tokens] : response.tokens
  tokenCursor.value = response.nextCursor
}

async function edit(endpoint?: WorkflowEndpoint) {
  editing.value = true
  selected.value = endpoint
  secret.value = ''
  tokenName.value = ''
  tokenExpiry.value = ''
  tokens.value = []
  tokenCursor.value = ''
  name.value = endpoint?.name ?? ''
  tools.value = endpoint?.tools.map((tool) => create(WorkflowEndpointToolSchema, tool)) ?? []
  if (!tools.value.length) addTool()
  error.value = ''
  try {
    const response = await flowClient.listFlows({})
    flows.value = response.flows.filter((flow) => flow.enabled && flow.publishedVersion > 0n)
    await Promise.all(tools.value.filter((tool) => currentVersion(tool) === tool.flowVersion).map(loadTarget))
    if (endpoint) await loadTokens(endpoint)
  } catch (err) {
    error.value = errorMessage(err)
  }
}

function closeEditor() {
  editing.value = false
  selected.value = undefined
  secret.value = ''
  error.value = ''
}

async function save() {
  if (busy.value || !canPublish.value) return
  busy.value = true
  error.value = ''
  try {
    const endpoint = selected.value
    const response = await workflowEndpointClient.publishWorkflowEndpoint({
      id: endpoint?.id ?? '', expectedRevision: endpoint?.revision ?? 0n,
      name: name.value, tools: tools.value,
    })
    toast.success('Workflow endpoint published')
    await load()
    if (response.endpoint) await edit(response.endpoint)
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}

async function unpublish(endpoint: WorkflowEndpoint) {
  if (!await confirm({
    title: 'Unpublish workflow endpoint?',
    message: `New calls to ${endpoint.name} will be blocked. Already queued workflows can still finish.`,
    confirmLabel: 'Unpublish',
  })) return
  busy.value = true
  error.value = ''
  try {
    const response = await workflowEndpointClient.unpublishWorkflowEndpoint({
      id: endpoint.id, expectedRevision: endpoint.revision,
    })
    if (selected.value?.id === endpoint.id && response.endpoint) selected.value = response.endpoint
    toast.success('Workflow endpoint unpublished')
    await load()
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}

async function issue() {
  const endpoint = selected.value
  if (!endpoint || busy.value || !tokenName.value.trim()) return
  busy.value = true
  error.value = ''
  try {
    const response = await workflowEndpointClient.issueWorkflowEndpointToken({
      endpointId: endpoint.id, name: tokenName.value,
      expiresAt: tokenExpiry.value ? new Date(tokenExpiry.value).toISOString() : '',
    })
    secret.value = response.token
    tokenName.value = ''
    tokenExpiry.value = ''
    await loadTokens(endpoint)
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}

async function revoke(endpoint: WorkflowEndpoint, token: WorkflowEndpointToken) {
  if (!await confirm({
    title: 'Revoke endpoint token?',
    message: `Clients that use ${token.name} will lose access to this endpoint.`,
    confirmLabel: 'Revoke token',
    destructive: true,
  })) return
  busy.value = true
  error.value = ''
  try {
    await workflowEndpointClient.revokeWorkflowEndpointToken({ endpointId: endpoint.id, tokenId: token.id })
    secret.value = ''
    await loadTokens(endpoint)
    toast.success('Endpoint token revoked')
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}

async function moreTokens(endpoint: WorkflowEndpoint) {
  busy.value = true
  try {
    await loadTokens(endpoint, tokenCursor.value)
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}

function endpointUrl(endpoint: WorkflowEndpoint) {
  return new URL(endpoint.url, window.location.origin).href
}

async function copy(value: string) {
  try {
    await navigator.clipboard.writeText(value)
    toast.success('Copied to clipboard')
  } catch {
    notifyError('Could not copy to clipboard', { message: 'Check whether this browser allows clipboard access.' })
  }
}

onMounted(() => load())
</script>

<template>
  <section class="mx-auto max-w-5xl space-y-6 p-6 sm:p-8">
    <header class="flex flex-wrap items-start justify-between gap-4">
      <div>
        <h1 class="text-2xl font-semibold">
          MCP workflow endpoints
        </h1>
        <p class="mt-1 max-w-prose text-sm text-muted-foreground">
          Publish selected workflow versions and issue tokens for the clients that use them.
        </p>
      </div>
      <Button
        :disabled="busy"
        @click="edit()"
      >
        <Plus /> New endpoint
      </Button>
    </header>
    <p
      v-if="error"
      role="alert"
      class="rounded-md border border-destructive/40 p-3 text-sm text-destructive"
    >
      {{ error }}
    </p>
    <div
      v-if="rows.length"
      class="divide-y rounded-md border"
    >
      <div
        v-for="endpoint in rows"
        :key="endpoint.id"
        class="grid gap-3 p-4 sm:grid-cols-[1fr_auto]"
      >
        <div class="min-w-0">
          <p class="font-medium">
            {{ endpoint.name }}
          </p>
          <p class="text-sm text-muted-foreground">
            {{ endpoint.published ? 'Published' : 'Unpublished' }}, revision {{ endpoint.revision }}, {{ endpoint.tools.length }} tools
          </p>
          <code class="mt-1 block break-all text-xs text-muted-foreground">{{ endpoint.url }}</code>
        </div>
        <div class="flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="outline"
            :disabled="busy"
            @click="copy(endpointUrl(endpoint))"
          >
            <Copy /> Copy URL
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="busy"
            @click="edit(endpoint)"
          >
            Manage
          </Button>
          <Button
            v-if="endpoint.published"
            size="sm"
            variant="ghost"
            :disabled="busy"
            @click="unpublish(endpoint)"
          >
            Unpublish
          </Button>
        </div>
      </div>
    </div>
    <p
      v-else-if="!loading && !error"
      class="text-sm text-muted-foreground"
    >
      No endpoints yet. Create one to expose a published workflow as a tool.
    </p>
    <Button
      v-if="nextCursor"
      variant="outline"
      :disabled="loading || busy"
      @click="load(nextCursor)"
    >
      Load more endpoints
    </Button>

    <div
      v-if="editing"
      class="space-y-6 rounded-md border p-4 sm:p-6"
    >
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h2 class="text-lg font-semibold">
          {{ selected ? `Manage ${selected.name}` : 'New endpoint' }}
        </h2>
        <Button
          size="sm"
          variant="ghost"
          :disabled="busy"
          @click="closeEditor"
        >
          Close
        </Button>
      </div>
      <form
        class="space-y-5"
        @submit.prevent="save"
      >
        <div class="space-y-1">
          <Label for="workflow-endpoint-name">Endpoint name</Label>
          <Input
            id="workflow-endpoint-name"
            v-model="name"
            required
            maxlength="120"
            :disabled="busy"
          />
        </div>
        <fieldset
          v-for="(tool, index) in tools"
          :key="index"
          class="grid gap-3 rounded-md border p-4 sm:grid-cols-2"
          :disabled="busy"
        >
          <legend class="px-1 text-sm font-medium">
            Tool {{ index + 1 }}
          </legend>
          <div class="space-y-1">
            <Label :for="`tool-name-${index}`">Public name</Label>
            <Input
              :id="`tool-name-${index}`"
              v-model="tool.name"
              required
              maxlength="64"
              placeholder="lookup_article"
            />
          </div>
          <div class="space-y-1">
            <Label :for="`tool-description-${index}`">Description</Label>
            <Input
              :id="`tool-description-${index}`"
              v-model="tool.description"
              required
              maxlength="512"
            />
          </div>
          <div class="space-y-1">
            <Label :for="`tool-flow-${index}`">Published flow</Label>
            <SimpleSelect
              :id="`tool-flow-${index}`"
              :model-value="tool.flowId || undefined"
              :options="flowOptions"
              @update:model-value="selectFlow(tool, $event)"
            />
            <Button
              v-if="tool.flowId && currentVersion(tool) && currentVersion(tool) !== tool.flowVersion"
              type="button"
              size="sm"
              variant="outline"
              @click="selectFlow(tool, tool.flowId)"
            >
              Use version {{ currentVersion(tool) }}
            </Button>
          </div>
          <div class="space-y-1">
            <Label :for="`tool-start-${index}`">Start trigger</Label>
            <SimpleSelect
              :id="`tool-start-${index}`"
              :model-value="tool.triggerNode || undefined"
              :options="(target(tool)?.triggers ?? []).map((node) => ({ value: node.id, label: node.name || node.id }))"
              @update:model-value="tool.triggerNode = $event ?? ''"
            />
          </div>
          <div class="space-y-1">
            <Label :for="`tool-result-${index}`">Result node</Label>
            <SimpleSelect
              :id="`tool-result-${index}`"
              :model-value="tool.resultNode || undefined"
              :options="(target(tool)?.results ?? []).map((node) => ({ value: node.id, label: node.name || node.id }))"
              @update:model-value="selectResult(tool, $event)"
            />
          </div>
          <div class="space-y-1">
            <Label :for="`tool-port-${index}`">Result port</Label>
            <SimpleSelect
              :id="`tool-port-${index}`"
              :model-value="tool.resultPort || undefined"
              :options="resultPorts(tool).map((port) => ({ value: port, label: port }))"
              @update:model-value="tool.resultPort = $event ?? ''"
            />
          </div>
          <div class="space-y-1 sm:col-span-2">
            <Label :for="`tool-schema-${index}`">Input JSON Schema</Label>
            <Textarea
              :id="`tool-schema-${index}`"
              v-model="tool.inputSchemaJson"
              rows="4"
              class="font-mono text-xs"
              required
            />
          </div>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="justify-self-start"
            @click="tools.splice(index, 1)"
          >
            Remove tool
          </Button>
        </fieldset>
        <div class="flex flex-wrap gap-3">
          <Button
            type="button"
            variant="outline"
            :disabled="busy || tools.length >= 16"
            @click="addTool"
          >
            <Plus /> Add tool
          </Button>
          <Button
            type="submit"
            :disabled="busy || !canPublish"
          >
            Publish endpoint
          </Button>
        </div>
        <p class="text-sm text-muted-foreground">
          Review the workflow's external effects and the result port before publishing. Any token for this endpoint can call all listed tools.
        </p>
      </form>

      <section
        v-if="selected"
        class="space-y-4 border-t pt-5"
      >
        <h3 class="font-medium">
          Endpoint tokens
        </h3>
        <form
          class="flex flex-wrap items-end gap-3"
          @submit.prevent="issue"
        >
          <div class="min-w-48 flex-1 space-y-1">
            <Label for="workflow-token-name">Token name</Label>
            <Input
              id="workflow-token-name"
              v-model="tokenName"
              maxlength="120"
              required
              :disabled="busy"
            />
          </div>
          <div class="space-y-1">
            <Label for="workflow-token-expiry">Expiry (defaults to 30 days)</Label>
            <Input
              id="workflow-token-expiry"
              v-model="tokenExpiry"
              type="datetime-local"
              :disabled="busy"
            />
          </div>
          <Button
            type="submit"
            :disabled="busy || !tokenName.trim()"
          >
            Issue token
          </Button>
        </form>
        <div
          v-if="secret"
          class="space-y-2 rounded-md border p-3"
        >
          <Label for="new-workflow-token">Copy the new token now. It is shown only once.</Label>
          <div class="flex gap-2">
            <Input
              id="new-workflow-token"
              :model-value="secret"
              readonly
              class="font-mono"
            />
            <Button
              size="icon"
              variant="outline"
              aria-label="Copy token"
              @click="copy(secret)"
            >
              <Copy />
            </Button>
          </div>
        </div>
        <ul
          v-if="tokens.length"
          class="divide-y"
        >
          <li
            v-for="token in tokens"
            :key="token.id"
            class="flex flex-wrap items-center justify-between gap-3 py-2"
          >
            <span class="text-sm">{{ token.name }} <span class="text-muted-foreground">({{ token.revokedAt ? 'revoked' : `expires ${formatTime(token.expiresAt)}` }})</span></span>
            <Button
              v-if="!token.revokedAt"
              size="sm"
              variant="ghost"
              :disabled="busy"
              @click="revoke(selected, token)"
            >
              Revoke token
            </Button>
          </li>
        </ul>
        <Button
          v-if="tokenCursor"
          size="sm"
          variant="outline"
          :disabled="busy"
          @click="moreTokens(selected)"
        >
          Load more tokens
        </Button>
      </section>
    </div>
  </section>
</template>
