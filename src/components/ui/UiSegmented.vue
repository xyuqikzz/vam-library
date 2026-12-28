<script setup lang="ts">
import { ref } from 'vue'
import UiButton from './UiButton.vue'
import type { IconName } from './icons'
export interface SegmentOption {
  value: string
  label: string
  icon?: IconName
  disabled?: boolean
  /** 计数单独渲染成弱化数字，不要拼进 label */
  count?: number
}
const props = defineProps<{
  modelValue: string
  options: SegmentOption[]
  label: string
  iconOnly?: boolean
}>()
const emit = defineEmits<{ 'update:modelValue': [value: string] }>()
const root = ref<HTMLElement | null>(null)
function navigate(event: KeyboardEvent) {
  if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return
  event.preventDefault()
  event.stopPropagation()
  const enabled = props.options.filter((option) => !option.disabled)
  if (!enabled.length) return
  let index = enabled.findIndex((option) => option.value === props.modelValue)
  index =
    event.key === 'Home'
      ? 0
      : event.key === 'End'
        ? enabled.length - 1
        : (index + (event.key === 'ArrowRight' ? 1 : -1) + enabled.length) % enabled.length
  emit('update:modelValue', enabled[index].value)
  root.value?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')[index]?.focus()
}
</script>
<template>
  <div ref="root" class="ui-segmented" role="radiogroup" :aria-label="label" @keydown="navigate">
    <UiButton
      v-for="option in options"
      :key="option.value"
      type="button"
      role="radio"
      :aria-checked="modelValue === option.value"
      :aria-label="option.count === undefined ? option.label : `${option.label} ${option.count}`"
      :icon="option.icon"
      :icon-only="iconOnly"
      variant="ghost"
      :tabindex="modelValue === option.value ? 0 : -1"
      :disabled="option.disabled"
      :class="{ selected: modelValue === option.value, 'icon-only': iconOnly }"
      @click="emit('update:modelValue', option.value)"
    >
      <span v-if="!iconOnly">{{ option.label }}</span>
      <span v-if="!iconOnly && option.count !== undefined" class="ui-segmented-count">{{ option.count }}</span>
    </UiButton>
  </div>
</template>
<style scoped>
.ui-segmented {
  display: inline-flex;
  align-items: center;
  padding: 3px;
  border-radius: var(--radius-control);
  background: var(--bg-input);
  box-shadow: inset 0 0 0 1px var(--border-subtle);
  flex-shrink: 0;
}
.ui-segmented :deep(button) {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: var(--space-2);
  height: var(--control-h-sm);
  padding: 0 var(--space-3);
  border-radius: var(--radius-segment-item);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--font-medium);
  transition:
    background-color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    transform var(--duration-instant) var(--ease-spring-snappy);
}
/* 加上 .ui-button 提高优先级，避免透明按钮悬停态盖掉分段选中底 */
.ui-segmented :deep(.ui-button:not(.selected):hover) {
  background: var(--bg-ghost-hover);
  color: var(--text-primary);
}
.ui-segmented :deep(.ui-button.selected),
.ui-segmented :deep(.ui-button.selected:hover) {
  background: var(--obsidian-selected);
  color: var(--text-primary);
  font-weight: var(--font-semibold);
  box-shadow: var(--surface-outline);
}
.ui-segmented :deep(button.icon-only) {
  width: 32px;
  padding: 0;
}
.ui-segmented-count {
  color: var(--text-tertiary);
  font-weight: var(--font-medium);
}
.selected .ui-segmented-count {
  color: inherit;
}
.ui-segmented :deep(button:disabled) {
  color: var(--text-disabled);
  cursor: not-allowed;
}
</style>
