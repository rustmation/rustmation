<script setup lang="ts">
import { create } from '@bufbuild/protobuf'
import { EmptySchema } from '@bufbuild/protobuf/wkt'
import { useObjectUrl } from '@vueuse/core'
import { nextTick, ref, shallowRef, useTemplateRef } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, systemClient } from '@/api/client'
import AppLogo from '@/components/AppLogo.vue'
import InstanceLogoResizeDialog from '@/components/InstanceLogoResizeDialog.vue'
import { Button } from '@/components/ui/button'
import type { SetInstanceLogoRequest } from '@/gen/rustmation/v1/system_pb'
import { useAppearanceStore } from '@/stores/appearance'

const appearance = useAppearanceStore()
const input = useTemplateRef<HTMLInputElement>('logo-input')
const chooser = useTemplateRef<HTMLDivElement>('logo-chooser')
const source = shallowRef<File>()
const pendingLogo = shallowRef<Blob>()
const preview = useObjectUrl(pendingLogo)
const saving = ref(false)
const error = ref('')

function selectFile() {
  const file = input.value?.files?.[0]
  if (!file || !input.value) return
  input.value.value = ''
  error.value = ''
  if (file.size === 0 || file.size > 20 * 1024 * 1024) {
    error.value = 'Choose a nonempty image up to 20 MiB.'
    return
  }
  if (file.type && !['image/png', 'image/jpeg', 'image/webp'].includes(file.type)) {
    error.value = 'Choose a PNG, JPEG, or WebP image.'
    return
  }
  source.value = file
}

async function finishResize(logo?: Blob) {
  if (logo) pendingLogo.value = logo
  source.value = undefined
  await nextTick()
  chooser.value?.querySelector('button')?.focus()
}

async function save(upload: Blob | null) {
  if (saving.value) return
  saving.value = true
  error.value = ''
  try {
    const change: SetInstanceLogoRequest['change'] = upload
      ? { case: 'upload', value: new Uint8Array(await upload.arrayBuffer()) }
      : { case: 'reset', value: create(EmptySchema) }
    const result = await systemClient.setInstanceLogo({ change }, { timeoutMs: 10_000 })
    if (upload && !result.logo) throw new Error('The server did not return the saved logo.')
    appearance.setLogo(result.logo)
    pendingLogo.value = undefined
    toast.success(upload ? 'Instance logo saved' : 'Default logo restored')
  } catch (failure) {
    error.value = errorMessage(failure)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <form
    class="grid gap-4 border-t p-4"
    aria-labelledby="instance-logo-title"
    :aria-busy="saving"
    @submit.prevent="pendingLogo && save(pendingLogo)"
  >
    <div>
      <h2
        id="instance-logo-title"
        class="font-semibold"
      >
        Instance logo
      </h2>
      <p class="mt-1 text-sm text-muted-foreground">
        This logo appears in the header, on the sign-in page, and on invitations for every tenant.
      </p>
    </div>
    <div class="grid gap-4 sm:grid-cols-[minmax(12rem,1fr)_2fr]">
      <div class="flex min-h-20 items-center rounded-md border bg-background px-4">
        <img
          v-if="preview"
          :key="preview"
          :src="preview"
          class="max-h-10 max-w-full object-contain"
          alt="Selected logo preview"
        >
        <AppLogo
          v-else
          variant="full"
          :height="40"
        />
      </div>
      <div
        ref="logo-chooser"
        class="grid content-center justify-items-start gap-2"
      >
        <input
          ref="logo-input"
          type="file"
          accept="image/png,image/jpeg,image/webp,.png,.jpg,.jpeg,.webp"
          hidden
          @change="selectFile"
        >
        <Button
          type="button"
          variant="outline"
          aria-describedby="instance-logo-hint"
          :disabled="saving"
          @click="input?.click()"
        >
          Choose logo…
        </Button>
        <p
          id="instance-logo-hint"
          class="text-xs text-muted-foreground"
        >
          Choose a PNG, JPEG, or WebP up to 20 MiB. The saved logo fits within 1024 × 1024 pixels and 512 KiB.
        </p>
      </div>
    </div>
    <p
      v-if="error"
      class="text-sm text-destructive"
      role="alert"
    >
      {{ error }}
    </p>
    <div class="flex flex-wrap gap-2">
      <Button
        type="submit"
        :disabled="saving || !pendingLogo"
      >
        Save logo
      </Button>
      <Button
        type="button"
        variant="outline"
        :disabled="saving || !appearance.logoSrc"
        @click="save(null)"
      >
        Reset to default logo
      </Button>
    </div>
  </form>
  <InstanceLogoResizeDialog
    v-if="source"
    :file="source"
    @apply="finishResize"
    @close="finishResize()"
  />
</template>
