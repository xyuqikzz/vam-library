<template>
  <div class="statistics-view animate-fadeIn b2-page">
    <PageHeader :title="$t('sidebar.statistics')" :subtitle="$t('ui.statisticsSubtitle')">
      <template #actions>
        <UiButton :disabled="loading" @click="loadPackages" variant="secondary">
          <Icon :size="14" name="outline-7" />
          <span>{{ loading ? $t('statsView.loading') : $t('common.refresh') }}</span>
        </UiButton>
      </template>
      <template #filters>
        <div class="chip-row statistics-tabs">
          <UiChip
            :class="['', { active: activeTab === 'overview' }]"
            @click="activeTab = 'overview'"
            :selected="activeTab === 'overview'"
          >
            {{ $t('statsView.tabs.overview') }}
          </UiChip>
          <UiChip
            :class="['', { active: activeTab === 'analysis' }]"
            @click="activeTab = 'analysis'"
            :selected="activeTab === 'analysis'"
          >
            {{ $t('statsView.tabs.analysis') }}
          </UiChip>
        </div>
      </template>
    </PageHeader>
    <div class="b2-page-body">
      <div v-if="loading" class="loading-panel glass-panel">{{ $t('statsView.loadingPanel') }}</div>

      <div v-else-if="totalPackages === 0" class="empty-panel glass-panel">
        <h2>{{ $t('statsView.empty.title') }}</h2>
        <p>{{ $t('statsView.empty.description') }}</p>
      </div>

      <template v-else>
        <div v-if="activeTab === 'overview'" class="statistics-content">
          <!-- iOS 27 一体式三联遥测总览横舱（聚光灯 + 数字递增） -->
          <section v-scroll-reveal class="summary-strip" :aria-label="$t('statsView.summary.title')">
            <div class="summary-cell">
              <div class="summary-head">
                <Icon :size="15" name="outline-47" />
                <span class="summary-label">{{ $t('statsView.summary.totalPackages') }}</span>
              </div>
              <strong class="summary-value">{{ totalPackagesAnimated }}</strong>
            </div>
            <div class="summary-cell">
              <div class="summary-head">
                <Icon :size="15" name="outline-48" />
                <span class="summary-label">{{ $t('statsView.summary.totalSize') }}</span>
              </div>
              <strong class="summary-value highlight">{{ totalSizeAnimated }}</strong>
            </div>
            <div class="summary-cell">
              <div class="summary-head">
                <Icon :size="15" name="outline-49" />
                <span class="summary-label">{{ $t('statsView.summary.averageSize') }}</span>
              </div>
              <strong class="summary-value">{{ averageSizeAnimated }}</strong>
            </div>
          </section>

          <!-- 非对称遥测矩阵：左目录存储（宽），右健康诊断（窄） -->
          <div class="stats-matrix">
          <section v-scroll-reveal="{ delay: 40 }" class="stats-card glass-panel">
            <h2 class="section-title">{{ $t('statsView.storage.title') }}</h2>
            <div class="directory-table">
              <div class="directory-head">
                <span>{{ $t('statsView.storage.folder') }}</span>
                <span>{{ $t('statsView.columns.packages') }}</span>
                <span>{{ $t('statsView.columns.size') }}</span>
                <span>{{ $t('statsView.columns.share') }}</span>
              </div>
              <div class="directory-row root-row">
                <span class="directory-name">
                  <Icon :size="14" name="outline-50" />
                  AddonPackages
                </span>
                <span>{{ totalPackages }}</span>
                <span>{{ formatSize(totalSizeBytes) }}</span>
                <span>100%</span>
              </div>
              <div v-for="row in directoryRows" :key="row.name" class="directory-row">
                <span class="directory-name child-name">
                  <Icon :size="14" name="outline-51" />
                  {{ row.name }}
                </span>
                <span>{{ row.count }}</span>
                <span>{{ formatSize(row.sizeBytes) }}</span>
                <span>{{ formatPercent(row.sizeBytes / totalSizeBytes) }}</span>
              </div>
            </div>
          </section>

          <section class="stats-card glass-panel">
            <h2 class="section-title">{{ $t('statsView.health.title') }}</h2>
            <div class="health-layout">
              <div class="health-ring" :style="healthRingStyle">
                <div class="health-ring-inner">
                  <strong>{{ totalHealthIssues }}</strong>
                  <span>{{ $t('statsView.health.caption') }}</span>
                  <small>{{ formatPercent(healthIssueRate) }}</small>
                </div>
              </div>
              <div class="health-bars">
                <div v-for="item in healthItems" :key="item.label" class="health-item">
                  <div class="bar-label">
                    <span>{{ item.label }}</span>
                    <strong>{{ $t('statsView.health.itemCount', { count: item.count }) }}</strong>
                  </div>
                  <div class="track">
                    <div
                      class="fill"
                      :class="item.className"
                      :style="{ width: `${item.percent}%` }"
                    />
                  </div>
                </div>
              </div>
            </div>
          </section>
          </div>

          <section class="stats-card glass-panel">
            <h2 class="section-title">{{ $t('statsView.category.title') }}</h2>
            <div class="category-layout">
              <div class="donut" :style="{ background: categoryDonutGradient }">
                <div class="donut-inner">
                  <strong>{{ totalPackages }}</strong>
                  <span>{{ $t('statsView.category.total') }}</span>
                </div>
              </div>
              <div class="category-grid">
                <div v-for="item in categoryRows" :key="item.type" class="category-row">
                  <div class="category-name">
                    <span class="type-dot" :style="{ background: item.color }" />
                    <span>{{ item.label }}</span>
                    <strong>{{ item.count }}</strong>
                  </div>
                  <div class="category-track">
                    <div
                      class="category-fill"
                      :style="{ width: `${item.percent}%`, background: item.color }"
                    />
                  </div>
                  <span class="category-percent">{{ item.percent.toFixed(1) }}%</span>
                </div>
              </div>
            </div>
          </section>
        </div>

        <div v-else class="statistics-content analysis-grid">
          <section class="stats-card glass-panel">
            <h2 class="section-title analysis-title">{{ $t('statsView.creators.title') }}</h2>
            <p class="section-description">
              {{ $t('statsView.creators.description') }}
            </p>
            <div class="rank-list">
              <div class="rank-row chart-head" aria-hidden="true">
                <span>#</span>
                <span>{{ $t('statsView.creators.creator') }}</span>
                <span>{{ $t('statsView.creators.compare') }}</span>
                <span>{{ $t('statsView.columns.packages') }}</span>
                <span>{{ $t('statsView.columns.share') }}</span>
              </div>
              <div v-for="(item, index) in authorTopRows" :key="item.creator" class="rank-row">
                <span class="rank-index">{{ index + 1 }}</span>
                <span class="rank-name" :title="item.creator">{{ item.creator }}</span>
                <div class="rank-track" aria-hidden="true">
                  <div
                    class="rank-fill"
                    :style="{ width: `${item.count / authorTopRows[0].count * 100}%` }"
                  />
                </div>
                <span class="rank-count">{{ formatNumber(item.count) }}</span>
                <span class="rank-percent">{{ formatPercent(item.percent / 100) }}</span>
              </div>
            </div>
          </section>

          <section class="stats-card glass-panel">
            <h2 class="section-title">{{ $t('statsView.sizes.title') }}</h2>
            <div class="size-list">
              <div class="size-row chart-head" aria-hidden="true">
                <span>{{ $t('statsView.sizes.range') }}</span>
                <span>{{ $t('statsView.sizes.distribution') }}</span>
                <span>{{ $t('statsView.columns.packages') }}</span>
                <span>{{ $t('statsView.columns.share') }}</span>
              </div>
              <div v-for="item in sizeDistributionRows" :key="item.label" class="size-row">
                <span class="size-label">{{ item.label }}</span>
                <div class="size-track" aria-hidden="true">
                  <div class="size-fill" :style="{ width: `${item.percent}%` }" />
                </div>
                <span class="size-count">{{ formatNumber(item.count) }}</span>
                <span class="size-percent">{{ formatPercent(item.percent / 100) }}</span>
              </div>
            </div>
          </section>
        </div>
      </template>
    </div>
  </div>
