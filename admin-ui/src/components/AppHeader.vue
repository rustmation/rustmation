<script setup lang="ts">
import { ChevronDown, LogOut, Menu, User } from '@lucide/vue'
import { useMediaQuery } from '@vueuse/core'
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuPortal,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from 'reka-ui'
import { computed, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { toast } from 'vue-sonner'

import { errorMessage, teamClient } from '@/api/client'
import AppLogo from '@/components/AppLogo.vue'
import TenantMenuItems from '@/components/TenantMenuItems.vue'
import { Button } from '@/components/ui/button'
import { Sheet, SheetClose, SheetContent, SheetHeader, SheetTitle, SheetTrigger } from '@/components/ui/sheet'
import type { TenantMembership } from '@/gen/rustmation/v1/team_pb'
import { navigation } from '@/lib/navigation'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const router = useRouter()
// Match Tailwind's md breakpoint so hidden items never enter the menu's keyboard order.
const wide = useMediaQuery('(min-width: 48rem)')
const visible = computed(() => navigation.filter((entry) => entry.visible(auth)))
const primary = computed(() => visible.value.filter(({ group }) => group === 'primary'))
const settings = computed(() => visible.value.filter(({ group }) => group === 'settings'))
const displayName = computed(() => auth.user?.displayName.trim() || auth.user?.email)
const initials = computed(() => auth.user?.displayName.trim().split(/\s+/).slice(0, 2)
  .map((word) => Array.from(word)[0]).join('').toLocaleUpperCase())

const tenants = ref<TenantMembership[]>([])
const switching = ref(false)
const activeTenant = computed(() => tenants.value.find(({ id }) => id === auth.user?.tenantId)?.name ?? 'Tenant')
const menuClass = 'z-50 max-h-(--reka-dropdown-menu-content-available-height) w-64 max-w-(--reka-dropdown-menu-content-available-width) overflow-y-auto rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md'
const itemClass = 'flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-accent data-highlighted:text-accent-foreground [&>svg]:size-4 [&>svg]:shrink-0'

watch(() => auth.user?.id, async (id, _, invalidate) => {
  let current = true
  invalidate(() => { current = false })
  tenants.value = []
  if (!id) return
  try {
    const result = await teamClient.listTenants({})
    if (current) tenants.value = result.tenants
  } catch (error) {
    if (current) toast.error(errorMessage(error))
  }
}, { immediate: true })

async function switchTenant(tenantId: string) {
  if (tenantId === auth.user?.tenantId || switching.value) return
  switching.value = true
  try {
    await teamClient.switchTenant({ tenantId })
    window.location.replace('/flows')
  } catch (error) {
    toast.error(errorMessage(error))
    switching.value = false
  }
}

async function logout() {
  try {
    await auth.logout()
  } catch (error) {
    toast.error(errorMessage(error))
  }
  await router.push({ name: 'login' })
}
</script>

<template>
  <header
    v-if="auth.user"
    class="flex h-12 shrink-0 flex-nowrap items-center gap-2 border-b px-3 md:gap-4 md:px-5"
  >
    <Sheet v-if="!wide">
      <SheetTrigger as-child>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Open navigation"
        >
          <Menu />
        </Button>
      </SheetTrigger>
      <SheetContent
        side="left"
        class="overflow-y-auto motion-reduce:animate-none"
        :aria-describedby="undefined"
      >
        <SheetHeader>
          <SheetTitle>Navigation</SheetTitle>
        </SheetHeader>
        <nav
          aria-label="Main navigation"
          class="grid gap-1 px-3 pb-3 text-sm"
        >
          <RouterLink
            v-for="entry in visible"
            :key="entry.to"
            v-slot="{ href, navigate, isActive }"
            :to="entry.to"
            custom
          >
            <SheetClose as-child>
              <a
                :href="href"
                :aria-current="isActive ? 'page' : undefined"
                :class="isActive ? 'bg-accent font-medium text-accent-foreground' : 'text-muted-foreground'"
                class="flex items-center gap-3 rounded-md px-3 py-2 hover:bg-accent hover:text-accent-foreground focus-visible:outline-2 focus-visible:outline-ring"
                @click="navigate"
              >
                <component
                  :is="entry.icon"
                  class="size-4"
                />
                {{ entry.label }}
              </a>
            </SheetClose>
          </RouterLink>
        </nav>
      </SheetContent>
    </Sheet>

    <RouterLink
      to="/flows"
      class="shrink-0 rounded-sm focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring"
    >
      <span class="block md:hidden"><AppLogo variant="icon" /></span>
      <span class="hidden md:block"><AppLogo variant="full" /></span>
    </RouterLink>

    <nav
      class="hidden h-full min-w-0 flex-1 items-stretch gap-4 text-sm whitespace-nowrap md:flex"
      aria-label="Main navigation"
    >
      <RouterLink
        v-for="entry in primary"
        :key="entry.to"
        v-slot="{ href, navigate, isActive }"
        :to="entry.to"
        custom
      >
        <a
          :href="href"
          :aria-current="isActive ? 'page' : undefined"
          :class="isActive ? 'router-link-active font-medium text-foreground' : 'text-muted-foreground'"
          class="relative flex items-center hover:text-foreground focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring [&.router-link-active]:after:absolute [&.router-link-active]:after:inset-x-0 [&.router-link-active]:after:-bottom-px [&.router-link-active]:after:h-0.5 [&.router-link-active]:after:bg-primary"
          @click="navigate"
        >{{ entry.label }}</a>
      </RouterLink>
    </nav>

    <div class="ml-auto flex shrink-0 items-center gap-1">
      <DropdownMenuRoot v-if="wide && tenants.length > 1">
        <DropdownMenuTrigger as-child>
          <Button
            variant="ghost"
            size="sm"
            class="max-w-40"
            :disabled="switching"
            :aria-label="`Active tenant: ${activeTenant}`"
            :title="activeTenant"
          >
            <span class="truncate">{{ activeTenant }}</span>
            <ChevronDown class="size-3.5 text-muted-foreground" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent
            :class="menuClass"
            align="end"
            :side-offset="6"
            :collision-padding="8"
          >
            <TenantMenuItems
              :tenants="tenants"
              :active-tenant-id="auth.user.tenantId"
              :disabled="switching"
              @select="switchTenant"
            />
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>

      <DropdownMenuRoot>
        <DropdownMenuTrigger as-child>
          <Button
            variant="ghost"
            size="sm"
            class="gap-1 px-1 has-[>svg]:px-1"
            aria-label="Account menu"
          >
            <span
              class="grid size-7 place-items-center rounded-full bg-primary/10 text-xs font-semibold text-primary"
              aria-hidden="true"
            >
              <template v-if="initials">{{ initials }}</template>
              <User v-else />
            </span>
            <ChevronDown class="size-3.5 text-muted-foreground" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuPortal>
          <DropdownMenuContent
            :class="menuClass"
            align="end"
            :side-offset="6"
            :collision-padding="8"
          >
            <DropdownMenuLabel class="px-2 py-1.5 wrap-anywhere">
              <div class="font-semibold">
                {{ displayName }}
              </div>
              <div class="text-xs text-muted-foreground">
                {{ auth.user.email }}
              </div>
              <div class="mt-1 text-xs text-muted-foreground capitalize">
                {{ auth.user.role }}
              </div>
            </DropdownMenuLabel>
            <DropdownMenuSeparator class="my-1 h-px bg-border" />
            <DropdownMenuItem
              v-for="entry in settings"
              :key="entry.to"
              :class="[itemClass, 'aria-[current=page]:bg-accent aria-[current=page]:font-medium']"
              as-child
            >
              <RouterLink :to="entry.to">
                <component :is="entry.icon" />
                {{ entry.label }}
              </RouterLink>
            </DropdownMenuItem>
            <template v-if="!wide && tenants.length > 1">
              <DropdownMenuSeparator class="my-1 h-px bg-border" />
              <TenantMenuItems
                :tenants="tenants"
                :active-tenant-id="auth.user.tenantId"
                :disabled="switching"
                @select="switchTenant"
              />
            </template>
            <DropdownMenuSeparator class="my-1 h-px bg-border" />
            <DropdownMenuItem
              :class="itemClass"
              @select="logout"
            >
              <LogOut /> Log out
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenuPortal>
      </DropdownMenuRoot>
    </div>
  </header>
</template>
