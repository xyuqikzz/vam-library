<template>
  <div class="app-layout" :class="{ 'is-maximized': windowMaximized }">
    <div v-if="visibleStartupError" class="startup-error-overlay">
      <div class="startup-error-card obsidian-surface">
        <strong>{{ t('ui.startupProblem') }}</strong>
        <p>{{ visibleStartupError }}</p>
        <div class="startup-error-actions">
          <UiButton variant="secondary" @click="openSettings">{{ t('ui.openSettings') }}</UiButton>
          <UiButton variant="primary" @click="retryStartup">{{ t('ui.retry') }}</UiButton>
        </div>
      </div>
    </div>

    <div v-if="showLibraryLoading" class="global-loading-overlay">
      <div class="global-loading-card obsidian-surface">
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

    <!-- 单层一体式顶部标题栏 -->
    <SpatialTopBar
      :scrolled="scrollNarrative.isScrolled.value"
      @open-command="commandOpen = true"
      @maximized-change="windowMaximized = $event"
    />

    <!-- 全宽贯通舞台 -->
    <div
      class="main-area"
      :style="{ '--parallax-y': `${scrollNarrative.parallaxY.value.toFixed(1)}px` }"
      @scroll.capture="scrollNarrative.updateFromTarget($event.target)"
    >
      <div
        v-if="visibleUpdateBanner"
        class="app-update-banner obsidian-surface"
        role="status"
      >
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
            name="page-fade"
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

    <!-- 左下角启动按钮及可展开导航 -->
    <AppSidebar @open-command="commandOpen = true" />

    <!-- 全局 Ctrl+K 命令面板 -->
    <CommandPalette v-model:open="commandOpen" :entries="commandEntries" />

    <!-- 全局通知、确认框与外部拖拽导入 -->
    <Toast ref="toastEl" />
    <ConfirmHost />
    <ExternalImportPrompt :ready="startupReady" />
  </div>
</template>

<script setup lang="ts">
import UiButton from '@/components/ui/UiButton.vue'
import { computed, onMounted, onUnmounted, ref, nextTick, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useRouter } from 'vue-router'
import { useAppStore } from '@/stores/app'
import { useLocalLibraryStore } from '@/stores/localLibrary'
import { useFavoritesStore } from '@/stores/favorites'
import { invalidateResourceCache } from '@/utils/resourceCache'
import { storeToRefs } from 'pinia'
import { toastRef, useNotification } from '@/composables/useNotification'
import { useI18n } from 'vue-i18n'
import AppSidebar from './AppSidebar.vue'
import SpatialTopBar from './SpatialTopBar.vue'
import CommandPalette, { type CommandEntry } from './CommandPalette.vue'
import Toast from '@/components/common/Toast.vue'
import ConfirmHost from '@/components/ui/ConfirmHost.vue'
import ExternalImportPrompt from '@/components/ExternalImportPrompt.vue'
import { useScrollNarrative } from '@/composables/useMotion'

const appStore = useAppStore()
const localLibraryStore = useLocalLibraryStore()
const favoritesStore = useFavoritesStore()
const notify = useNotification()
const scrollNarrative = useScrollNarrative()
watch(() => [appStore.vamRootPath, localLibraryStore.revision], () => invalidateResourceCache())
const { state: localLibraryState, loading: localLibraryLoading, error: localLibraryError } = storeToRefs(localLibraryStore)
const { t } = useI18n()

const toastEl = ref<InstanceType<typeof Toast> | null>(null)
const startupError = ref<string | null>(null)
const startupReady = ref(false)
const commandOpen = ref(false)
const windowMaximized = ref(false)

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