</template>

<script setup lang="ts">
import UiChip from '@/components/ui/UiChip.vue'
import PageHeader from '@/components/layout/PageHeader.vue'
import Icon from '@/components/ui/Icon.vue'
import UiButton from '@/components/ui/UiButton.vue'
import { computed, onMounted, ref, watch } from 'vue'
import { storeToRefs } from 'pinia'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import { useAppStore } from '@/stores/app'
import { useCountUp, vScrollReveal } from '@/composables/useMotion'

interface DirectoryRow {
  name: string
  count: number
  sizeBytes: number
}

interface CategoryDefinition {
  type: string
  labelKey: string
  color: string
}

interface LibraryStatisticsResponse {
  totalPackages: number
  totalSizeBytes: number
  averageSizeBytes: number
  disabledPackages: number
  directoryRows: DirectoryRow[]
  categoryRows: { resourceType: string; count: number }[]
  health: {
    fileNameIssues: number
    unknownTypeCount: number
    emptyContentCount: number
  }
  topCreators: { creator: string; count: number }[]
  sizeDistribution: { label: string; count: number }[]
}

const { t } = useI18n()
const appStore = useAppStore()
const { vamRootPath } = storeToRefs(appStore)

const loading = ref(false)
const stats = ref<LibraryStatisticsResponse | null>(null)
const activeTab = ref<'overview' | 'analysis'>('overview')

