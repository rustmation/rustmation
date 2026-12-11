import { createPinia } from 'pinia'
import { createApp } from 'vue'

import App from './App.vue'
import { router } from './router'
import { useAppearanceStore } from './stores/appearance'
import './style.css'

const pinia = createPinia()
const app = createApp(App).use(pinia).use(router)
// Apply browser preferences immediately and resolve installation defaults before rendering the app.
void useAppearanceStore(pinia).loadDefaults().catch(() => {
  // The built-in palettes remain available if the server is offline or being upgraded.
}).finally(() => app.mount('#app'))
