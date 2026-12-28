<script setup lang="ts">
/**
 * 一体式无边框自定义应用标题栏（Unified Desktop Titlebar）
 * 融合原系统标题栏与顶部工具栏为单层：左侧展示应用图标、品牌名与当前域子标签，
 * 中部提供拖拽热区与居中 Ctrl+K 命令中心，右侧聚合游戏目录快切、主题切换与 Windows 11 贴边通高窗口三键。
 */
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { storeToRefs } from 'pinia'
import { getCurrentWindow } from '@tauri-apps/api/window'
import Icon from '@/components/ui/Icon.vue'
import UiMenu, { type MenuItem } from '@/components/ui/UiMenu.vue'
import type { IconName } from '@/components/ui/icons'
import { useAppStore } from '@/stores/app'
import { useDownloadStore } from '@/stores/download'

const props = withDefaults(defineProps<{ scrolled?: boolean }>(), { scrolled: false })
const emit = defineEmits<{
  openCommand: []
  maximizedChange: [value: boolean]
}>()

const route = useRoute()
const router = useRouter()
const { t } = useI18n()
const appStore = useAppStore()
const downloadStore = useDownloadStore()
const { vamInstances, activeInstanceId, vamRootPath, lightTheme } = storeToRefs(appStore)
const activeDownloads = computed(() => downloadStore.activeAndPendingCount)
const isTauriDesktop = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
const isMaximized = ref(false)
// 桌面端默认即为无原生标题栏模式，避免首帧三键晚出现导致抖动；纯浏览器预览下保持隐藏
const decorated = ref(!isTauriDesktop)
let unlistenResize: (() => void) | null = null

function updateMaximized(next: boolean) {
  if (isMaximized.value === next) return
  isMaximized.value = next
  emit('maximizedChange', next)
}

onMounted(async () => {
  if (!isTauriDesktop) return
  try {
    const win = getCurrentWindow()
    try {
      decorated.value = await win.isDecorated()
    } catch {
      // 保留桌面端默认无原生标题栏状态
    }
    try {
      updateMaximized(await win.isMaximized())
    } catch {
      // 测试或受限环境静默忽略
    }
    try {
      unlistenResize = await win.onResized(async () => {
        try {
          updateMaximized(await win.isMaximized())
        } catch {
          // 静默忽略窗口状态查询异常
        }
      })
    } catch {
      // 静默忽略事件订阅异常
    }
  } catch {
    // 非 Tauri 运行环境静默忽略
  }
})

onUnmounted(() => {
  unlistenResize?.()
  unlistenResize = null
})

interface DomainTab {
  route: string
  label: string
  icon: IconName
  badge?: number
}

const libraryTabs = computed<DomainTab[]>(() => [
  { route: '/packages', label: t('sidebar.packages'), icon: 'package' },
  { route: '/appearances', label: t('sidebar.appearances'), icon: 'user' },
  { route: '/scenes', label: t('sidebar.scenes'), icon: 'star' },
])

const onlineTabs = computed<DomainTab[]>(() => [
  { route: '/online', label: t('sidebar.onlineHub'), icon: 'globe' },
  {
    route: '/download',
    label: t('sidebar.downloadCenter'),
    icon: 'download',
    badge: activeDownloads.value,
  },
])

const toolTabs = computed<DomainTab[]>(() => [
  { route: '/profiles', label: t('sidebar.profiles'), icon: 'play' },
  { route: '/dependency-completion', label: t('sidebar.dependencyCompletion'), icon: 'link' },
  { route: '/cleanup', label: t('ui.cleanup'), icon: 'filter' },
  { route: '/deduplication', label: t('sidebar.deduplication'), icon: 'copy' },
  { route: '/migration', label: t('sidebar.migration'), icon: 'move' },
  { route: '/ingestion', label: t('sidebar.ingestion'), icon: 'upload' },
  { route: '/vam-prefs', label: t('sidebar.vamPrefs'), icon: 'settings' },
  { route: '/trash', label: t('sidebar.trash'), icon: 'trash' },
])

const currentDomainTabs = computed<DomainTab[]>(() => {
  const path = route.path
  if (libraryTabs.value.some((item) => item.route === path)) return libraryTabs.value
  if (onlineTabs.value.some((item) => item.route === path)) return onlineTabs.value
  if (toolTabs.value.some((item) => item.route === path)) return toolTabs.value
  return []
})

