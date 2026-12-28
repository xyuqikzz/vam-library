import { installDisplayPreferences } from './composables/useDisplayPreferences'
import { createApp } from 'vue'
import { createPinia } from 'pinia'
import i18n from './i18n'
import router from './router'
import App from './App.vue'
import { showFatalError } from './utils/startupError'
import { vMagnetic, vMarquee, vScrollReveal, vTilt } from './composables/useMotion'

import './assets/styles/variables.css'
import './assets/styles/base.css'
import './assets/styles/typography.css'
import './assets/styles/glass.css'
import './assets/styles/animations.css'
import './assets/styles/obsidian.css'

async function bootstrap() {
  const app = createApp(App)
  app.onUnmount(installDisplayPreferences())
  app.directive('scroll-reveal', vScrollReveal)
  app.directive('magnetic', vMagnetic)
  app.directive('tilt', vTilt)
  app.directive('marquee', vMarquee)

  app.config.errorHandler = (error) => {
    console.error('Vue runtime error:', error)
    showFatalError(error, i18n.global.locale.value)
  }

  app.use(createPinia())
  app.use(i18n)
  app.use(router)

  app.mount('#app')
}

window.addEventListener('error', (event) => {
  showFatalError(event.error || event.message, i18n.global.locale.value)
})

window.addEventListener('unhandledrejection', (event) => {
  showFatalError(event.reason, i18n.global.locale.value)
})

bootstrap().catch((error) => {
  console.error('Bootstrap failed:', error)
  showFatalError(error, i18n.global.locale.value)
})
