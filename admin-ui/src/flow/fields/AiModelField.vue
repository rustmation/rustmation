<script setup lang="ts">
import { onScopeDispose, ref, watch } from 'vue'

import { credentialClient, errorMessage } from '@/api/client'
import SimpleSelect, { type Option } from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type { ModelListPurpose } from '@/gen/rustmation/v1/credential_pb'

const props = defineProps<{
  inputId: string
  credential?: string
  purpose: ModelListPurpose.CHAT | ModelListPurpose.EMBEDDING
  readonly?: boolean
}>()
const model = defineModel<string>()
const models = ref<Option[]>([])
const loading = ref(false)
const message = ref('')
let request: AbortController | undefined

watch([() => props.credential, () => props.purpose], () => {
  request?.abort()
  models.value = []
  loading.value = false
  message.value = ''
})

onScopeDispose(() => request?.abort())

async function load() {
  const id = props.credential
  if (!id || loading.value) return
  request = new AbortController()
  const { signal } = request
  const options = { signal, timeoutMs: 20000 }
  loading.value = true
  message.value = ''
  try {
    const { jobId } = await credentialClient.beginModelList({ id, purpose: props.purpose }, options)
    if (signal.aborted) return
    for await (const { job } of credentialClient.watchCredentialJob({ jobId }, options)) {
      if (signal.aborted) return
      if (job?.status === 'failed') throw new Error(job.error || 'Could not load models')
      if (job?.status === 'succeeded') {
        models.value = [...new Set(job.models)].sort().map((name) => ({ value: name, label: name }))
        if (!models.value.length) message.value = 'The provider returned no models.'
      }
    }
  } catch (failure) {
    if (!signal.aborted) message.value = errorMessage(failure)
  } finally {
    if (!signal.aborted) loading.value = false
  }
}
</script>

<template>
  <div class="flex items-center gap-2">
    <Input
      :id="inputId"
      :model-value="model ?? ''"
      :disabled="readonly"
      placeholder="Use credential default"
      class="h-8"
      @update:model-value="model = String($event)"
    />
    <Button
      v-if="!readonly"
      type="button"
      variant="outline"
      size="sm"
      :disabled="!credential || loading"
      @click="load"
    >
      {{ loading ? 'Loading…' : 'Find models' }}
    </Button>
  </div>
  <template v-if="models.length">
    <label
      :for="`${inputId}-choices`"
      class="sr-only"
    >Available models</label>
    <SimpleSelect
      :id="`${inputId}-choices`"
      v-model="model"
      :options="models"
      :disabled="readonly"
      placeholder="Choose an available model"
    />
  </template>
  <p
    v-if="message"
    class="text-xs text-muted-foreground"
  >
    {{ message }}
  </p>
</template>
