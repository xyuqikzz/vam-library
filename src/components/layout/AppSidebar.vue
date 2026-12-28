<script setup lang="ts">
import Icon from '@/components/ui/Icon.vue'
import UiMenu, { type MenuItem } from '@/components/ui/UiMenu.vue'
import UiButton from '@/components/ui/UiButton.vue'
import type { IconName } from '@/components/ui/icons'
import { useNotification } from '@/composables/useNotification'
import { computed, ref, onMounted, onUnmounted, useId } from 'vue'
import { useRouter, useRoute } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import { useDownloadStore } from '@/stores/download'
import { useAppStore } from '@/stores/app'

defineEmits<{ openCommand: [] }>()

const router = useRouter()
const route = useRoute()
const { t } = useI18n()
const notify = useNotification()

const downloadStore = useDownloadStore()
const appStore = useAppStore()
const activeAndPendingCount = computed(() => downloadStore.activeAndPendingCount)
const isLaunching = ref(false)

async function startVamGame() {
  if (isLaunching.value) return
  const rootPath = appStore.vamRootPath
  if (!rootPath) {
    notify.warning(t('onDemand.vamNotSet'))
    return
  }
  isLaunching.value = true
  try {
    await invoke('launch_vam_direct', { vamRoot: rootPath })
  } catch (err) {
    console.error('Failed to launch VAM:', err)
    notify.error(String(err))
  } finally {
    isLaunching.value = false
  }
}

onMounted(() => {
  document.addEventListener('pointerdown', outsideDock)
  downloadStore.startListeners()
  downloadStore.fetchQueue()
})

onUnmounted(() => {
  document.removeEventListener('pointerdown', outsideDock)
  downloadStore.stopListeners()
})

const libraryRoutes = ['/packages', '/appearances', '/scenes']
const onlineRoutes = ['/online', '/download']

const toolMenuItems = computed<MenuItem[]>(() => [
  { value: '/profiles', label: t('sidebar.profiles'), icon: 'play' },
  { value: '/dependency-completion', label: t('sidebar.dependencyCompletion'), icon: 'link' },
  { value: '/cleanup', label: t('ui.cleanup'), icon: 'filter' },
  { value: '/deduplication', label: t('sidebar.deduplication'), icon: 'copy' },
  { value: '/migration', label: t('sidebar.migration'), icon: 'move' },
  { value: '/ingestion', label: t('sidebar.ingestion'), icon: 'upload' },
  { value: '/vam-prefs', label: t('sidebar.vamPrefs'), icon: 'settings' },
  { value: '/trash', label: t('sidebar.trash'), icon: 'trash' },
])

interface DockItem {
  id: string
  route: string
  label: string
  icon: IconName
  match: (path: string) => boolean
  badge?: number
}

const primaryDockItems = computed<DockItem[]>(() => [
  {
    id: 'dashboard',
    route: '/dashboard',
    label: t('sidebar.dashboard'),
    icon: 'dashboard',
    match: (p) => p === '/dashboard',
  },
  {
    id: 'library',
    route: '/packages',
    label: t('spatial.domainLibrary'),
    icon: 'package',
    match: (p) => libraryRoutes.includes(p),
  },
  {
    id: 'online',
    route: '/online',
    label: t('spatial.domainOnline'),
    icon: 'globe',
    match: (p) => onlineRoutes.includes(p),
    badge: activeAndPendingCount.value,
  },
  {
    id: 'statistics',
    route: '/statistics',
    label: t('sidebar.statistics'),
    icon: 'chart',
    match: (p) => p === '/statistics',
  },
])

const toolsOpen = ref(false)
const toolsAnchor = ref<HTMLElement | null>(null)
const toolsActive = computed(() => toolMenuItems.value.some((item) => route.path === item.value))

const dock = ref<HTMLElement | null>(null)
const trigger = ref<HTMLButtonElement | null>(null)
const panelId = useId()
const hovered = ref(false)
const keyboardFocus = ref(false)
const touchOpen = ref(false)
const expanded = computed(() => hovered.value || keyboardFocus.value || toolsOpen.value || touchOpen.value)

function activateTrigger(event: MouseEvent) {
  // A first tap reveals the same navigation that a mouse can reach by hovering.
  if ('pointerType' in event && event.pointerType === 'touch' && !touchOpen.value) {
    touchOpen.value = true
    return
  }
  void startVamGame()
}

