<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { toast } from 'vue-sonner'

import { errorMessage, teamClient } from '@/api/client'
import SimpleSelect from '@/components/SimpleSelect.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import type { AuditEvent, TeamMember, TenantMembership } from '@/gen/rustmation/v1/team_pb'
import { adminSettingsPath } from '@/lib/navigation'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const members = ref<TeamMember[]>([])
const tenant = ref<TenantMembership>()
const events = ref<AuditEvent[]>([])
const page = ref(0)
const pageSize = 25
const email = ref('')
const inviteRole = ref<string | undefined>('viewer')
const inviteLink = ref('')
const name = ref('')
const slug = ref('')
const busy = ref(false)
const owner = computed(() => auth.user?.role === 'owner')
const roles = ['viewer', 'operator', 'editor', 'admin', 'owner'].map((value) => ({ value, label: value }))
const inviteRoles = computed(() => roles.slice(0, owner.value ? 4 : 3))

async function loadTeam() {
  const [team, membership] = await Promise.all([teamClient.listMembers({}), teamClient.listTenants({})])
  members.value = team.members
  tenant.value = membership.tenants.find(({ id }) => id === auth.user?.tenantId)
}

async function loadAudit(index: number) {
  const response = await teamClient.listAuditEvents({ offset: index * pageSize, limit: pageSize })
  events.value = response.events
  page.value = index
}

async function action(work: () => Promise<void>) {
  if (busy.value) return
  busy.value = true
  try {
    await work()
  } catch (error) {
    toast.error(errorMessage(error))
  } finally {
    busy.value = false
  }
}

onMounted(() => action(async () => { await Promise.all([loadTeam(), loadAudit(0)]) }))

function invite() {
  return action(async () => {
    inviteLink.value = ''
    const { token } = await teamClient.invite({ email: email.value, role: inviteRole.value ?? 'viewer' })
    inviteLink.value = `${window.location.origin}/invite#${token}`
    email.value = ''
    await loadAudit(0)
  })
}

function setRole(member: TeamMember, role: string | undefined) {
  if (role === undefined || member.role === role) return
  return action(async () => {
    await teamClient.setMember({ userId: member.id, role })
    if (member.id === auth.user?.id) { window.location.replace('/flows'); return }
    await Promise.all([loadTeam(), loadAudit(0)])
  })
}

function createTenant() {
  return action(async () => {
    const { tenantId } = await teamClient.createTenant({ name: name.value, slug: slug.value })
    await teamClient.switchTenant({ tenantId })
    window.location.replace(`${adminSettingsPath}/team`)
  })
}

function toggleLocalLogin() {
  const enabled = !tenant.value?.localLogin
  return action(async () => {
    await teamClient.setLocalLogin({ enabled })
    await Promise.all([loadTeam(), loadAudit(0)])
  })
}

function exportAudit() {
  return action(async () => {
    const records: AuditEvent[] = []
    let rows: AuditEvent[]
    do {
      rows = (await teamClient.listAuditEvents({ offset: records.length, limit: 200 })).events
      records.push(...rows)
    } while (rows.length === 200)
    const url = URL.createObjectURL(new Blob([JSON.stringify(records, null, 2)], { type: 'application/json' }))
    const link = document.createElement('a')
    link.href = url
    link.download = 'rustmation-audit.json'
    link.click()
    URL.revokeObjectURL(url)
  })
}
</script>

