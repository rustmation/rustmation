import { createRouter, createWebHistory } from 'vue-router'

import { onSessionExpired } from './api/session'
import { setPageTitle } from './lib/pageTitle'
import { useAuthStore } from './stores/auth'

declare module 'vue-router' {
  interface RouteMeta {
    title?: string
    public?: boolean
    editor?: boolean
    admin?: boolean
    installationAdmin?: boolean
  }
}

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', redirect: '/flows' },
    { path: '/login', name: 'login', component: () => import('./views/LoginView.vue'), meta: { title: 'Sign in', public: true } },
    { path: '/invite', name: 'invite', component: () => import('./views/InvitationView.vue'), meta: { title: 'Invitation', public: true } },
    {
      path: '/flows',
      children: [
        { path: '', name: 'flows', component: () => import('./views/FlowList.vue'), meta: { title: 'Flows' } },
        { path: ':id', name: 'flow', component: () => import('./views/FlowEditor.vue'), props: true, meta: { title: 'Flow editor' } },
      ],
    },
    { path: '/credentials', name: 'credentials', component: () => import('./views/CredentialsView.vue'), meta: { title: 'Credentials', editor: true } },
    { path: '/environments', name: 'environments', component: () => import('./views/EnvironmentsView.vue'), meta: { title: 'Environments', editor: true } },
    { path: '/plugins', name: 'plugins', component: () => import('./views/PluginsView.vue'), meta: { title: 'Plugins', admin: true } },
    { path: '/team', name: 'team', component: () => import('./views/TeamView.vue'), meta: { title: 'Team', admin: true } },
    { path: '/api-tokens', name: 'api-tokens', component: () => import('./views/ApiTokensView.vue'), meta: { title: 'API tokens' } },
    { path: '/system', name: 'system', component: () => import('./views/SystemView.vue'), meta: { title: 'System', installationAdmin: true } },
    // Review page for node icons, only in dev builds.
    ...(import.meta.env.DEV
      ? [{ path: '/dev/icons', name: 'dev-icons', component: () => import('./views/IconGalleryView.vue'), meta: { title: 'Icon gallery', public: true } }]
      : []),
  ],
})

// Only public routes can be opened without a session.
router.beforeEach(async (to) => {
  const auth = useAuthStore()
  await auth.restore()
  if (to.meta.public) return auth.loggedIn && to.name === 'login' ? '/flows' : true
  if (!auth.loggedIn) return { name: 'login', query: { redirect: to.fullPath } }
  if (to.meta.installationAdmin && !auth.installationAdmin) return '/flows'
  if ((to.meta.admin && !auth.administrator) || (to.meta.editor && !auth.editor)) return '/flows'
  return true
})

router.afterEach((to, _, failure) => {
  if (!failure) setPageTitle(to.meta.title)
})

onSessionExpired(() => {
  useAuthStore().clear()
  const current = router.currentRoute.value
  if (!current.meta.public) void router.push({ name: 'login', query: { redirect: current.fullPath } })
})
