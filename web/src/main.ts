import { createApp, watchEffect } from 'vue'
import App from './App.vue'
import { router } from './router'
import { saved } from './store'
import './style.css'

watchEffect(() => {
  document.documentElement.dataset.theme = saved.theme
})

createApp(App).use(router).mount('#app')
