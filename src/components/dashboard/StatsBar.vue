<script setup lang="ts">
/**
 * iOS 27 一体式四联遥测横舱（Telemetry Matrix Bar）
 * 集成260ms 数字递增（useCountUp）动效。
 */
import { formatSize } from '@/utils/bytes'
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import { useCountUp } from '@/composables/useMotion'

const props = defineProps<{
  stats: {
    total_packages: number
    total_size_bytes: number
    scene_count: number
    missing_dependencies: number
    corrupted_packages: number
    duplicate_resources: number
    appearance_count?: number
    plugin_count?: number
    morph_count?: number
  }
  loading: boolean
}>()

const { t } = useI18n()

const totalIssues = computed(() =>
  props.stats.missing_dependencies +
  props.stats.corrupted_packages +
  props.stats.duplicate_resources,
)

// 4 项核心遥测数字平滑递增（无头测试下自动同步输出）
const totalPackagesDisplay = useCountUp(() => props.stats.total_packages, (v) => Math.round(v).toLocaleString())
const totalSizeDisplay = useCountUp(() => props.stats.total_size_bytes, (v) => formatSize(Math.max(0, v)))
const sceneCountDisplay = useCountUp(() => props.stats.scene_count, (v) => Math.round(v).toLocaleString())
const totalIssuesDisplay = useCountUp(() => totalIssues.value, (v) => Math.round(v).toLocaleString())

const items = computed(() => {
  const s = props.stats
  const hasPackages = s.total_packages > 0
  return [
    {
      value: totalPackagesDisplay.value,
      label: t('dashboard.totalPackages'),
      cls: '',
      note: hasPackages
        ? t('ui.statPackagesNote', {
            appearance: s.appearance_count ?? 0,
            plugin: s.plugin_count ?? 0,
            morph: s.morph_count ?? 0,
          })
        : t('dashboard.totalPackagesSub'),
      noteCls: '',
    },
    {
      value: totalSizeDisplay.value,
      label: t('dashboard.totalSize'),
      cls: '',
      note: hasPackages
        ? t('ui.statSizeNote', { size: formatSize(s.total_size_bytes / s.total_packages) })
        : t('dashboard.totalSizeSub'),
      noteCls: '',
    },
    {
      value: sceneCountDisplay.value,
      label: t('dashboard.scenes'),
      cls: '',
      note: t('dashboard.scenesSub'),
      noteCls: '',
    },
    {
      value: totalIssuesDisplay.value,
      label: t('dashboard.issues'),
      cls: totalIssues.value > 0 ? 'has-issues' : 'all-clear',
      note: totalIssues.value > 0
        ? t('ui.statIssuesNote', {
            missing: s.missing_dependencies,
            corrupted: s.corrupted_packages,
            duplicates: s.duplicate_resources,
          })
        : t('dashboard.issuesSub'),
      noteCls: totalIssues.value > 0 ? '' : 'is-ok',
    },
  ]
})
</script>

<template>
  <div class="stats-bar">
    <div v-for="item in items" :key="item.label" class="stat-entry">
      <div class="stat-head">
        <span class="stat-label">{{ item.label }}</span>
        <span v-if="item.cls" class="stat-dot" :class="item.cls" aria-hidden="true" />
      </div>
      <strong class="stat-value" :class="item.cls">{{ loading ? '—' : item.value }}</strong>
      <span class="stat-note" :class="item.noteCls" :title="item.note">{{ loading ? '' : item.note }}</span>
    </div>
  </div>
</template>

<style scoped>
.stats-bar {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  flex-shrink: 0;
  border-radius: var(--radius-panel);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-panel);
  overflow: hidden;
}

.stat-entry {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  padding: var(--space-4) var(--space-5);
  min-width: 0;
}

.stat-entry + .stat-entry {
  border-left: 1px solid var(--border-subtle);
}

.stat-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
}

.stat-label {
  font-size: var(--text-sm);
  color: var(--text-tertiary);
}

.stat-dot {
  width: 7px;
  height: 7px;
  border-radius: var(--radius-full);
  background: var(--color-success);
}

.stat-dot.has-issues {
  background: var(--color-warning);
}

.stat-value {
  font-size: var(--text-2xl);
  font-weight: var(--font-semibold);
  line-height: 1.15;
  letter-spacing: -0.02em;
  color: var(--text-primary);
  font-variant-numeric: tabular-nums;
}

.stat-value.has-issues {
  color: var(--color-warning);
}

.stat-note {
  min-height: 1.4em;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-tertiary);
}

.stat-note.is-ok {
  color: var(--color-success);
}

@media (max-width: 960px) {
  .stats-bar {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .stat-entry:nth-child(3) {
    border-left: none;
  }
  .stat-entry:nth-child(n + 3) {
    border-top: 1px solid var(--border-subtle);
  }
}
</style>
