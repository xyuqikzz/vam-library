<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import Icon from './Icon.vue'
withDefaults(
  defineProps<{
    selected?: boolean
    count?: number
    color?: string
    removable?: boolean
    disabled?: boolean
    label?: string
  }>(),
  { selected: false },
)
defineEmits<{ click: [event: MouseEvent]; remove: [] }>()
const { t } = useI18n()
</script>
<template>
  <span class="ui-chip-group" :class="{ selected }">
    <button
      type="button"
      class="ui-chip"
      :aria-pressed="selected"
      :disabled="disabled"
      @click="$emit('click', $event)"
    >
      <span v-if="color" class="ui-chip-dot" :style="{ background: color }" />
      <slot>{{ label }}</slot>
      <span v-if="count !== undefined" class="ui-chip-count">{{ count }}</span>
    </button>
    <button
      v-if="removable && selected"
      type="button"
      class="ui-chip-remove"
      :aria-label="t('ui.removeFilter')"
      :title="t('ui.removeFilter')"
      :disabled="disabled"
      @click="$emit('remove')"
    >
      <Icon name="close" :size="12" />
    </button>
  </span>
</template>
<style scoped>
.ui-chip-group {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  background: var(--bg-input);
  box-shadow: inset 0 0 0 1px var(--border-subtle);
  color: var(--text-secondary);
  border-radius: var(--radius-control-sm);
  transition:
    background-color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    transform var(--duration-instant) var(--ease-spring-snappy);
}
.ui-chip-group:hover {
  background: var(--bg-control);
  box-shadow: inset 0 0 0 1px var(--border-default);
  color: var(--text-primary);
}
.ui-chip-group:active {
  transform: scale(0.97);
}
.ui-chip-group.selected {
  background: var(--accent-muted);
  box-shadow: inset 0 0 0 1px var(--border-accent);
  color: var(--text-primary);
}
.ui-chip {
  height: var(--control-h-sm);
  padding: 0 var(--space-3);
  display: inline-flex;
  align-items: center;
  gap: 6px;
  border-radius: var(--radius-full);
  font-size: var(--text-sm);
  font-weight: var(--font-medium);
  white-space: nowrap;
}
.ui-chip-dot {
  width: 6px;
  height: 6px;
  border-radius: var(--radius-full);
}
.ui-chip-count {
  color: var(--text-tertiary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  font-weight: var(--font-normal);
}
.selected .ui-chip-count {
  color: var(--text-muted-strong);
}
.ui-chip-remove {
  display: grid;
  place-items: center;
  margin-right: 5px;
  width: 20px;
  height: 20px;
  border-radius: var(--radius-full);
}
.ui-chip:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