function enterDock(event: PointerEvent) {
  if (event.pointerType !== 'touch') hovered.value = true
}
function trackFocus(event: FocusEvent) {
  keyboardFocus.value = event.target instanceof HTMLElement && event.target.matches(':focus-visible')
}
function leaveFocus(event: FocusEvent) {
  if (!dock.value?.contains(event.relatedTarget as Node | null)) keyboardFocus.value = false
}
function closeDock() {
  trigger.value?.focus({ preventScroll: true })
  hovered.value = keyboardFocus.value = touchOpen.value = toolsOpen.value = false
}
function outsideDock(event: PointerEvent) {
  if (!touchOpen.value || dock.value?.contains(event.target as Node)) return
  if (toolsOpen.value && event.target instanceof Element && event.target.closest('[role="menu"]')) return
  touchOpen.value = false
}

function toggleTools(event: MouseEvent) {
  toolsAnchor.value = event.currentTarget as HTMLElement
  toolsOpen.value = !toolsOpen.value
}

function navigate(path: string) {
  toolsOpen.value = false
  touchOpen.value = false
  router.push(path)
}
</script>

<template>
  <aside
    ref="dock"
    class="app-sidebar"
    :class="{ 'dock-open': expanded, 'dock-immediate': keyboardFocus || touchOpen }"
    @pointerenter="enterDock"
    @pointerleave="hovered = false"
    @focusin="trackFocus"
    @focusout="leaveFocus"
    @keydown.esc.stop.prevent="closeDock"
  >
    <button
      ref="trigger"
      type="button"
      class="dock-trigger"
      :aria-label="t('sidebar.startGame')"
      :title="t('sidebar.startGame')"
      :aria-busy="isLaunching || undefined"
      :aria-disabled="isLaunching"
      :aria-expanded="expanded"
      :aria-controls="panelId"
      @keydown.right.prevent="keyboardFocus = true"
      @click="activateTrigger"
    >
      <span v-if="isLaunching" class="spinner-ring sm" aria-hidden="true" />
      <Icon v-else name="play" :size="24" />
    </button>
    <div class="dock-window">
      <div :id="panelId" class="dock-flyout obsidian-surface" :inert="!expanded || undefined">
        <nav class="dock-panel" :aria-label="t('spatial.navigation')">
          <UiButton
            v-for="item in primaryDockItems" :key="item.id" class="dock-tab"
            :class="{ active: item.match(route.path) }" variant="ghost" icon-only :icon="item.icon"
            :aria-label="item.badge ? item.label + ' · ' + item.badge : item.label"
            :aria-current="item.match(route.path) ? 'page' : undefined"
            @click="navigate(item.route)"
          >
            <span v-if="item.badge" class="dock-badge" aria-hidden="true">{{ item.badge > 99 ? '99+' : item.badge }}</span>
          </UiButton>
          <UiButton
            class="dock-tab" :class="{ active: toolsActive || toolsOpen }"
            variant="ghost" icon-only icon="tools" :aria-label="t('spatial.domainTools')"
            aria-haspopup="menu" :aria-expanded="toolsOpen" @click="toggleTools"
          />
          <UiButton
            class="dock-tab" :class="{ active: route.path === '/settings' }"
            variant="ghost" icon-only icon="settings" :aria-label="t('sidebar.settings')"
            :aria-current="route.path === '/settings' ? 'page' : undefined" @click="navigate('/settings')"
          />
        </nav>
      </div>
    </div>

    <UiMenu
      v-model:open="toolsOpen" :anchor="toolsAnchor" :items="toolMenuItems"
      :label="t('spatial.domainTools')" @select="navigate($event.value)"
    />
  </aside>
</template>

<style scoped>
.app-sidebar {
  --dock-size: var(--space-12);
  --dock-step: var(--space-10);
  --dock-time: 145ms;
  --dock-ease: cubic-bezier(.22, .72, .22, 1);
  position: fixed;
  left: var(--space-page-x);
  bottom: var(--floating-edge);
  z-index: var(--z-titlebar);
  width: max-content;
  max-width: calc(100% - 2 * var(--space-page-x));
  pointer-events: none;
}
.dock-open {
  --dock-time: 230ms;
  pointer-events: auto;
}
.dock-window {
  position: relative;
  overflow: clip;
  border-radius: var(--radius-full);
}
/* The fixed left arc completes the outline while the trailing edge slides out. */
.dock-window::after {
  position: absolute;
  content: '';
  pointer-events: none;
  inset: 0 auto 0 0;
  width: var(--dock-size);
  border-radius: var(--radius-full);
  box-shadow: var(--surface-outline);
  clip-path: inset(0 50% 0 0);
}
.dock-open .dock-window::after { opacity: 0; }

