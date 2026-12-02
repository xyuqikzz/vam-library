<template>
  <div class="app-layout">
    <div v-if="visibleStartupError" class="startup-error-overlay">
      <div class="startup-error-card">
        <strong>{{ t('ui.startupProblem') }}</strong>
        <p>{{ visibleStartupError }}</p>
        <div class="startup-error-actions">
          <UiButton variant="secondary" @click="openSettings">{{ t('ui.openSettings') }}</UiButton>
          <UiButton variant="primary" @click="retryStartup">{{ t('ui.retry') }}</UiButton>
        </div>
      </div>
    </div>
    <div v-if="showLibraryLoading" class="global-loading-overlay">
      <div class="global-loading-card">
        <div class="global-loading-head">
          <strong>{{ loadingTitle }}</strong>
          <span>{{ $t('common.loading') }}</span>
        </div>
        <p class="global-loading-text">{{ loadingDescription }}</p>
        <div class="global-loading-progress">
          <div class="global-loading-progress-bar" />
        </div>
      </div>
    </div>
    <AppSidebar />
    <div class="main-area">
      <div v-if="visibleUpdateBanner" class="app-update-banner" role="status">
        <div class="app-update-banner-text">
          <strong>
            {{ t('settings.appUpdateBanner', { latest: visibleUpdateBanner.latestVersion, current: visibleUpdateBanner.currentVersion }) }}
          </strong>
          <span v-if="visibleUpdateBanner.pluginUpdateIncluded" class="app-update-banner-plugin">
            {{ t('settings.appUpdateBannerPlugin') }}
          </span>
        </div>
        <div class="app-update-banner-actions">
          <UiButton size="sm" variant="primary" @click="openReleaseDownload(visibleUpdateBanner.releaseUrl)">
            {{ t('settings.appUpdateDownload') }}
          </UiButton>
          <UiButton size="sm" variant="secondary" @click="router.push('/settings')">
            {{ t('settings.appUpdateViewSettings') }}
          </UiButton>
          <UiButton
            size="sm"
            variant="ghost"
            icon="close"
            icon-only
            :aria-label="t('settings.appUpdateDismiss')"
            @click="dismissUpdateBanner(visibleUpdateBanner.latestVersion)"
          />
        </div>
      </div>
      <main class="main-content">
        <router-view v-slot="{ Component, route }">
          <Transition
            name="fade"
            mode="out-in"
            @before-enter="() => onTransitionBeforeEnter(route.fullPath)"
            @enter="() => onTransitionEnter(route.fullPath)"
            @after-enter="() => onTransitionAfterEnter(route.fullPath)"
          >
            <keep-alive>
              <component :is="Component" :key="route.fullPath" />
            </keep-alive>
          </Transition>
        </router-view>
      </main>
    </div>
    <!-- Toast notifications -->
    <Toast ref="toastEl" />
    <ConfirmHost />
    <ExternalImportPrompt :ready="startupReady" />
  </div>
</template>

<script setup lang="ts">
import UiButton from '@/components/ui/UiButton.vue'
import { computed, onMounted, ref, nextTick, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useRouter } from 'vue-router'
import { useAppStore } from '@/stores/app'
import { useLocalLibraryStore } from '@/stores/localLibrary'
import { useFavoritesStore } from '@/stores/favorites'
import { invalidateResourceCache } from '@/utils/resourceCache'
import { storeToRefs } from 'pinia'
import { toastRef } from '@/composables/useNotification'
import { useI18n } from 'vue-i18n'
import AppSidebar from './AppSidebar.vue'
import Toast from '@/components/common/Toast.vue'
import ConfirmHost from '@/components/ui/ConfirmHost.vue'
import ExternalImportPrompt from '@/components/ExternalImportPrompt.vue'

const appStore = useAppStore()
const localLibraryStore = useLocalLibraryStore()
const favoritesStore = useFavoritesStore()
watch(() => [appStore.vamRootPath, localLibraryStore.revision], () => invalidateResourceCache())
const { state: localLibraryState, loading: localLibraryLoading, error: localLibraryError } = storeToRefs(localLibraryStore)
const { t } = useI18n()

