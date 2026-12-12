<script setup lang="ts">
import type { PackageReleaseSummary } from '@/gen/wormation/v1/flow_package_pb'
import { formatPackageVersion } from '@/lib/packageVersion'

defineProps<{ release: PackageReleaseSummary }>()
</script>

<template>
  <div class="space-y-3">
    <dl class="divide-y border-y">
      <div
        v-for="entry in release.entries"
        :key="entry.key"
        class="space-y-2 py-2"
      >
        <dt class="flex flex-wrap items-baseline gap-x-3 [overflow-wrap:anywhere]">
          <span class="font-medium">{{ entry.title }}</span>
          <code class="text-xs text-muted-foreground">{{ entry.key }}</code>
        </dt>
        <dd
          v-if="entry.description"
          class="max-w-prose text-sm text-muted-foreground [overflow-wrap:anywhere]"
        >
          {{ entry.description }}
        </dd>
        <dd class="grid min-w-0 gap-2 sm:grid-cols-2">
          <details class="min-w-0 rounded-md bg-muted/50 px-3 py-1.5">
            <summary class="cursor-pointer text-xs">
              Input contract
            </summary>
            <pre class="overflow-x-auto text-xs">{{ entry.inputSchemaJson }}</pre>
          </details>
          <details class="min-w-0 rounded-md bg-muted/50 px-3 py-1.5">
            <summary class="cursor-pointer text-xs">
              Output contract
            </summary>
            <pre class="overflow-x-auto text-xs">{{ entry.outputSchemaJson }}</pre>
          </details>
        </dd>
      </div>
    </dl>
    <div
      v-if="release.dependencies.length"
      class="space-y-1"
    >
      <h3 class="text-sm font-medium">
        Required packages
      </h3>
      <ul class="flex flex-wrap gap-x-4 gap-y-1 text-sm [overflow-wrap:anywhere]">
        <li
          v-for="dependency in release.dependencies"
          :key="dependency.digest"
        >
          <RouterLink
            :to="{ name: 'library', query: { search: dependency.packageName } }"
            class="text-primary-text hover:underline"
          >{{ dependency.packageName }}@{{ formatPackageVersion(dependency.version) }}</RouterLink>
        </li>
      </ul>
    </div>
  </div>
</template>