const categoryDefinitions: CategoryDefinition[] = [
  { type: 'scene', labelKey: 'resourceType.scene', color: 'var(--color-scene)' },
  { type: 'plugin', labelKey: 'resourceType.plugin', color: 'var(--color-plugin)' },
  { type: 'asset', labelKey: 'resourceType.asset', color: 'var(--color-asset)' },
  { type: 'appearance', labelKey: 'resourceType.appearance', color: 'var(--color-appearance)' },
  { type: 'clothing', labelKey: 'resourceType.clothing', color: 'var(--color-clothing)' },
  { type: 'hair', labelKey: 'resourceType.hair', color: 'var(--color-hair)' },
  { type: 'morph', labelKey: 'resourceType.morph', color: 'var(--color-morph)' },
  { type: 'texture', labelKey: 'resourceType.texture', color: 'var(--color-texture)' },
  { type: 'sound', labelKey: 'resourceType.sound', color: 'var(--text-tertiary)' },
  { type: 'other', labelKey: 'packages.filterOther', color: 'var(--text-secondary)' },
  { type: 'unknown', labelKey: 'statsView.category.uncategorized', color: 'var(--text-secondary)' },
]

const totalPackages = computed(() => stats.value?.totalPackages ?? 0)
const totalSizeBytes = computed(() => stats.value?.totalSizeBytes ?? 0)
const averageSizeBytes = computed(() => stats.value?.averageSizeBytes ?? 0)
const totalPackagesAnimated = useCountUp(() => totalPackages.value, (v) => formatNumber(Math.round(v)))
const totalSizeAnimated = useCountUp(() => totalSizeBytes.value, (v) => formatSize(Math.max(0, v)))
const averageSizeAnimated = useCountUp(() => averageSizeBytes.value, (v) => formatSize(Math.max(0, v)))

const directoryRows = computed<DirectoryRow[]>(() =>
  (stats.value?.directoryRows || []).map(row => ({
    ...row,
    name: row.name === '__other__' ? t('statsView.storage.otherLocation') : row.name,
  })),
)

const categoryRows = computed(() => {
  const counts = new Map<string, number>()
  for (const row of stats.value?.categoryRows || []) {
    counts.set(row.resourceType, row.count)
  }

  return categoryDefinitions
    .map(item => {
      const count = counts.get(item.type) || 0
      return {
        ...item,
        label: t(item.labelKey),
        count,
        percent: totalPackages.value > 0 ? count / totalPackages.value * 100 : 0,
      }
    })
    .filter(item => item.count > 0)
    .sort((a, b) => b.count - a.count)
})

