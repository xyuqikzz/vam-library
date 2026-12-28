<script setup lang="ts">
import { computed, useAttrs, type StyleValue } from 'vue'
defineOptions({ inheritAttrs: false })
const attrs = useAttrs()
const inputAttrs = computed(() => Object.fromEntries(Object.entries(attrs).filter(([key]) => !['class', 'style', 'type', 'role'].includes(key))))
defineProps<{ modelValue: boolean; disabled?: boolean; label?: string }>()
defineEmits<{ 'update:modelValue': [value: boolean] }>()
</script>
<template>
  <label class="ui-switch" :class="attrs.class" :style="attrs.style as StyleValue">
    <input
      v-bind="inputAttrs"
      type="checkbox"
      role="switch"
      :checked="modelValue"
      :disabled="disabled"
      :aria-label="label || (inputAttrs['aria-label'] as string | undefined)"
      @change="$emit('update:modelValue', ($event.target as HTMLInputElement).checked)"
    />
    <span v-if="$slots.default"><slot /></span>
  </label>
</template>
<style scoped>
.ui-switch {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  font-size: var(--text-base);
  cursor: pointer;
}
.ui-switch input {
  width: 44px;
  height: 26px;
  border: none;
  border-radius: var(--radius-full);
  background: var(--bg-control-hover);
  box-shadow: inset 0 0 0 1px var(--border-subtle);
  animation: none;
  transition: background-color var(--duration-fast) var(--ease-out);
}
.ui-switch input::after {
  position: absolute;
  top: 3px;
  left: 3px;
  width: 20px;
  height: 20px;
  border: none;
  border-radius: var(--radius-full);
  background: var(--accent-ink);
  box-shadow: var(--surface-outline);
  opacity: 1;
  transform: none;
  transition: transform var(--duration-base) var(--ease-spring-snappy);
}
.ui-switch input:checked {
  background: var(--color-success);
}
.ui-switch input:checked::after {
  transform: translateX(18px);
  background: var(--accent-ink);
}
.ui-switch:has(input:disabled) {
  color: var(--text-disabled);
  cursor: not-allowed;
}
</style>