const toastEl = ref<InstanceType<typeof Toast> | null>(null)
const startupError = ref<string | null>(null)
const startupReady = ref(false)
interface StartupAppUpdateInfo {
  currentVersion: string
  latestVersion: string
  hasUpdate: boolean
  releaseUrl: string
  pluginUpdateIncluded: boolean
}
const DISMISSED_UPDATE_KEY = 'vamlibrary:dismissed-app-update'
const startupUpdateInfo = ref<StartupAppUpdateInfo | null>(null)
const dismissedUpdateVersion = ref<string>((() => {
  try {
    return window.localStorage?.getItem(DISMISSED_UPDATE_KEY) || ''
  } catch {
    return ''
  }
})())
const visibleUpdateBanner = computed(() => {
  const info = startupUpdateInfo.value
  if (!info || !info.hasUpdate) return null
  if (dismissedUpdateVersion.value === info.latestVersion) return null
  return info
})
function dismissUpdateBanner(version: string) {
  dismissedUpdateVersion.value = version
  try {
    window.localStorage?.setItem(DISMISSED_UPDATE_KEY, version)
  } catch {
    // 忽略受限环境下的 localStorage 写入失败
  }
}
async function openReleaseDownload(url: string) {
  try {
    const { openUrl } = await import('@tauri-apps/plugin-opener')
    await openUrl(url)
  } catch {
    router.push('/settings')
  }
}
async function checkStartupAppUpdate() {
  try {
    const info = await invoke<StartupAppUpdateInfo>('check_app_update')
    if (info && info.hasUpdate) {
      startupUpdateInfo.value = info
    }
  } catch {
    // 启动自动检查仅作非侵入提醒，离线或限流时安静跳过
  }
}

const router = useRouter()
const scrollPositions = ref(new Map<string, {
  mainContent?: number
  localScrollable?: number
  hubScrollable?: number
}>())

const showLibraryLoading = computed(() => localLibraryLoading.value)
const visibleStartupError = computed(() => startupError.value || localLibraryError.value)

const loadingTitle = computed(() => {
  if (localLibraryState.value === 'indexing') return t('common.updatingData')
  if (localLibraryState.value === 'scanning') return t('common.syncingData')
  return t('common.fetchingData')
})

const loadingDescription = computed(() => {
  if (localLibraryState.value === 'indexing') return t('common.updatingDataDesc')
  if (localLibraryState.value === 'scanning') return t('common.syncingDataDesc')
  return t('common.fetchingDataDesc')
})

function saveScrollPosition(path: string) {
  const mainContent = document.querySelector('.main-content')
  const localScrollable = document.querySelector('.resource-content-scrollable')
  const hubScrollable = document.querySelector('.hub-content-scroll')

  const positions: { mainContent?: number, localScrollable?: number, hubScrollable?: number } = {}

  if (mainContent) {
    positions.mainContent = mainContent.scrollTop
  }
  if (localScrollable) {
    positions.localScrollable = localScrollable.scrollTop
  }
  if (hubScrollable) {
    positions.hubScrollable = hubScrollable.scrollTop
  }

  scrollPositions.value.set(path, positions)
}

function restoreScroll(path: string) {
  const positions = scrollPositions.value.get(path)
  if (!positions) return

  const doRestore = () => {
    let restored = false
    if (positions.mainContent !== undefined) {
      const el = document.querySelector('.main-content')
      if (el) {
        el.scrollTop = positions.mainContent
        restored = true
      }
    }
    if (positions.localScrollable !== undefined) {
      const el = document.querySelector('.resource-content-scrollable')
      if (el) {
        el.scrollTop = positions.localScrollable
        restored = true
      }
    }
    if (positions.hubScrollable !== undefined) {
      const el = document.querySelector('.hub-content-scroll')
      if (el) {
        el.scrollTop = positions.hubScrollable
        restored = true
      }
    }
    return restored
  }

  doRestore()
  nextTick(() => {
    doRestore()
  })
  setTimeout(() => {
    doRestore()
  }, 50)
  setTimeout(() => {
    doRestore()
  }, 150)
}

router.beforeEach((_to, from) => {
  saveScrollPosition(from.fullPath)
})

function onTransitionBeforeEnter(path: string) {
  restoreScroll(path)
}

function onTransitionEnter(path: string) {
  restoreScroll(path)
}

function onTransitionAfterEnter(path: string) {
  restoreScroll(path)
}

