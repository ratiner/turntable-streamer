import { createApp } from 'vue'
import './style.css'
import App from './App.vue'
import router from './router'

createApp(App).use(router).mount('#app')

// Installable app (PWA). Browsers only allow service workers on HTTPS or
// localhost; elsewhere `navigator.serviceWorker` is missing and this is skipped.
if (import.meta.env.PROD && 'serviceWorker' in navigator) {
  window.addEventListener('load', () => {
    navigator.serviceWorker.register('/sw.js').catch((e) => console.warn('service worker:', e))
  })
}
