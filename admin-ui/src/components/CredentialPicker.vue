<script setup lang="ts">
import { Plus } from '@lucide/vue'
import { computed, onMounted, ref } from 'vue'

import { credentialClient, errorMessage } from '@/api/client'
import { Button } from '@/components/ui/button'
import type { Credential } from '@/gen/rustmation/v1/credential_pb'

import CredentialEditor from './CredentialEditor.vue'
import SimpleSelect from './SimpleSelect.vue'

const props = defineProps<{ inputId: string; types: readonly string[]; disabled?: boolean }>()
const model = defineModel<string>()
const credentials = ref<Credential[]>([])
const error = ref('')
const open = ref(false)
const loading = ref(true)

const options = computed(() => credentials.value.filter((item) => props.types.includes(item.type))
  .map((item) => ({ label: item.name, value: item.id })))
const missing = computed(() => !loading.value && !!model.value && !options.value.some((item) => item.value === model.value))

onMounted(async () => {
  try {
    credentials.value = (await credentialClient.listCredentials({})).credentials
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    loading.value = false
  }
})

function selectNew(credential: Credential) {
  credentials.value.push(credential)
  model.value = credential.id
}
</script>

<template>
  <div class="flex items-center gap-2">
    <SimpleSelect
      :id="inputId"
      v-model="model"
      :options="options"
      :disabled="disabled || loading"
      placeholder="Select credential…"
    />
    <Button
      type="button"
      variant="outline"
      size="icon-sm"
      aria-label="Create credential"
      title="Create credential"
      :disabled="disabled"
      @click="open = true"
    >
      <Plus />
    </Button>
  </div>
  <p
    v-if="error || missing"
    class="text-xs text-destructive"
  >
    {{ error || 'The selected credential is no longer available.' }}
  </p>
  <CredentialEditor
    v-model:open="open"
    :allowed-types="types"
    @saved="selectNew"
  />
</template>