async function bootstrapApp() {
  startupError.value = null
  toastRef.value = toastEl.value as any
  await appStore.setupScanListener()
  await localLibraryStore.startListeners()
  await appStore.loadSettings()
  favoritesStore.start()
  startupReady.value = true

  window.requestAnimationFrame(() => {
    window.requestAnimationFrame(() => {
      void localLibraryStore.ensureLoaded().then(() => {
        if (appStore.autoScan && appStore.vamRootPath && !appStore.isScanning) {
          appStore.startScan(appStore.vamRootPath).catch((err) => {
            console.error('Failed auto-scan on startup:', err)
          })
        }
      }).catch((err) => {
        console.error('Failed to load local library:', err)
        startupError.value = String(err)
      })
    })
  })
}

async function retryStartup() {
  await bootstrapApp().catch((err) => {
    startupError.value = String(err)
  })
}

function openSettings() {
  startupError.value = null
  router.push('/settings')
}

onMounted(async () => {
  void checkStartupAppUpdate()
  await bootstrapApp().catch((err) => {
    console.error('Failed to start app:', err)
    startupError.value = String(err)
  })
})
</script>

<style scoped>
.app-layout {
  position: relative;
  display: flex;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  background: var(--bg-base);
  padding: var(--app-gutter);
  gap: var(--app-gutter);
  overflow: hidden;
}

.app-update-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-stack);
  flex-wrap: wrap;
  padding: var(--space-2) var(--space-page-x);
  background: var(--bg-elevated);
  border-bottom: 1px solid var(--border-subtle);
  flex-shrink: 0;
}

.app-update-banner-text {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-stack);
  font-size: var(--text-sm);
  color: var(--text-primary);
}

.app-update-banner-plugin {
  display: inline-flex;
  align-items: center;
  min-height: 22px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  background: var(--color-warning-bg);
  color: var(--color-warning);
  font-size: var(--text-xs);
  font-weight: var(--font-semibold);
}

.app-update-banner-actions {
  display: flex;
  align-items: center;
  gap: var(--space-item);
}

.startup-error-overlay {
  position: absolute;
  inset: 0;
  z-index: 800;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: var(--space-6);
  background: var(--bg-overlay);
}

.startup-error-card {
  width: min(460px, 100%);
  padding: var(--space-5);
  border: none;
  border-radius: var(--radius-lg);
  background: var(--bg-surface);
  box-shadow: none;
}

.startup-error-card strong {
  display: block;
  margin-bottom: var(--space-2);
  color: var(--color-error);
  font-size: var(--text-lg);
}

.startup-error-card p {
  margin-bottom: var(--space-4);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  line-height: 1.6;
  user-select: text;
}

.startup-error-actions {
  display: flex;
  justify-content: flex-end;
  gap: var(--space-2);
}

.global-loading-overlay {
  position: absolute;
  inset: 0;
  z-index: 650;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: var(--space-6);
  background: var(--bg-overlay);
}

.global-loading-card {
  width: min(420px, 100%);
  padding: var(--space-5);
  border: none;
  border-radius: var(--radius-xl);
  background: var(--bg-surface);
  box-shadow: none;
}

.global-loading-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  margin-bottom: var(--space-2);
}

.global-loading-head strong {
  color: var(--text-primary);
  font-size: var(--text-md);
}

.global-loading-head span,
.global-loading-text {
  color: var(--text-secondary);
  font-size: var(--text-sm);
}

.global-loading-text {
  margin-bottom: var(--space-4);
  line-height: 1.6;
}

.global-loading-progress {
  position: relative;
  overflow: hidden;
  height: 6px;
  border-radius: var(--radius-full);
  background: var(--bg-active);
}

.global-loading-progress-bar {
  position: absolute;
  inset: 0 auto 0 -35%;
  width: 35%;
  border-radius: inherit;
  background: var(--accent-gradient);
  animation: global-progress-slide 1.15s ease-in-out infinite;
}

@keyframes global-progress-slide {
  0% {
    transform: translateX(0);
  }

  100% {
    transform: translateX(420%);
  }
}

.main-area {
  background: var(--bg-surface);
  border-radius: var(--radius-shell);
  overflow: hidden;
  flex: 1;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
}

.main-content {
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: 0;
}
</style>