// 聚合全局命令面板条目：快捷动作、16 个视图跳转、游戏目录切换、本地资源包检索
const commandEntries = computed<CommandEntry[]>(() => {
  const navRoutes: Array<{ path: string; label: string; section?: string; icon: CommandEntry['icon'] }> = [
    { path: '/dashboard', label: t('sidebar.dashboard'), icon: 'dashboard' },
    { path: '/packages', label: t('sidebar.packages'), section: t('spatial.domainLibrary'), icon: 'package' },
    { path: '/appearances', label: t('sidebar.appearances'), section: t('spatial.domainLibrary'), icon: 'user' },
    { path: '/scenes', label: t('sidebar.scenes'), section: t('spatial.domainLibrary'), icon: 'star' },
    { path: '/online', label: t('sidebar.onlineHub'), section: t('spatial.domainOnline'), icon: 'globe' },
    { path: '/download', label: t('sidebar.downloadCenter'), section: t('spatial.domainOnline'), icon: 'download' },
    { path: '/statistics', label: t('sidebar.statistics'), icon: 'chart' },
    { path: '/profiles', label: t('sidebar.profiles'), section: t('spatial.domainTools'), icon: 'play' },
    { path: '/dependency-completion', label: t('sidebar.dependencyCompletion'), section: t('spatial.domainTools'), icon: 'link' },
    { path: '/cleanup', label: t('ui.cleanup'), section: t('spatial.domainTools'), icon: 'filter' },
    { path: '/deduplication', label: t('sidebar.deduplication'), section: t('spatial.domainTools'), icon: 'copy' },
    { path: '/migration', label: t('sidebar.migration'), section: t('spatial.domainTools'), icon: 'move' },
    { path: '/ingestion', label: t('sidebar.ingestion'), section: t('spatial.domainTools'), icon: 'upload' },
    { path: '/vam-prefs', label: t('sidebar.vamPrefs'), section: t('spatial.domainTools'), icon: 'settings' },
    { path: '/trash', label: t('sidebar.trash'), section: t('spatial.domainTools'), icon: 'trash' },
    { path: '/settings', label: t('sidebar.settings'), icon: 'settings' },
  ]

  const actions: CommandEntry[] = [
    {
      id: 'action-scan',
      group: 'actions',
      label: t('ui.startScan'),
      subtitle: appStore.vamInstances.find(instance => instance.id === appStore.activeInstanceId)?.name,
      icon: 'refresh',
      keywords: 'scan refresh 扫描',
      run: async () => {
        if (!appStore.vamRootPath) {
          router.push('/settings')
          return
        }
        try {
          await appStore.startScan(appStore.vamRootPath)
        } catch (err) {
          notify.error(String(err), t('dashboard.scanFailed'))
        }
      },
    },
    {
      id: 'action-launch',
      group: 'actions',
      label: t('sidebar.startGame'),
      icon: 'play',
      keywords: 'launch vam game 启动 游戏',
      run: async () => {
        if (!appStore.vamRootPath) {
          notify.warning(t('onDemand.vamNotSet'))
          return
        }
        try {
          await invoke('launch_vam_direct', { vamRoot: appStore.vamRootPath })
        } catch (err) {
          notify.error(String(err))
        }
      },
    },
    {
      id: 'action-theme',
      group: 'actions',
      label: t('spatial.actionToggleTheme'),
      subtitle: appStore.theme === 'system' ? t('obsidian.system') : t(appStore.lightTheme ? 'settings.light' : 'settings.dark'),
      icon: 'globe',
      keywords: 'theme dark light 主题 深色 浅色',
      run: async () => {
        await appStore.setTheme(appStore.lightTheme ? 'dark' : 'light')
      },
    },
    {
      id: 'action-blur',
      group: 'actions',
      label: t('spatial.actionToggleBlur'),
      icon: 'image',
      keywords: 'blur preview 模糊 预览 隐私',
      run: async () => {
        await appStore.setBlurPreviews(!appStore.blurPreviews)
      },
    },
  ]

  const navItems: CommandEntry[] = navRoutes.map((item) => ({
    id: `nav-${item.path}`,
    group: 'navigate',
    label: item.label,
    subtitle: item.section,
    icon: item.icon,
    keywords: item.path.replace('/', ''),
    run: () => {
      router.push(item.path)
    },
  }))

  const instances: CommandEntry[] = appStore.vamInstances.map((inst) => ({
    id: `inst-${inst.id}`,
    group: 'instances',
    label: inst.name,
    subtitle: inst.id === appStore.activeInstanceId ? t('spatial.groupInstances') : undefined,
    icon: 'folder',
    run: async () => {
      await appStore.saveInstances(appStore.vamInstances, inst.id)
    },
  }))

  const pkgs: CommandEntry[] = localLibraryStore.packages.map((pkg) => ({
    id: `pkg-${pkg.id}`,
    group: 'packages',
    label: pkg.name,
    subtitle: `${pkg.creator} · ${pkg.id}`,
    icon: 'package',
    keywords: `${pkg.creator} ${pkg.id} ${(pkg.tags || []).join(' ')}`,
    run: () => {
      appStore.searchQuery = pkg.name
      router.push('/packages')
    },
  }))

  return [...actions, ...navItems, ...instances, ...pkgs]
})

