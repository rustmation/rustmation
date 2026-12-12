<script setup lang="ts">
import { computed, onMounted, ref, useId } from 'vue'

import { credentialClient, errorMessage } from '@/api/client'
import EnvironmentSelect from '@/components/EnvironmentSelect.vue'
import PackageReleaseContracts from '@/components/PackageReleaseContracts.vue'
import SimpleSelect from '@/components/SimpleSelect.vue'
import type { Credential } from '@/gen/wormation/v1/credential_pb'
import { PackageCredentialBindingSchema, type PackageBindings, type PackagePreview } from '@/gen/wormation/v1/flow_package_pb'
import { formatPackageVersion } from '@/lib/packageVersion'
import { create } from '@bufbuild/protobuf'

const props = defineProps<{ preview: PackagePreview; bindingsOnly?: boolean }>()
const environmentId = useId()
const model = defineModel<PackageBindings>({ required: true })
const credentials = ref<Credential[]>([])
const error = ref('')
const aliases = computed(() => props.preview.credentials)

onMounted(async () => {
  if (!aliases.value.length) return
  try {
    credentials.value = (await credentialClient.listCredentials({})).credentials
  } catch (failure) {
    error.value = errorMessage(failure)
  }
})

function choose(alias: PackagePreview['credentials'][number], credentialId: string | undefined) {
  const choices = (model.value.credentials ?? []).filter((row) =>
    row.alias?.alias !== alias.alias || row.alias.credentialType !== alias.credentialType,
  )
  if (credentialId) choices.push(create(PackageCredentialBindingSchema, { alias, credentialId }))
  model.value = { ...model.value, credentials: choices }
}
</script>

<template>
  <div class="space-y-4">
    <div
      v-if="preview.summary && !bindingsOnly"
      class="space-y-3"
    >
      <div>
        <p class="font-semibold">
          {{ preview.summary.title }}
        </p>
        <p class="text-sm text-muted-foreground">
          {{ preview.summary.release?.packageName }}@{{ formatPackageVersion(preview.summary.release?.version) }} · {{ preview.summary.memberCount }} {{ preview.summary.memberCount === 1 ? 'flow' : 'flows' }}
        </p>
      </div>
      <PackageReleaseContracts :release="preview.summary" />
    </div>
    <ul
      v-if="preview.problems.length"
      class="list-disc space-y-1 pl-5 text-sm text-destructive"
      role="alert"
    >
      <li
        v-for="problem in preview.problems"
        :key="problem"
      >
        {{ problem }}
      </li>
    </ul>
    <div class="grid gap-3 sm:grid-cols-2">
      <div class="space-y-1 text-sm">
        <label :for="environmentId">Destination environment</label>
        <EnvironmentSelect
          :id="environmentId"
          :model-value="model.environment"
          @update:model-value="model = { ...model, environment: $event }"
        />
      </div>
      <p
        v-if="preview.variables.length"
        class="self-end text-sm text-muted-foreground"
      >
        Required environment variables: {{ preview.variables.join(', ') }}.
      </p>
      <div
        v-for="(alias, index) in aliases"
        :key="`${alias.credentialType}:${alias.alias}`"
        class="space-y-1 text-sm"
      >
        <label :for="`package-credential-${index}`">{{ alias.alias }} ({{ alias.credentialType }})</label>
        <SimpleSelect
          :id="`package-credential-${index}`"
          :model-value="model.credentials?.find((row) => row.alias?.alias === alias.alias && row.alias.credentialType === alias.credentialType)?.credentialId"
          :options="credentials.filter((credential) => credential.type === alias.credentialType).map((credential) => ({ value: credential.id, label: credential.name }))"
          placeholder="Choose a local credential"
          @update:model-value="choose(alias, $event)"
        />
      </div>
    </div>
    <p
      v-if="error"
      class="text-sm text-destructive"
      role="alert"
    >
      {{ error }}
    </p>
  </div>
</template>
