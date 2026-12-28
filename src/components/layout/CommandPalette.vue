<script setup lang="ts">
/**
 * 全局命令面板（Ctrl+K Command Palette）
 * 支持毫秒级搜索 16 个页面、快捷指令、游戏目录秒切与本地资源包快速直达。
 */
import { computed, nextTick, onBeforeUnmount, ref, useId, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import Icon from '@/components/ui/Icon.vue'
import type { IconName } from '@/components/ui/icons'
import { enterModal, leaveModal, focusInitial, focusable } from '@/components/ui/overlay'

export interface CommandEntry {
  id: string
  group: 'navigate' | 'actions' | 'instances' | 'packages'
  label: string
  subtitle?: string
  icon: IconName
  shortcut?: string
  keywords?: string
  run: () => void | Promise<void>
}

const props = defineProps<{
  open: boolean
  entries: CommandEntry[]
}>()

const emit = defineEmits<{
  'update:open': [open: boolean]
}>()

const { t } = useI18n()
const query = ref('')
const activeIndex = ref(0)
const inputRef = ref<HTMLInputElement | null>(null)
const resultsRef = ref<HTMLElement | null>(null)
const dialogRef = ref<HTMLElement | null>(null)
const listId = useId()
const overlayId = Symbol('commands')
const typeLabels = { actions: 'commands', navigate: 'pages', instances: 'instances', packages: 'packages' }
let trigger: HTMLElement | null = null
let background: HTMLElement | null = null
let wasInert = false
function releaseFocus() {
  if (!background) return
  background.inert = wasInert
  leaveModal(overlayId)
  if (trigger?.isConnected) trigger.focus({ preventScroll: true })
  background = trigger = null
}
function revealCurrent() {
  nextTick(() => resultsRef.value?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: 'nearest', behavior: 'instant' }))
}


const filteredEntries = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) {
    // 未输入时展示页面与指令，资源包仅在输入关键字时展现避免列表过长
    return props.entries.filter((item) => item.group !== 'packages')
  }
  const terms = q.split(/\s+/).filter(Boolean)
  const matched = props.entries.filter((item) => {
    const haystack = `${item.label} ${item.subtitle || ''} ${item.keywords || ''}`.toLowerCase()
    return terms.every((term) => haystack.includes(term))
  })
  // 资源包最多展示前 8 条保持响应速度
  const nonPkg = matched.filter((i) => i.group !== 'packages')
  const pkgs = matched.filter((i) => i.group === 'packages').slice(0, 8)
  return [...nonPkg, ...pkgs]
})

const groupedEntries = computed(() => {
  const order: Array<{ key: CommandEntry['group']; label: string }> = [
    { key: 'actions', label: t('spatial.groupActions') },
    { key: 'navigate', label: t('spatial.groupNavigate') },
    { key: 'instances', label: t('spatial.groupInstances') },
    { key: 'packages', label: t('spatial.groupPackages') },
  ]
  return order
    .map((group) => ({
      ...group,
      items: filteredEntries.value.filter((item) => item.group === group.key),
    }))
    .filter((group) => group.items.length > 0)
})

const flatIndexMap = computed(() => {
  const map = new Map<string, number>()
  let idx = 0
  for (const group of groupedEntries.value) {
    for (const item of group.items) {
      map.set(item.id, idx++)
    }
  }
  return map
})

const flatItems = computed(() => groupedEntries.value.flatMap((g) => g.items))

watch(filteredEntries, () => {
  activeIndex.value = 0
})

function close() {
  emit('update:open', false)
}

async function execute(entry: CommandEntry | undefined) {
  if (!entry) return
  close()
  await entry.run()
}

function onKeydown(event: KeyboardEvent) {
  if (event.isComposing || event.keyCode === 229) return
  if (event.key === 'Tab' && dialogRef.value) {
    const items = focusable(dialogRef.value)
    if (items.length && ((event.shiftKey && document.activeElement === items[0]) || (!event.shiftKey && document.activeElement === items[items.length - 1]))) {
      event.preventDefault()
      ;(event.shiftKey ? items[items.length - 1] : items[0]).focus()
    }
    return
  }
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    close()
    return
  }
  if (event.key === 'ArrowDown') {
    event.preventDefault()
    if (flatItems.value.length) {
      activeIndex.value = (activeIndex.value + 1) % flatItems.value.length
      revealCurrent()
    }
    return
  }
  if (event.key === 'ArrowUp') {
    event.preventDefault()
    if (flatItems.value.length) {
      activeIndex.value = (activeIndex.value - 1 + flatItems.value.length) % flatItems.value.length
      revealCurrent()
    }
    return
  }
  if (event.key === 'Enter' && event.target === inputRef.value) {
    event.preventDefault()
    void execute(flatItems.value[activeIndex.value])
  }
}