const activeInstanceLabel = computed(() => {
  const active = vamInstances.value.find((item) => item.id === activeInstanceId.value)
  if (active?.name) return active.name
  if (vamRootPath.value) {
    const parts = vamRootPath.value.split(/[/\\]/).filter(Boolean)
    return parts[parts.length - 1] || vamRootPath.value
  }
  return t('spatial.cockpitUnconfigured')
})

const instanceMenuOpen = ref(false)
const instanceAnchor = ref<HTMLElement | null>(null)
const instanceMenuItems = computed<MenuItem[]>(() =>
  vamInstances.value.map((inst) => ({
    value: inst.id,
    label: inst.name,
    icon: 'folder' as IconName,
    checked: inst.id === activeInstanceId.value,
  })),
)

function onInstanceClick(event: MouseEvent) {
  if (vamInstances.value.length <= 1) {
    router.push('/settings')
    return
  }
  instanceAnchor.value = event.currentTarget as HTMLElement
  instanceMenuOpen.value = !instanceMenuOpen.value
}

async function selectInstance(item: MenuItem) {
  if (item.value === activeInstanceId.value) return
  try {
    await appStore.saveInstances(vamInstances.value, item.value)
  } catch (err) {
    console.error('切换游戏目录失败:', err)
  }
}

async function toggleTheme() {
  const next = lightTheme.value ? 'dark' : 'light'
  try {
    await appStore.setTheme(next)
  } catch (err) {
    console.error('切换主题失败:', err)
  }
}

// 窗口控制：仅在桌面环境用户主动操作时调用 Tauri 窗口 API
async function minimizeWindow() {
  if (!isTauriDesktop) return
  try {
    await getCurrentWindow().minimize()
  } catch {
    // 浏览器预览或测试环境静默忽略
  }
}

async function toggleMaximizeWindow() {
  if (!isTauriDesktop) return
  try {
    const win = getCurrentWindow()
    await win.toggleMaximize()
    updateMaximized(await win.isMaximized())
  } catch {
    updateMaximized(!isMaximized.value)
  }
}

async function closeWindow() {
  if (!isTauriDesktop) return
  try {
    await getCurrentWindow().close()
  } catch {
    // 浏览器预览或测试环境静默忽略
  }
}
</script>

<template>
  <header
    class="app-titlebar"
    :class="{ 'is-scrolled': props.scrolled, 'is-undecorated': !decorated, 'is-maximized': isMaximized }"
    data-tauri-drag-region="deep"
  >
    <!-- 左区：应用图标、品牌名与胶囊分段子标签 -->
    <div class="titlebar-left">
      <div class="brand-mark">
        <img
          src="/logo-icon.png"
          alt=""
          class="brand-logo"
          aria-hidden="true"
          draggable="false"
        >
        <strong class="brand-name">{{ t('app.name') }}</strong>
      </div>

      <nav
        v-if="currentDomainTabs.length"
        class="domain-nav"
        data-tauri-drag-region="false"
        :aria-label="t('app.name')"
      >
        <button
          v-for="tab in currentDomainTabs"
          :key="tab.route"
          type="button"
          class="domain-tab"
          :class="{ active: route.path === tab.route }"
          :aria-current="route.path === tab.route ? 'page' : undefined"
          :aria-label="tab.label" :title="tab.label"
          @click="router.push(tab.route)"
        >
          <Icon :name="tab.icon" :size="16" />
          <span>{{ tab.label }}</span>
          <span v-if="tab.badge && tab.badge > 0" class="tab-badge">{{ tab.badge }}</span>
        </button>
      </nav>
    </div>

    <!-- 中区：可拖拽留白与居中紧凑 Ctrl+K 命令触发框 -->
    <div class="titlebar-center">
      <button
        type="button"
        class="command-trigger"
        :aria-label="t('spatial.commandButton')"
        @click="emit('openCommand')"
      >
        <Icon name="search" :size="15" />
        <span class="command-text">{{ t('spatial.commandButton') }}</span>
        <kbd class="command-kbd">Ctrl K</kbd>
      </button>
    </div>

    <!-- 右区：目录快切、主题切换、分隔线与 Windows 11 贴边通高窗口控制三键 -->
    <div class="titlebar-right">
      <button
        type="button"
        class="titlebar-chip instance-trigger"
        :title="vamRootPath || t('spatial.cockpitUnconfigured')"
        :aria-label="t('spatial.switchInstance')"
        :aria-haspopup="vamInstances.length > 1 ? 'menu' : undefined"
        :aria-expanded="vamInstances.length > 1 ? instanceMenuOpen : undefined"
        @click="onInstanceClick"
      >
        <span class="status-dot" :class="{ ready: Boolean(vamRootPath) }" aria-hidden="true" />
        <span class="instance-label">{{ activeInstanceLabel }}</span>
        <Icon v-if="vamInstances.length > 1" name="chevron-down" :size="12" />
      </button>

      <button
        type="button"
        class="titlebar-icon-btn"
        :title="t('spatial.toggleTheme')"
        :aria-label="t('spatial.toggleTheme')"
        @click="toggleTheme"
      >
        <Icon :name="lightTheme ? 'moon' : 'sun'" :size="16" />
      </button>

      <span v-if="!decorated" class="titlebar-divider" aria-hidden="true" />

      <div v-if="!decorated" class="window-controls" data-tauri-drag-region="false">
        <button
          type="button"
          class="win-btn"
          :title="t('common.minimize')"
          :aria-label="t('common.minimize')"
          @click="minimizeWindow"
        >
          <Icon name="win-minimize" :size="12" />
        </button>
        <button
          type="button"
          class="win-btn"
          :title="isMaximized ? t('common.restore') : t('common.maximize')"
          :aria-label="isMaximized ? t('common.restore') : t('common.maximize')"
          @click="toggleMaximizeWindow"
        >
          <Icon :name="isMaximized ? 'win-restore' : 'win-maximize'" :size="11" />
        </button>
        <button
          type="button"
          class="win-btn win-close"
          :title="t('common.close')"
          :aria-label="t('common.close')"
          @click="closeWindow"
        >
          <Icon name="close" :size="13" />
        </button>
      </div>
    </div>

    <UiMenu
      v-model:open="instanceMenuOpen"
      :anchor="instanceAnchor"
      :items="instanceMenuItems"
      :label="t('spatial.switchInstance')"
      placement="bottom-end"
      @select="selectInstance"
    />
  </header>
