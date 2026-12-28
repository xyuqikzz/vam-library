<template>
  <div class="stat-card glass-card-component" :style="{ '--stat-color': color }">
    <div class="stat-header">
      <div class="stat-icon-wrapper">
        <Icon :size="18" :path="icon" />
      </div>
      <div class="stat-title">{{ title }}</div>
      <div v-if="trend && trend !== 'neutral'" :class="['stat-trend', `trend-${trend}`]">
        <Icon v-if="trend === 'up'" :size="12" name="outline-4" />
        <Icon v-else-if="trend === 'down'" :size="12" name="outline-5" />
        <Icon v-else :size="12" name="outline-6" />
      </div>
    </div>
    <div class="stat-value">{{ displayValue }}</div>
    <div v-if="subtitle" class="stat-subtitle">{{ subtitle }}</div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import Icon from '@/components/ui/Icon.vue'
import { useCountUp } from '@/composables/useMotion'

interface Props {
  title: string
  value: string | number
  subtitle?: string
  icon: string
  trend?: 'up' | 'down' | 'neutral'
  color: string
}

const props = withDefaults(defineProps<Props>(), {
  subtitle: undefined,
  trend: undefined,
})

const animatedNumber = useCountUp(
  () => (typeof props.value === 'number' ? props.value : 0),
  (val) => String(Math.round(val)),
)

const displayValue = computed(() => (
  typeof props.value === 'number' ? animatedNumber.value : props.value
))
</script>

<style scoped>
.stat-card {
  background: var(--bg-elevated);
  border: none;
  border-radius: var(--radius-panel);
  box-shadow: var(--hairline-panel);
  padding: var(--space-4) var(--space-panel);
}

.stat-header {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin-bottom: var(--space-2);
}

.stat-icon-wrapper {
  display: grid;
  place-items: center;
  color: var(--text-tertiary);
}

.stat-trend {
  margin-left: auto;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border-radius: var(--radius-full);
}

.trend-up {
  background: var(--color-success-bg);
  color: var(--color-success);
}

.trend-down {
  background: var(--color-error-bg);
  color: var(--color-error);
}

.trend-neutral {
  background: var(--bg-hover);
  color: var(--text-tertiary);
}

.stat-value {
  font-size: var(--text-2xl);
  font-weight: var(--font-semibold);
  color: var(--text-primary);
  line-height: 1.1;
  margin-bottom: var(--space-1);
  font-variant-numeric: tabular-nums;
}

.stat-title {
  font-size: var(--text-sm);
  font-weight: var(--font-medium);
  color: var(--text-secondary);
}

.stat-subtitle {
  font-size: var(--text-xs);
  color: var(--text-tertiary);
  margin-top: var(--space-1);
}
</style>