const categoryDonutGradient = computed(() => {
  if (categoryRows.value.length === 0) return 'var(--text-primary)'
  let cursor = 0
  const segments = categoryRows.value.map((item) => {
    const start = cursor
    const end = cursor + item.percent
    cursor = end
    return `${item.color} ${start}% ${end}%`
  })
  return `conic-gradient(${segments.join(', ')})`
})

const fileNameIssueCount = computed(() => stats.value?.health.fileNameIssues ?? 0)
const unknownTypeCount = computed(() => stats.value?.health.unknownTypeCount ?? 0)
const emptyContentCount = computed(() => stats.value?.health.emptyContentCount ?? 0)
const totalHealthIssues = computed(() => fileNameIssueCount.value + unknownTypeCount.value + emptyContentCount.value)
const healthIssueRate = computed(() => totalPackages.value > 0 ? totalHealthIssues.value / totalPackages.value : 0)
const healthRingStyle = computed(() => ({
  '--health-angle': `${Math.min(healthIssueRate.value, 1) * 360}deg`,
}))
const healthItems = computed(() => [
  {
    label: t('statsView.health.fileName'),
    count: fileNameIssueCount.value,
    percent: healthPercent(fileNameIssueCount.value),
    className: 'warning',
  },
  {
    label: t('statsView.health.unknownType'),
    count: unknownTypeCount.value,
    percent: healthPercent(unknownTypeCount.value),
    className: 'info',
  },
  {
    label: t('statsView.health.emptyContent'),
    count: emptyContentCount.value,
    percent: healthPercent(emptyContentCount.value),
    className: 'danger',
  },
])

const authorTopRows = computed(() =>
  (stats.value?.topCreators || []).map(item => ({
    creator: item.creator || t('statsView.creators.unknown'),
    count: item.count,
    percent: totalPackages.value > 0 ? item.count / totalPackages.value * 100 : 0,
  })),
)

const sizeDistributionRows = computed(() =>
  (stats.value?.sizeDistribution || []).map(bin => ({
    label: bin.label,
    count: bin.count,
    percent: totalPackages.value > 0 ? bin.count / totalPackages.value * 100 : 0,
  })),
)

let loadSeq = 0

async function loadPackages() {
  const seq = ++loadSeq
  loading.value = true
  try {
    const response = await invoke<LibraryStatisticsResponse>('get_library_statistics', {
      vamRoot: vamRootPath.value || null,
    })
    if (seq === loadSeq) {
      stats.value = response
    }
  } catch (err) {
    console.error('Failed to load SQL library statistics:', err)
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

onMounted(() => {
  void loadPackages()
})

watch(vamRootPath, () => {
  void loadPackages()
})

function healthPercent(count: number): number {
  if (count <= 0) return 0
  if (totalHealthIssues.value === 0) return 0
  return Math.max(4, count / totalHealthIssues.value * 100)
}

function formatNumber(value: number): string {
  return value.toLocaleString('zh-CN')
}

function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1)
  const value = bytes / Math.pow(1024, index)
  return `${value.toFixed(index === 0 ? 0 : 2)}${units[index]}`
}

function formatPercent(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return '0%'
  if (value < 0.001) return '<0.1%'
  return `${(value * 100).toFixed(1)}%`
}
</script>

<style scoped>
.statistics-view {
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.statistics-title {
  margin: 0;
  color: var(--text-primary);
  font-size: var(--text-xl);
  font-weight: var(--font-bold);
}

.statistics-subtitle {
  margin-top: var(--space-2);
  color: var(--text-tertiary);
  font-size: var(--text-sm);
}

.statistics-content {
  flex: 0 0 auto;
  display: flex;
  flex-direction: column;
  gap: var(--space-5);
  min-height: 0;
}

.summary-strip {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  background: var(--bg-elevated);
  border-radius: var(--radius-panel);
  box-shadow: var(--hairline-panel);
  overflow: hidden;
}

.summary-cell {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  padding: var(--space-4) var(--space-5);
  min-width: 0;
}

.summary-cell + .summary-cell {
  border-left: 1px solid var(--border-subtle);
}

.summary-head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  color: var(--text-tertiary);
}