watch(
  () => props.open,
  async (isOpen) => {
    if (!isOpen) { releaseFocus(); return }
    trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null
    background = document.getElementById('app')
    if (background) { wasInert = background.inert; background.inert = true; enterModal(overlayId) }
    query.value = ''
    activeIndex.value = 0
    await nextTick()
    if (props.open && inputRef.value) focusInitial(inputRef.value)
  },
)

onBeforeUnmount(releaseFocus)
</script>

<template>
  <Teleport to="body">
    <Transition name="modal">
      <div
        v-if="open"
        class="command-palette-overlay"
        @click.self="close"
        @keydown="onKeydown"
      >
        <div
          ref="dialogRef"
          class="command-palette-dialog obsidian-surface"
          role="dialog"
          aria-modal="true"
          :aria-label="t('spatial.commandButton')"
        >
          <div class="palette-input-row">
            <Icon name="search" :size="17" class="palette-search-icon" />
            <input
              ref="inputRef"
              v-model="query"
              type="text"
              class="palette-input"
              role="combobox" aria-expanded="true" aria-autocomplete="list"
              :aria-controls="listId" :aria-activedescendant="flatItems.length ? listId + '-' + activeIndex : undefined"
              :placeholder="t('obsidian.search')"
              :aria-label="t('spatial.commandButton')"
            />
            <kbd class="palette-esc">Esc</kbd>
          </div>

          <div :id="listId" ref="resultsRef" class="palette-results" role="listbox" :aria-label="t('spatial.commandButton')">
            <p v-if="groupedEntries.length === 0" class="palette-empty">
              {{ t('spatial.commandEmpty') }}
            </p>
            <div v-for="group in groupedEntries" :key="group.key" class="palette-group" role="group" :aria-label="group.label">
              <div class="palette-group-title">{{ group.label }}</div>
              <button
                v-for="item in group.items"
                :key="item.id"
                type="button"
                role="option" tabindex="-1" :id="listId + '-' + flatIndexMap.get(item.id)"
                class="palette-item"
                :class="{ active: flatIndexMap.get(item.id) === activeIndex }"
                :aria-selected="flatIndexMap.get(item.id) === activeIndex"
                @mouseenter="activeIndex = flatIndexMap.get(item.id) ?? 0"
                @click="execute(item)"
              >
                <span class="palette-item-icon" :data-group="item.group"><Icon :name="item.icon" :size="15" /></span>
                <span class="palette-item-copy">
                  <strong>{{ item.label }}</strong>
                  <small v-if="item.subtitle">{{ item.subtitle }}</small>
                </span>
                <kbd v-if="item.shortcut" class="palette-shortcut">{{ item.shortcut }}</kbd>
                <span class="palette-type">{{ t('obsidian.' + typeLabels[item.group]) }}</span>
              </button>
            </div>
          </div>
          <footer class="palette-footer">
            <span class="palette-navigation"><kbd>↑</kbd><kbd>↓</kbd>{{ t('obsidian.move') }}</span>
            <button class="palette-run" type="button" :disabled="!flatItems.length" @click="execute(flatItems[activeIndex])">{{ t('obsidian.run') }}<kbd>Enter</kbd></button>
          </footer>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.command-palette-overlay {
  position: fixed;
  inset: 0;
  z-index: var(--z-overlay);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: var(--space-6) var(--space-4);
  /* 透明拦截层：不显示暗色遮罩，但阻断背景页面点击，点击空白处关闭命令面板 */
  background: transparent;
}

.command-palette-dialog {
  position: relative;
  width: min(var(--palette-width), 100%);
  height: var(--palette-height);
  max-height: 70dvh;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border-radius: var(--radius-island);
  box-shadow: var(--surface-outline), var(--shadow-lg);
}

