<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, useId, watch } from 'vue'
import Icon from './Icon.vue'
import { focusInitial } from './overlay'

export interface SelectOption {
  value: string
  label: string
  disabled?: boolean
}

const props = withDefaults(
  defineProps<{
    modelValue: string
    options: SelectOption[]
    placeholder?: string
    ariaLabel?: string
    disabled?: boolean
    size?: 'sm' | 'md' | 'lg'
    placement?: 'bottom-start' | 'bottom-end'
  }>(),
  {
    placeholder: '',
    ariaLabel: '',
    disabled: false,
    size: 'md',
    placement: 'bottom-start',
  },
)

const emit = defineEmits<{
  'update:modelValue': [value: string]
  change: [value: string]
}>()

const listboxId = `ui-select-${useId()}`
const triggerRef = ref<HTMLButtonElement | null>(null)
const panelRef = ref<HTMLElement | null>(null)
const open = ref(false)
const panelStyle = ref<Record<string, string>>({ left: '0px', top: '0px', minWidth: '140px' })

const currentOption = computed(() => props.options.find((opt) => opt.value === props.modelValue))
const currentLabel = computed(() => currentOption.value?.label ?? props.placeholder)

function removeGlobalListeners() {
  document.removeEventListener('pointerdown', onOutsidePointerDown)
  window.removeEventListener('resize', closeWithoutRestore)
  window.removeEventListener('scroll', onWindowScroll, true)
}

function close(restore = true) {
  if (!open.value) return
  open.value = false
  removeGlobalListeners()
  if (restore && triggerRef.value?.isConnected) {
    triggerRef.value.focus()
  }
}

function closeWithoutRestore() {
  close(false)
}

function onOutsidePointerDown(event: PointerEvent) {
  const target = event.target as Node | null
  if (!target) return
  if (panelRef.value?.contains(target) || triggerRef.value?.contains(target)) return
  close(false)
}

function onWindowScroll(event: Event) {
  // 允许浮层内部列表滚动，仅在外部滚动容器滚动时关闭浮层避免错位
  const target = event.target as Node | null
  if (target && panelRef.value?.contains(target)) return
  close(false)
}

function toggle() {
  if (props.disabled) return
  if (open.value) {
    close(true)
  } else {
    open.value = true
  }
}

function choose(option: SelectOption) {
  if (option.disabled) return
  const changed = option.value !== props.modelValue
  emit('update:modelValue', option.value)
  if (changed) {
    emit('change', option.value)
  }
  close(true)
}

function onTriggerKeydown(event: KeyboardEvent) {
  if (props.disabled) return
  if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(event.key)) {
    event.preventDefault()
    if (!open.value) {
      open.value = true
    }
  }
}

function onPanelKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    close(true)
    return
  }
  if (event.key === 'Tab') {
    close(false)
    return
  }
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
  event.preventDefault()
  const buttons = Array.from(
    panelRef.value?.querySelectorAll<HTMLButtonElement>('.ui-select-option:not(:disabled)') || [],
  )
  if (!buttons.length) return
  let index = buttons.indexOf(document.activeElement as HTMLButtonElement)
  if (event.key === 'Home') {
    index = 0
  } else if (event.key === 'End') {
    index = buttons.length - 1
  } else if (index < 0) {
    index = event.key === 'ArrowDown' ? 0 : buttons.length - 1
  } else {
    index = (index + (event.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length
  }
  buttons[index].focus()
  buttons[index].scrollIntoView?.({ block: 'nearest' })
}

function updatePanelPosition() {
  if (!triggerRef.value || !panelRef.value) return
  const anchor = triggerRef.value.getBoundingClientRect()
  const minWidth = Math.max(140, Math.round(anchor.width))
  panelRef.value.style.minWidth = `${minWidth}px`
  const bounds = panelRef.value.getBoundingClientRect()
  const width = Math.max(bounds.width, minWidth)
  let left = props.placement === 'bottom-end' ? anchor.right - width : anchor.left
  let top = anchor.bottom + 6
  // 下方空间不足时自动翻到触发器上方
  if (top + bounds.height > window.innerHeight - 8 && anchor.top - 6 - bounds.height >= 8) {
    top = anchor.top - 6 - bounds.height
  }
  panelStyle.value = {
    left: `${Math.max(8, Math.min(window.innerWidth - width - 8, left))}px`,
    top: `${Math.max(8, Math.min(window.innerHeight - bounds.height - 8, top))}px`,
    minWidth: `${minWidth}px`,
  }
}

watch(open, async (isOpen) => {
  removeGlobalListeners()
  if (!isOpen) return
  await nextTick()
  if (!open.value || !panelRef.value) return
  updatePanelPosition()
  const selectedBtn = panelRef.value.querySelector<HTMLButtonElement>(
    '.ui-select-option.is-selected:not(:disabled)',
  )
  const firstBtn =
    selectedBtn || panelRef.value.querySelector<HTMLButtonElement>('.ui-select-option:not(:disabled)')
  if (firstBtn) {
    focusInitial(firstBtn)
    firstBtn.scrollIntoView?.({ block: 'nearest' })
  }
  document.addEventListener('pointerdown', onOutsidePointerDown)
  window.addEventListener('resize', closeWithoutRestore)
  window.addEventListener('scroll', onWindowScroll, true)
})

watch(
  () => props.disabled,
  (isDisabled) => {
    if (isDisabled && open.value) close(false)
  },
)

onBeforeUnmount(removeGlobalListeners)
</script>

<template>
  <div class="ui-select" :class="[`size-${size}`]">
    <button
      ref="triggerRef"
      type="button"
      class="ui-select-trigger"
      :class="{ 'is-open': open }"
      role="combobox"
      aria-haspopup="listbox"
      :aria-expanded="open"
      :aria-controls="listboxId"
      :aria-label="ariaLabel || currentLabel"
      :disabled="disabled"
      @click="toggle"
      @keydown="onTriggerKeydown"
    >
      <span class="ui-select-label">{{ currentLabel }}</span>
      <Icon class="ui-select-chevron" name="chevron-down" :size="16" />
    </button>

    <Teleport to="body">
      <div
        v-if="open"
        :id="listboxId"
        ref="panelRef"
        class="ui-select-panel"
        role="listbox"
        :aria-label="ariaLabel || currentLabel"
        :style="panelStyle"
        @keydown="onPanelKeydown"
      >
        <button
          v-for="option in options"
          :key="option.value"
          type="button"
          class="ui-select-option"
          :class="{ 'is-selected': option.value === modelValue }"
          role="option"
          :aria-selected="option.value === modelValue"
          :disabled="option.disabled"
          @click="choose(option)"
        >
          <span class="ui-select-option-label">{{ option.label }}</span>
          <Icon v-if="option.value === modelValue" class="ui-select-check" name="check" :size="16" />
        </button>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.ui-select {
  display: inline-flex;
  min-width: 140px;
}

.ui-select-trigger {
  display: inline-flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  width: 100%;
  height: var(--control-h-md);
  padding: 0 var(--space-3) 0 var(--space-4);
  border-radius: var(--radius-control);
  background: var(--bg-input);
  color: var(--text-primary);
  font-size: var(--text-base);
  font-weight: var(--font-semibold);
  text-align: left;
  cursor: pointer;
  transition:
    background-color var(--duration-fast) var(--ease),
    box-shadow var(--duration-fast) var(--ease);
}

.size-sm .ui-select-trigger {
  height: var(--control-h-sm);
  padding: 0 var(--space-2) 0 var(--space-3);
  border-radius: var(--radius-control-sm);
}

.size-lg .ui-select-trigger {
  height: var(--control-h-lg);
}

.ui-select-trigger:hover:not(:disabled) {
  background: var(--bg-control);
}

.ui-select-trigger.is-open {
  background: var(--bg-control);
  box-shadow: inset 0 0 0 2px var(--accent-primary);
}

.ui-select-trigger:focus-visible {
  box-shadow: inset 0 0 0 2px var(--accent-primary) !important;
}

.ui-select-trigger:disabled {
  background: var(--bg-input-disabled);
  color: var(--text-disabled);
  cursor: not-allowed;
}

.ui-select-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ui-select-chevron {
  flex-shrink: 0;
  color: var(--text-tertiary);
  transition:
    transform var(--duration-fast) var(--ease),
    color var(--duration-fast) var(--ease);
}

.ui-select-trigger:hover:not(:disabled) .ui-select-chevron,
.ui-select-trigger.is-open .ui-select-chevron {
  color: var(--text-secondary);
}

.ui-select-trigger.is-open .ui-select-chevron {
  transform: rotate(180deg);
}

.ui-select-panel {
  position: fixed;
  z-index: calc(var(--z-overlay) + 50);
  max-width: min(360px, calc(100vw - var(--space-4)));
  max-height: min(320px, calc(100dvh - var(--space-4)));
  overflow-y: auto;
  padding: var(--space-1);
  border-radius: var(--radius-card);
  background: var(--bg-menu);
  box-shadow:
    var(--shadow-lg),
    inset 0 0 0 1px var(--border-menu);
}

.ui-select-option {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  width: 100%;
  min-height: 36px;
  padding: var(--space-1) var(--space-3);
  border-radius: var(--radius-sm);
  color: var(--text-primary);
  font-size: var(--text-base);
  font-weight: var(--font-semibold);
  text-align: left;
  cursor: pointer;
  transition: background-color var(--duration-fast) var(--ease);
}

.ui-select-option.is-selected {
  background: var(--accent-subtle);
}

.ui-select-option:hover:not(:disabled),
.ui-select-option:focus-visible {
  background: var(--bg-active);
  box-shadow: none !important;
}

.ui-select-option:disabled {
  color: var(--text-disabled);
  cursor: not-allowed;
}

.ui-select-option-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ui-select-check {
  flex-shrink: 0;
  color: var(--accent-primary);
}
</style>