.stats-matrix {
  display: grid;
  grid-template-columns: minmax(0, 1.55fr) minmax(300px, 1fr);
  gap: var(--space-5);
  align-items: start;
}

.analysis-grid {
  display: grid;
  grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr);
  gap: var(--space-5);
  align-items: start;
}

.stats-card {
  padding: var(--space-5);
  border-radius: var(--radius-panel);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-panel);
}

.section-title {
  margin: 0 0 var(--space-4);
  color: var(--text-primary);
  font-size: var(--text-lg);
  font-weight: var(--font-semibold);
}

.analysis-title {
  margin-bottom: var(--space-1);
}

.section-description {
  margin: 0 0 var(--space-4);
  color: var(--text-secondary);
  font-size: var(--text-xs);
}

.summary-label {
  display: block;
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}

.summary-value {
  display: block;
  color: var(--text-primary);
  font-size: var(--text-2xl);
  font-weight: var(--font-semibold);
  font-variant-numeric: tabular-nums;
  line-height: 1.15;
}

.summary-value.highlight {
  background: none;
  color: var(--text-primary);
}

.directory-table {
  overflow: hidden;
  border: none;
  border-radius: var(--radius-sm);
}

.directory-head,
.directory-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 100px 120px 80px;
  align-items: center;
  gap: var(--space-3);
  min-height: 34px;
  padding: 0 var(--space-3);
}

.directory-head {
  color: var(--text-tertiary);
  background: var(--bg-subtle);
  font-size: var(--text-xs);
  font-weight: var(--font-semibold);
}

.directory-row {
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-variant-numeric: tabular-nums;
}

.directory-row + .directory-row {
  border-top: 1px solid var(--border-subtle);
}

.root-row {
  color: var(--text-primary);
}

.directory-name {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.child-name {
  padding-left: var(--space-5);
}

.health-layout,
.category-layout {
  display: grid;
  grid-template-columns: 150px minmax(0, 1fr);
  gap: var(--space-5);
  align-items: center;
}

.health-ring,
.donut {
  display: grid;
  place-items: center;
  width: 126px;
  height: 126px;
  border-radius: var(--radius-full);
  background: conic-gradient(
    var(--color-error) 0 var(--health-angle),
    var(--bg-control) var(--health-angle) 360deg
  );
}

.health-ring-inner,
.donut-inner {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  width: 98px;
  height: 98px;
  border-radius: var(--radius-full);
  background: var(--bg-surface);
  color: var(--text-primary);
}

.health-ring-inner strong,
.donut-inner strong {
  font-size: var(--text-3xl);
  font-variant-numeric: tabular-nums;
}

.health-ring-inner span,
.donut-inner span,
.health-ring-inner small {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}

.health-bars {
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
}

.health-item {
  display: grid;
  gap: var(--space-2);
}

.bar-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  color: var(--text-secondary);
  font-size: var(--text-sm);
}

.bar-label strong {
  color: var(--text-primary);
  font-weight: var(--font-semibold);
}

.track,
.category-track,
.rank-track,
.size-track {
  height: 12px;
  overflow: hidden;
  border-radius: var(--radius-full);
  background: var(--bg-control);
}

.fill,
.category-fill,
.rank-fill,
.size-fill {
  height: 100%;
  border-radius: var(--radius-full);
  min-width: 0;
}

.fill.warning {
  background: var(--color-warning);
}

.fill.info {
  background: var(--color-success);
}

.fill.danger {
  background: var(--color-error);
}

.category-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 320px), 1fr));
  gap: var(--space-2);
}