<template>
  <div>
    <div class="mx-auto max-w-5xl space-y-8 p-6">
      <h1 class="text-2xl font-semibold">
        {{ tenant?.name ?? 'Team' }}
      </h1>
      <section class="space-y-3">
        <h2 class="text-lg font-semibold">
          Members
        </h2>
        <ul class="divide-y rounded border">
          <li
            v-for="member in members"
            :key="member.id"
            class="flex items-center gap-3 p-3"
          >
            <div class="min-w-0 flex-1">
              <p class="truncate font-medium">
                {{ member.displayName || member.email }}
              </p>
              <p class="truncate text-sm text-muted-foreground">
                {{ member.email }}
              </p>
            </div>
            <div
              v-if="owner || !['admin', 'owner'].includes(member.role)"
              class="w-28"
            >
              <SimpleSelect
                :aria-label="`Role for ${member.email}`"
                :options="owner ? roles : inviteRoles"
                :model-value="member.role"
                :disabled="busy"
                @update:model-value="setRole(member, $event)"
              />
            </div>
            <span
              v-else
              class="text-sm"
            >{{ member.role }}</span>
            <Button
              v-if="member.id !== auth.user?.id && (owner || !['admin', 'owner'].includes(member.role))"
              size="sm"
              variant="outline"
              :disabled="busy"
              @click="setRole(member, '')"
            >
              Remove
            </Button>
          </li>
        </ul>
        <form
          class="flex flex-wrap items-end gap-3"
          @submit.prevent="invite"
        >
          <div class="space-y-2">
            <Label for="invite-email">Invite by email</Label>
            <Input
              id="invite-email"
              v-model="email"
              type="email"
              required
            />
          </div>
          <div class="w-28 space-y-2">
            <Label for="invite-role">Role</Label>
            <SimpleSelect
              id="invite-role"
              v-model="inviteRole"
              :options="inviteRoles"
              size="default"
            />
          </div>
          <Button
            type="submit"
            :disabled="busy"
          >
            Create invite
          </Button>
        </form>
        <div
          v-if="inviteLink"
          class="max-w-xl space-y-2"
        >
          <Label for="invite-link">Invitation link (expires in seven days)</Label>
          <Input
            id="invite-link"
            :model-value="inviteLink"
            readonly
          />
        </div>
      </section>
      <section
        v-if="owner && tenant"
        class="space-y-3"
      >
        <h2 class="text-lg font-semibold">
          Sign-in policy
        </h2>
        <Button
          variant="outline"
          :disabled="busy"
          @click="toggleLocalLogin"
        >
          {{ tenant.localLogin ? 'Require single sign-on' : 'Allow password sign-in' }}
        </Button>
      </section>
      <section
        v-if="auth.user?.superAdmin"
        class="space-y-3"
      >
        <h2 class="text-lg font-semibold">
          Create a tenant
        </h2>
        <form
          class="flex flex-wrap items-end gap-3"
          @submit.prevent="createTenant"
        >
          <div class="space-y-2">
            <Label for="tenant-name">Name</Label>
            <Input
              id="tenant-name"
              v-model="name"
              required
            />
          </div>
          <div class="space-y-2">
            <Label for="tenant-slug">Slug</Label>
            <Input
              id="tenant-slug"
              v-model="slug"
              required
            />
          </div>
          <Button
            type="submit"
            :disabled="busy"
          >
            Create tenant
          </Button>
        </form>
      </section>
      <section class="space-y-3">
        <div class="flex items-center justify-between">
          <h2 class="text-lg font-semibold">
            Audit log
          </h2>
          <Button
            variant="outline"
            size="sm"
            :disabled="busy"
            @click="exportAudit"
          >
            Export JSON
          </Button>
        </div>
        <ul class="divide-y rounded border">
          <li
            v-for="event in events"
            :key="event.id"
            class="flex flex-wrap items-center gap-3 p-3 text-sm"
          >
            <time :datetime="event.createdAt">{{ new Date(event.createdAt).toLocaleString() }}</time>
            <span class="font-medium">{{ event.action }}</span>
            <span
              v-if="event.targetId"
              class="text-muted-foreground"
            >{{ event.targetId }}</span>
          </li>
          <li
            v-if="!events.length"
            class="p-3 text-sm text-muted-foreground"
          >
            No events on this page.
          </li>
        </ul>
        <div class="flex gap-2">
          <Button
            variant="outline"
            size="sm"
            :disabled="busy || page === 0"
            @click="action(() => loadAudit(page - 1))"
          >
            Previous
          </Button>
          <Button
            variant="outline"
            size="sm"
            :disabled="busy || events.length < pageSize"
            @click="action(() => loadAudit(page + 1))"
          >
            Next
          </Button>
        </div>
      </section>
    </div>
  </div>
</template>
