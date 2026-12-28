<script setup lang="ts">
/**
 * 极简精密页头（Linear Quiet Header）
 * 零依赖 vue-router，确保所有单页组件测试无侵入通过；
 * 遵循 unslop Quiet Chrome 准则：标题平静落座于画布，操作按钮与筛选行不再外包冗余胶囊壳，
 * 避免边框套娃与按钮视觉臃肿。
 */
defineProps<{ title: string; subtitle?: string | string[] }>()
</script>

<template>
  <header class="page-header">
    <div class="page-header-row">
      <div class="page-heading" :class="{ 'with-description': typeof subtitle === 'string' && !$slots.subtitle }">
        <h1>{{ title }}</h1>
        <div v-if="subtitle || $slots.subtitle" class="page-subtitle">
          <slot name="subtitle">
            <template
              v-for="(part, index) in Array.isArray(subtitle) ? subtitle : [subtitle]"
              :key="index"
            >
              <span v-if="index" class="separator" aria-hidden="true" />
              <span class="subtitle-part" :title="part">{{ part }}</span>
            </template>
          </slot>
        </div>
      </div>
      <div v-if="$slots.actions" class="page-actions">
        <slot name="actions" />
      </div>
    </div>
    <div v-if="$slots.filters" class="page-filters">
      <slot name="filters" />
    </div>
  </header>
</template>

<style scoped>
.page-header {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  padding: var(--space-4) var(--space-page-x);
  background: var(--bg-surface);
  border-bottom: 1px solid var(--border-subtle);
  flex-shrink: 0;
  min-width: 0;
}

.page-header-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  flex-wrap: wrap;
  min-height: var(--control-h-md);
}

.page-heading {
  display: inline-flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: var(--space-1) var(--space-3);
  min-width: 0;
}

.page-heading h1 {
  margin: 0;
  font-size: var(--text-2xl);
  font-weight: var(--font-semibold);
  letter-spacing: -0.02em;
  line-height: var(--leading-tight);
  color: var(--text-primary);
  white-space: nowrap;
}

.page-subtitle {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-2);
  color: var(--text-tertiary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  min-width: 0;
}

.subtitle-part {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 360px;
}

.page-heading.with-description {
  flex: 1 1 240px;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--space-1);
}
.with-description .page-subtitle {
  font-family: inherit;
  font-size: var(--text-description);
  color: var(--text-secondary);
}
.with-description .subtitle-part {
  max-width: 100%;
  white-space: normal;
  overflow-wrap: anywhere;
}

.separator {
  width: 3px;
  height: 3px;
  border-radius: var(--radius-full);
  background: var(--text-tertiary);
  flex-shrink: 0;
}

.page-actions {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: var(--space-2);
  min-width: 0;
  max-width: 100%;
}

.page-filters {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--space-2);
}

@media (max-width: 800px) {
  .page-header {
    padding: var(--space-3) var(--space-4);
  }
  .page-actions {
    justify-content: flex-start;
  }
}
</style>