</template>

<style scoped>
.app-titlebar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  height: var(--titlebar-height);
  padding: 0 var(--space-page-x);
  background: var(--bg-surface);
  border-bottom: 1px solid transparent;
  flex-shrink: 0;
  z-index: var(--z-titlebar);
  user-select: none;
  transition:
    background-color var(--duration-base) var(--ease-out),
    border-color var(--duration-base) var(--ease-out),
    box-shadow var(--duration-base) var(--ease-out);
}

/* Windows 11 贴边通高窗口三键：右侧零留白，最大化时鼠标直甩屏幕右上角即可点中关闭 */
.app-titlebar.is-undecorated {
  padding-right: 0;
}

/* 无二级子标签时，左右两翼对称占位，使居中命令入口落于顶栏视觉中心 */
.app-titlebar:not(:has(.domain-nav)) .titlebar-left,
.app-titlebar:not(:has(.domain-nav)) .titlebar-right {
  flex: 1 1 0;
}

.app-titlebar:not(:has(.domain-nav)) .titlebar-right {
  justify-content: flex-end;
}

/* iOS 27 Uniform Scroll-Edge Toolbar：滚动内容穿过后自动过渡为清透统一玻璃顶栏 */
.app-titlebar.is-scrolled {
  background: var(--material-chrome);
  border-bottom-color: var(--border-subtle);
  box-shadow: var(--shadow-sm);
}

.titlebar-left {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  min-width: 0;
  flex: 1 1 auto;
}

.brand-mark {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  flex-shrink: 0;
}

.brand-logo {
  width: 20px;
  height: 20px;
  border-radius: var(--radius-xs);
  object-fit: contain;
  flex-shrink: 0;
  pointer-events: none;
}

.status-dot {
  width: 7px;
  height: 7px;
  border-radius: var(--radius-full);
  background: var(--text-tertiary);
  flex-shrink: 0;
}

.status-dot.ready {
  background: var(--color-success);
}

.brand-name {
  font-size: var(--text-base);
  font-weight: var(--font-semibold);
  color: var(--text-primary);
  letter-spacing: -0.01em;
  white-space: nowrap;
  pointer-events: none;
}

.domain-nav {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border-radius: var(--radius-full);
  background: var(--bg-input);
  box-shadow: inset 0 0 0 1px var(--border-subtle);
  overflow-x: auto;
  scrollbar-width: none;
  min-width: 0;
}

.domain-nav::-webkit-scrollbar {
  display: none;
}