.palette-input-row {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  height: var(--space-16);
  padding: 0 var(--space-4);
  border-bottom: 1px solid var(--border-subtle);
  flex-shrink: 0;
}

.palette-search-icon {
  color: var(--text-tertiary);
  flex-shrink: 0;
}

/* 使用高优先级覆盖 base.css 全局 input[type="text"] 底色，避免弹窗内框套框 */
input.palette-input {
  flex: 1;
  min-width: 0;
  height: 100%;
  padding: 0;
  background: transparent;
  background-color: transparent;
  border: none;
  border-radius: var(--radius-none);
  box-shadow: none !important;
  color: var(--text-primary);
  font-size: var(--text-base);
}

input.palette-input:is(:hover, :focus) { background-color: transparent; }
.palette-input-row:focus-within .palette-search-icon { color: var(--text-primary); }
input.palette-input::placeholder {
  color: var(--text-tertiary);
}

.palette-esc,
.palette-shortcut {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 6px;
  border-radius: var(--radius-xs);
  background: var(--bg-control);
  box-shadow: var(--hairline-keycap);
  color: var(--text-tertiary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  flex-shrink: 0;
}

.palette-results {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: var(--space-2);
}

.palette-empty {
  padding: var(--space-8) var(--space-4);
  text-align: center;
  color: var(--text-tertiary);
  font-size: var(--text-base);
}

.palette-group + .palette-group {
  margin-top: var(--space-2);
  padding-top: var(--space-2);
  border-top: 1px solid var(--border-subtle);
}

.palette-group-title {
  padding: var(--space-1) var(--space-2);
  color: var(--text-tertiary);
  font-size: var(--text-xs);
  font-weight: var(--font-medium);
}

.palette-item {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  width: 100%;
  min-height: 40px;
  padding: 6px var(--space-3);
  border-radius: var(--radius-control);
  color: var(--text-secondary);
  text-align: left;
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out);
}

.palette-item.active {
  background: var(--obsidian-selected);
  color: var(--text-primary);
}

.palette-item-icon {
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  flex-shrink: 0;
  color: var(--text-tertiary);
}

.palette-item.active .palette-item-icon {
  color: var(--accent-secondary);
}

.palette-item-copy {
  display: flex;
  flex: 1;
  min-width: 0;
  align-items: baseline;
  gap: var(--space-2);
}

.palette-item-copy strong {
  font-size: var(--text-lg);
  font-weight: var(--font-medium);
  color: var(--text-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.palette-item-copy small {
  font-size: var(--text-xs);
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.palette-item-copy small { font-size: var(--text-base); color: var(--text-secondary); }
.palette-group-title, input.palette-input::placeholder { color: var(--text-secondary); }
.palette-input-row { padding-inline: var(--space-5); }
input.palette-input { font-size: var(--text-xl); }
.palette-item { min-height: var(--control-row); gap: var(--space-3); }
.palette-group + .palette-group { border: 0; padding-top: var(--space-1); }
.palette-group-title { padding-inline: var(--space-3); font-size: var(--text-sm); }
.palette-item-icon { border-radius: var(--radius-xs); color: var(--obsidian-icon-ink); background: var(--obsidian-icon-surface); }
.palette-item-icon[data-group="navigate"] { color: var(--color-asset); background: var(--color-asset-bg); }
.palette-item-icon[data-group="packages"] { color: var(--color-scene); background: var(--color-scene-bg); }
.palette-type { font-size: var(--text-sm); color: var(--text-secondary); }
.palette-footer { display: flex; align-items: center; justify-content: space-between; gap: var(--space-4); padding: var(--space-2) var(--space-4); border-top: 1px solid var(--border-subtle); }
.palette-footer kbd { padding-inline: var(--space-1); font: var(--text-xs) var(--font-mono); color: var(--text-secondary); border-radius: var(--radius-checkbox); box-shadow: var(--hairline-keycap); }
.palette-navigation, .palette-run { display: inline-flex; align-items: center; gap: var(--space-2); }
.palette-navigation { font-size: var(--text-sm); color: var(--text-secondary); }
.palette-run { padding: var(--space-2) var(--space-3); color: var(--text-primary); border-radius: var(--radius-control); background: var(--bg-control); }
.palette-run:hover:enabled { background: var(--bg-control-hover); }
</style>
