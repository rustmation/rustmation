<script setup lang="ts">
import { Check } from '@lucide/vue'
import { DropdownMenuItemIndicator, DropdownMenuLabel, DropdownMenuRadioGroup, DropdownMenuRadioItem } from 'reka-ui'

import type { TenantMembership } from '@/gen/rustmation/v1/team_pb'

defineProps<{
  tenants: readonly TenantMembership[]
  activeTenantId: string
  disabled: boolean
}>()
const emit = defineEmits<{ select: [tenantId: string] }>()
</script>

<template>
  <DropdownMenuLabel class="px-2 py-1 text-xs font-medium text-muted-foreground">
    Switch tenant
  </DropdownMenuLabel>
  <DropdownMenuRadioGroup
    :model-value="activeTenantId"
    aria-label="Switch tenant"
  >
    <DropdownMenuRadioItem
      v-for="tenant in tenants"
      :key="tenant.id"
      :value="tenant.id"
      :disabled="disabled"
      class="relative cursor-default rounded-sm py-1.5 pr-2 pl-8 outline-none wrap-anywhere data-highlighted:bg-accent data-highlighted:text-accent-foreground data-disabled:opacity-50"
      @select="emit('select', tenant.id)"
    >
      <DropdownMenuItemIndicator class="absolute top-2 left-2">
        <Check class="size-4" />
      </DropdownMenuItemIndicator>
      {{ tenant.name }}
    </DropdownMenuRadioItem>
  </DropdownMenuRadioGroup>
</template>