.domain-tab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 26px;
  padding: 0 var(--space-3);
  border-radius: var(--radius-full);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--font-medium);
  white-space: nowrap;
  flex-shrink: 0;
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out),
    transform var(--duration-instant) var(--ease-spring-snappy);
}

.domain-tab:hover {
  background: var(--bg-ghost-hover);
  color: var(--text-primary);
}

.domain-tab:active {
  transform: scale(0.96);
}

.domain-tab.active {
  background: var(--obsidian-selected);
  color: var(--text-primary);
  box-shadow: var(--surface-outline);
}

.tab-badge {
  display: inline-grid;
  place-items: center;
  min-width: 16px;
  height: 16px;
  padding: 0 var(--space-1);
  border-radius: var(--radius-full);
  background: var(--accent-fill);
  color: var(--accent-ink);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  line-height: 1;
}

.titlebar-center {
  display: flex;
  align-items: center;
  justify-content: center;
  flex: 0 1 280px;
  min-width: 132px;
  height: 100%;
}

.command-trigger {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  width: 100%;
  max-width: 264px;
  height: 30px;
  padding: 0 var(--space-2) 0 var(--space-3);
  border-radius: var(--radius-full);
  background: var(--bg-input);
  box-shadow: inset 0 0 0 1px var(--border-subtle);
  color: var(--text-tertiary);
  font-size: var(--text-sm);
  white-space: nowrap;
  transition:
    background-color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    transform var(--duration-instant) var(--ease-spring-snappy);
}

.command-trigger:hover {
  background: var(--bg-control);
  box-shadow: inset 0 0 0 1px var(--border-default);
  color: var(--text-primary);
}

.command-trigger:active {
  transform: scale(0.98);
}

.command-text {
  flex: 1;
  text-align: left;
  overflow: hidden;
  text-overflow: ellipsis;
}

.command-kbd {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-keycap);
  color: var(--text-tertiary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  flex-shrink: 0;
}

.titlebar-right {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex-shrink: 0;
  height: 100%;
}

.titlebar-chip {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  height: 30px;
  padding: 0 var(--space-3);
  border-radius: var(--radius-full);
  background: var(--bg-input);
  box-shadow: inset 0 0 0 1px var(--border-subtle);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--font-medium);
  white-space: nowrap;
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    transform var(--duration-instant) var(--ease-spring-snappy);
}

.titlebar-chip:hover {
  background: var(--bg-control);
  color: var(--text-primary);
}

.titlebar-chip:active {
  transform: scale(0.97);
}

.instance-label {
  max-width: 120px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.titlebar-icon-btn {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: var(--radius-full);
  color: var(--text-secondary);
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    transform var(--duration-instant) var(--ease-spring-snappy);
}

.titlebar-icon-btn:hover {
  background: var(--bg-ghost-hover);
  color: var(--text-primary);
}

.titlebar-icon-btn:active {
  transform: scale(0.94);
}

.titlebar-divider {
  width: 1px;
  height: 16px;
  background: var(--divider);
  margin-left: var(--space-1);
  flex-shrink: 0;
}

.window-controls {
  display: flex;
  align-items: stretch;
  height: 100%;
  flex-shrink: 0;
}

.win-btn {
  display: grid;
  place-items: center;
  width: 46px;
  height: 100%;
  border-radius: var(--radius-none);
  color: var(--text-secondary);
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out);
}

.win-btn:hover {
  background: var(--bg-ghost-hover);
  color: var(--text-primary);
}

.win-btn:active {
  background: var(--bg-ghost-active);
  color: var(--text-primary);
}

.win-close:hover {
  background: var(--color-error);
  color: var(--color-error-ink);
}

.win-close:active {
  background: var(--color-destructive);
  color: var(--color-on-destructive);
}

@media (min-width: 961px) and (max-width: 1250px) {
  .domain-tab:not(.active) > span:not(.tab-badge) { display: none; }
  .domain-tab { padding-inline: var(--space-2); }
}
@media (max-width: 1120px) {
  .app-titlebar.is-undecorated:has(.domain-nav) .brand-name {
    display: none;
  }
}
@media (max-width: 800px) {
  .app-titlebar {
    padding: 0 var(--space-4);
  }
  .app-titlebar.is-undecorated {
    padding-right: 0;
  }
}

@media (max-width: 960px) {
  .titlebar-center {
    flex: 0 0 auto;
    min-width: auto;
  }
  .command-text,
  .instance-trigger {
    display: none;
  }
}
</style>