.dock-flyout {
  overflow: clip;
  border-radius: var(--radius-full);
  transform: translateX(calc(var(--dock-size) - 100%));
}
.dock-panel {
  position: relative;
  display: flex;
  align-items: center;
  gap: var(--space-1);
  height: var(--dock-size);
  padding: var(--space-1) var(--space-1) var(--space-1) calc(var(--dock-size) + var(--space-2));
  /* Counter the shell's translation so the icons and their hit targets stay anchored. */
  transform: translateX(calc(100% - var(--dock-size)));
}
.dock-open :is(.dock-flyout, .dock-panel) { transform: translateX(0); }
.dock-panel::before {
  position: absolute;
  content: '';
  left: var(--dock-size);
  height: var(--space-5);
  width: 1px;
  background: var(--border-control);
}
.dock-trigger {
  position: absolute;
  inset: 0 auto 0 0;
  z-index: 1;
  display: grid;
  place-items: center;
  width: var(--dock-size);
  border-radius: var(--radius-full);
  color: var(--text-primary);
  pointer-events: auto;
}
.dock-trigger :deep([data-icon='play']) { fill: currentColor; }
.dock-trigger::before {
  position: absolute;
  content: '';
  inset: var(--space-1);
  z-index: -1;
  border-radius: inherit;
}
.dock-trigger:hover::before { background: var(--bg-ghost-hover); }
.dock-trigger:active::before { background: var(--bg-ghost-active); }
.dock-trigger[aria-disabled='true'] { cursor: progress; }

.dock-tab.ui-button.icon-only {
  position: relative;
  width: var(--dock-step);
  height: var(--dock-step);
  border-radius: var(--radius-full);
  opacity: 0;
}
.dock-tab :deep(svg) { width: var(--space-6); height: var(--space-6); }
.dock-open .dock-tab.ui-button.icon-only { opacity: 1; }
.dock-tab.active { background: var(--obsidian-selected); color: var(--text-primary); }
.dock-badge {
  position: absolute;
  inset: 0 0 auto auto;
  padding-inline: var(--space-1);
  border-radius: var(--radius-full);
  background: var(--accent-fill);
  color: var(--accent-ink);
  font: var(--font-semibold) var(--text-xs)/1.25 var(--font-family);
  font-variant-numeric: tabular-nums;
}

@media (any-hover: hover) and (any-pointer: fine) and (prefers-reduced-motion: no-preference) {
  :root:not([data-motion-level='reduced'], [data-motion-level='performance']) .app-sidebar:not(.dock-immediate) {
    .dock-flyout, .dock-panel { transition: transform var(--dock-time) var(--dock-ease); }
    .dock-window::after { transition: opacity var(--dock-time) var(--dock-ease); }
    .dock-tab {
      transition: opacity 75ms ease-out, background-color var(--duration-fast) var(--ease-out);
    }
    &.dock-open .dock-tab {
      transition: opacity 120ms ease-out var(--appear-at, 0ms), background-color var(--duration-fast) var(--ease-out);
    }
  }
  .dock-tab:nth-child(2) { --appear-at: 28ms; }
  .dock-tab:nth-child(3) { --appear-at: 50ms; }
  .dock-tab:nth-child(4) { --appear-at: 69ms; }
  .dock-tab:nth-child(5) { --appear-at: 85ms; }
  .dock-tab:nth-child(6) { --appear-at: 99ms; }
}
@media (max-width: 1150px) {
  .app-layout:has(.floating-pagination) .app-sidebar { --dock-step: var(--control-h-md); }
  .app-layout:has(.floating-pagination) .dock-panel { gap: 2px; }
}
@media (max-width: 1023px) {
  .app-layout:has(.floating-pagination) .app-sidebar {
    bottom: calc(var(--floating-edge) + var(--dock-size) + var(--space-2));
  }
}
@media (max-width: 360px) {
  .app-sidebar { --dock-step: var(--space-8); }
  .dock-panel { gap: 0; }
}
</style>
