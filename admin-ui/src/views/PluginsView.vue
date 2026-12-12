<script setup lang="ts">
import { Upload } from '@lucide/vue'
import { onMounted, ref } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, pluginClient } from '@/api/client'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { useConfirm } from '@/composables/useConfirm'
import type { PluginVersion } from '@/gen/wormation/v1/plugin_pb'
import { useFlowStore } from '@/stores/flows'

const confirm = useConfirm()
const flowStore = useFlowStore()
const plugins = ref<PluginVersion[]>([])
const fileInput = ref<HTMLInputElement>()
const busy = ref(false)
const editing = ref<PluginVersion>()
const editOpen = ref(false)
const hosts = ref<string[]>([])
const credential = ref(false)
const error = ref('')

async function load() {
  try {
    plugins.value = (await pluginClient.listPlugins({})).plugins
  } catch (failure) {
    error.value = errorMessage(failure)
  }
}

onMounted(load)

async function perform(action: () => Promise<unknown>) {
  busy.value = true
  error.value = ''
  try {
    await action()
    flowStore.nodeTypes = []
    await load()
  } catch (failure) {
    error.value = errorMessage(failure)
  } finally {
    busy.value = false
  }
}

async function upload() {
  const input = fileInput.value
  const file = input?.files?.[0]
  if (!input || !file) return
  input.value = ''
  await perform(async () => {
    if (file.size > 33 * 1024 * 1024) throw new Error('Plugin package exceeds 33 MiB')
    const data: unknown = JSON.parse(await file.text())
    if (!data || typeof data !== 'object' || !('component' in data) || typeof data.component !== 'string'
      || !('manifest' in data) || !data.manifest || typeof data.manifest !== 'object') {
      throw new Error('Expected a .wormation-plugin package with a manifest and a base64 component')
    }
    const component = Uint8Array.from(atob(data.component), (byte) => byte.charCodeAt(0))
    await pluginClient.uploadPlugin({ manifestJson: JSON.stringify(data.manifest), component })
    toast.success('Plugin installed. Review its capabilities before enabling it.')
  })
}

function open(plugin: PluginVersion) {
  editing.value = plugin
  hosts.value = [...plugin.approvedHosts]
  credential.value = plugin.allowCredential
  editOpen.value = true
}

async function activate(enabled: boolean) {
  const plugin = editing.value
  if (!plugin) return
  await perform(async () => {
    await pluginClient.setPluginActivation({
      package: plugin.package, version: plugin.version, enabled,
      hosts: enabled ? hosts.value : [], allowCredential: enabled && credential.value,
    })
    editOpen.value = false
  })
}

async function remove(plugin: PluginVersion) {
  const ok = await confirm({
    title: 'Remove plugin version',
    message: `Remove ${plugin.package} ${plugin.version}? Drafts and run snapshots retain their pinned version.`,
    confirmLabel: 'Remove',
    destructive: true,
  })
  if (ok) await perform(() => pluginClient.deletePlugin({ package: plugin.package, version: plugin.version }))
}
</script>

<template>
  <section class="space-y-4 p-5">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h1 class="text-2xl font-semibold">
          Plugins
        </h1>
        <p class="text-sm text-muted-foreground">
          Install versioned WASM nodes for this tenant.
        </p>
      </div>
      <input
        ref="fileInput"
        type="file"
        accept=".wormation-plugin,.rmplugin,application/json"
        hidden
        @change="upload"
      >
      <Button
        :disabled="busy"
        @click="fileInput?.click()"
      >
        <Upload /> Upload package
      </Button>
    </div>
    <p
      v-if="error"
      role="alert"
      class="rounded-md border border-destructive/30 p-3 text-sm text-destructive"
    >
      {{ error }}
    </p>
    <p
      v-if="!plugins.length && !error"
      class="text-sm text-muted-foreground"
    >
      No packages installed.
    </p>
    <ul class="grid gap-3">
      <li
        v-for="plugin in plugins"
        :key="`${plugin.package}@${plugin.version}`"
        class="rounded-md border p-4"
      >
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="space-x-2">
            <strong>{{ plugin.package }}</strong><span class="text-sm">{{ plugin.version }}</span>
            <Badge :variant="plugin.enabled ? 'default' : 'secondary'">
              {{ plugin.enabled ? 'Enabled' : 'Disabled' }}
            </Badge>
          </div>
          <div class="flex gap-2">
            <Button
              size="sm"
              variant="outline"
              :disabled="busy"
              @click="open(plugin)"
            >
              Manage capabilities
            </Button>
            <Button
              v-if="!plugin.enabled"
              size="sm"
              variant="ghost"
              :disabled="busy"
              @click="remove(plugin)"
            >
              Remove
            </Button>
          </div>
        </div>
        <p class="mt-1 break-all font-mono text-xs text-muted-foreground">
          {{ plugin.digest }}
        </p>
      </li>
    </ul>
    <Dialog v-model:open="editOpen">
      <DialogContent v-if="editing">
        <DialogHeader>
          <DialogTitle>{{ editing.package }} {{ editing.version }}</DialogTitle>
          <DialogDescription>Approve only the capabilities this version needs.</DialogDescription>
        </DialogHeader>
        <fieldset
          v-if="editing.requestedHosts.length"
          class="space-y-2"
        >
          <legend class="text-sm font-semibold">
            HTTP hosts
          </legend>
          <label
            v-for="host in editing.requestedHosts"
            :key="host"
            class="flex items-center gap-2 text-sm"
          >
            <input
              v-model="hosts"
              type="checkbox"
              :value="host"
            >
            {{ host }}
          </label>
        </fieldset>
        <label
          v-if="editing.requestsCredential"
          class="flex items-center gap-2 text-sm"
        >
          <input
            v-model="credential"
            type="checkbox"
          >
          Allow a configured HTTP credential on its exact origin
        </label>
        <p
          v-if="error"
          role="alert"
          class="text-sm text-destructive"
        >
          {{ error }}
        </p>
        <DialogFooter>
          <Button
            v-if="editing.enabled"
            variant="outline"
            :disabled="busy"
            @click="activate(false)"
          >
            Disable
          </Button>
          <Button
            :disabled="busy"
            @click="activate(true)"
          >
            {{ editing.enabled ? 'Save capabilities' : 'Enable' }}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </section>
</template>