.category-row {
  display: grid;
  grid-template-columns: 150px minmax(0, 1fr) 52px;
  align-items: center;
  gap: var(--space-3);
  min-height: 34px;
  padding: 0 var(--space-3);
  border: none;
  border-radius: var(--radius-sm);
}

.category-name {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
  color: var(--text-secondary);
  font-size: var(--text-sm);
}

.category-name strong {
  color: var(--text-primary);
  font-variant-numeric: tabular-nums;
}

.type-dot {
  width: 9px;
  height: 9px;
  border-radius: var(--radius-full);
  flex-shrink: 0;
}

.category-percent,
.rank-percent,
.size-percent {
  color: var(--text-secondary);
  font-size: var(--text-xs);
  text-align: right;
  font-variant-numeric: tabular-nums;
}

.rank-list,
.size-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
}

.rank-row {
  display: grid;
  grid-template-columns: 28px minmax(100px, 180px) minmax(48px, 1fr) 72px 64px;
  align-items: center;
  gap: var(--space-3);
}

.rank-row,
.size-row {
  min-height: 30px;
  padding: 0 var(--space-2);
  margin-inline: calc(-1 * var(--space-2));
  border-radius: var(--radius-sm);
  transition: background var(--duration-fast) var(--ease);
}

.rank-row:not(.chart-head):hover,
.size-row:not(.chart-head):hover {
  background: var(--bg-hover);
}

.chart-head {
  color: var(--text-secondary);
  font-size: var(--text-xs);
  border-bottom: 1px solid var(--border-subtle);
  border-radius: var(--radius-none);
  margin-bottom: var(--space-1);
}

.chart-head span:nth-last-child(-n + 2),
.rank-row.chart-head span:first-child {
  text-align: right;
}

.rank-index {
  color: var(--text-secondary);
  font-size: var(--text-sm);
  text-align: right;
  font-variant-numeric: tabular-nums;
}

.rank-name {
  min-width: 0;
  overflow: hidden;
  color: var(--text-secondary);
  font-size: var(--text-sm);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.rank-track,
.size-track {
  height: 8px;
}

.rank-fill,
.size-fill {
  background: var(--accent-secondary);
}

.size-row {
  display: grid;
  grid-template-columns: 104px minmax(48px, 1fr) 72px 64px;
  align-items: center;
  gap: var(--space-3);
}

.size-label,
.size-count,
.rank-count {
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-variant-numeric: tabular-nums;
}

.size-count,
.rank-count {
  color: var(--text-primary);
  text-align: right;
  white-space: nowrap;
}

.loading-panel,
.empty-panel {
  display: grid;
  place-items: center;
  min-height: 260px;
  padding: var(--space-6);
  color: var(--text-secondary);
  text-align: center;
}

.empty-panel h2 {
  margin: 0 0 var(--space-2);
  color: var(--text-primary);
  font-size: var(--text-xl);
}

.empty-panel p {
  margin: 0;
  color: var(--text-tertiary);
  font-size: var(--text-sm);
}

@media (max-width: 1100px) {
  .stats-matrix,
  .analysis-grid,
  .health-layout,
  .category-layout {
    grid-template-columns: 1fr;
  }

  .category-grid {
    grid-template-columns: 1fr;
  }

  .rank-row {
    grid-template-columns: 24px minmax(80px, 120px) minmax(32px, 1fr) 64px 56px;
  }
}

@media (max-width: 760px) {
  .summary-strip {
    grid-template-columns: 1fr;
  }

  .summary-cell + .summary-cell {
    border-left: none;
    border-top: 1px solid var(--border-subtle);
  }

  .rank-row {
    grid-template-columns: 24px minmax(0, 1fr) 64px 56px;
  }

  .size-row {
    grid-template-columns: minmax(0, 1fr) 64px 56px;
  }

  .rank-track,
  .size-track,
  .rank-row.chart-head span:nth-child(3),
  .size-row.chart-head span:nth-child(2) {
    display: none;
  }

  .directory-head,
  .directory-row {
    grid-template-columns: minmax(0, 1fr) 68px 88px 58px;
  }
}

</style>