function handleGlobalShortcut(event: KeyboardEvent) {
  if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'k') return
  if (event.defaultPrevented || event.isComposing || document.querySelector('dialog[open]')) return
  // Ctrl+Shift+K 或非输入态下的 Ctrl+K 打开全局命令中心
  const target = event.target as HTMLElement | null
  const inInput = Boolean(target && target.matches('input, textarea, select, [contenteditable="true"]'))
  if (inInput && !event.shiftKey && !commandOpen.value) return
  event.preventDefault()
  commandOpen.value = !commandOpen.value
}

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

  const positions: { mainContent?: number; localScrollable?: number; hubScrollable?: number } = {}

  if (mainContent) positions.mainContent = mainContent.scrollTop
  if (localScrollable) positions.localScrollable = localScrollable.scrollTop
  if (hubScrollable) positions.hubScrollable = hubScrollable.scrollTop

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
  nextTick(() => { doRestore() })
  setTimeout(() => { doRestore() }, 50)
  setTimeout(() => { doRestore() }, 150)
}

const removeScrollGuard = router.beforeEach((_to, from) => {
  saveScrollPosition(from.fullPath)
  scrollNarrative.resetScrollState()
})

function onTransitionBeforeEnter(path: string) { restoreScroll(path) }
function onTransitionEnter(path: string) { restoreScroll(path) }
function onTransitionAfterEnter(path: string) { restoreScroll(path) }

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
  window.addEventListener('keydown', handleGlobalShortcut)
  void checkStartupAppUpdate()
  await bootstrapApp().catch((err) => {
    console.error('Failed to start app:', err)
    startupError.value = String(err)
  })
})

onUnmounted(() => {
  removeScrollGuard()
  window.removeEventListener('keydown', handleGlobalShortcut)
})
</script>

<style scoped>
.app-layout {
  position: relative;
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  background: var(--bg-base);
  overflow: hidden;
}

.app-update-banner {
  position: fixed;
  top: calc(var(--titlebar-height) + var(--space-1));
  right: var(--space-5);
  z-index: calc(var(--z-toast) - 10);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-stack);
  flex-wrap: wrap;
  max-width: min(620px, calc(100vw - var(--space-8)));
  padding: var(--space-3) var(--space-4);
  border-radius: var(--radius-lg);
}

.app-update-banner-text {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-2);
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
  font-weight: var(--font-medium);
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
  border-radius: var(--radius-xl);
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
  height: 4px;
  border-radius: var(--radius-full);
  background: var(--bg-active);
}

.global-loading-progress-bar {
  position: absolute;
  inset: 0 auto 0 -35%;
  width: 35%;
  border-radius: inherit;
  background: var(--accent-primary);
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
  position: relative;
  background: var(--bg-surface);
  padding-left: var(--spatial-sidebar-offset);
  flex: 1;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.main-content {
  position: relative;
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  padding: 0;
}
</style>
