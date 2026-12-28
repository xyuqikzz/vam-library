<script setup lang="ts">
/**
 * 空间指挥舱仪表盘（Spatial Command Cockpit）
 * 全屏贯通滚动穿透悬浮玻璃顶栏；
 * 顶层为一体式环境状态与快捷目录传送舱，中层为四联 Linear 遥测横舱，
 * 底层采用 68%/32% 非对称双栏：左栏沉浸全画幅最近入库画廊，右栏 Linear 风格健康分诊台。
 */
import { useRouter } from 'vue-router'
import PageHeader from '@/components/layout/PageHeader.vue'
import UiButton from '@/components/ui/UiButton.vue'
import UiProgress from '@/components/ui/UiProgress.vue'
import { loadPackageThumbnails, resourceCacheRevision } from '@/utils/resourceCache'
import PackageCard from '@/components/packages/PackageCard.vue'
import { useTextScramble, vMagnetic, vMarquee, vScrollReveal } from '@/composables/useMotion'

import { computed, onMounted, onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { storeToRefs } from 'pinia'
import { useI18n } from 'vue-i18n'
import { useAppStore } from '@/stores/app'
import { useLocalLibraryStore } from '@/stores/localLibrary'
import { useNotification } from '@/composables/useNotification'

import StatsBar from '@/components/dashboard/StatsBar.vue'
import QuickActions from '@/components/dashboard/QuickActions.vue'
import HealthStatus from '@/components/dashboard/HealthStatus.vue'
import ResourceDisplay from '@/components/ResourceDisplay.vue'

const appStore = useAppStore()
const localLibraryStore = useLocalLibraryStore()
const notify = useNotification()
const { t } = useI18n()

const { vamRootPath, isScanning, scanProgress } = storeToRefs(appStore)
const {
  dashboardStats: stats,
  recentPackages,
  missingDependencies: missingDependenciesList,
  corruptedPackages: corruptedPackagesList,
  loading,
} = storeToRefs(localLibraryStore)

const thumbnails = ref<Record<string, string | null>>({})
const recentPreviewPackages = computed(() => recentPackages.value.slice(0, 12))

const screenshotPath = computed(() => (
  vamRootPath.value ? `${vamRootPath.value}\\Saves\\scene` : null
))
const appearancePresetPath = computed(() => (
  vamRootPath.value ? `${vamRootPath.value}\\Custom\\Atom\\Person\\Appearance` : null
))
const clothingPresetPath = computed(() => (
  vamRootPath.value ? `${vamRootPath.value}\\Custom\\Atom\\Person\\Clothing` : null
))

onMounted(() => {
  window.requestAnimationFrame(() => {
    window.requestAnimationFrame(() => {
      void localLibraryStore.ensureLoaded().then(() => loadRecentThumbnails())
    })
  })
})

watch([recentPackages, resourceCacheRevision], () => {
  void loadRecentThumbnails()
})

let thumbnailEpoch = 0
onBeforeUnmount(() => { ++thumbnailEpoch })
async function loadRecentThumbnails() {
  const epoch = ++thumbnailEpoch
  await loadPackageThumbnails(
    recentPreviewPackages.value,
    (id, url) => { thumbnails.value[id] = url },
    () => epoch === thumbnailEpoch,
  )
}

async function openPath(path: string) {
  try {
    await invoke('open_path_in_explorer', { path })
  } catch (e) {
    notify.error(String(e))
  }
}

async function openGameConfig() {
  if (!vamRootPath.value) return
  try {
    await invoke('launch_vam_config', { vamRoot: vamRootPath.value })
    notify.success(t('dashboard.gameConfigLaunched'))
  } catch (e) {
    notify.error(String(e))
  }
}

const router = useRouter()
async function scanDashboard() {
  if (!vamRootPath.value || isScanning.value) return
  try {
    await appStore.startScan(vamRootPath.value)
  } catch (error) {
    notify.error(String(error), t('dashboard.scanFailed'))
  }
}
const totalIssues = computed(() =>
  stats.value.missing_dependencies + stats.value.corrupted_packages + stats.value.duplicate_resources,
)
// 环境就绪状态徽章接入 200ms 短促字符解码动效
const cockpitStatusText = useTextScramble(
  () => (vamRootPath.value ? t('spatial.cockpitReady') : t('spatial.cockpitUnconfigured')),
  200,
)
</script>

<template>
  <div class="dashboard-page">
    <PageHeader :title="t('sidebar.dashboard')">
      <template #actions>
        <UiButton icon="upload" @click="router.push('/ingestion')">
          {{ t('sidebar.ingestion') }}
        </UiButton>
        <UiButton
          v-magnetic="{ strength: 3 }"
          variant="primary"
          icon="refresh"
          :loading="isScanning"
          :loading-text="t('toolbar.scanning')"
          :disabled="isScanning || !vamRootPath"
          @click="scanDashboard"
        >
          {{ t('ui.startScan') }}
        </UiButton>
      </template>
    </PageHeader>
    <div class="dashboard-content">
      <ResourceDisplay
        :packages="recentPreviewPackages"
        view-mode="small-card"
        :result-count-label="t('dashboard.recentPackages')"
        :empty-title="t('dashboard.noRecentPackages')"
        :empty-description="t('dashboard.noRecentPackagesDesc')"
        show-quick-delete
        @package-deleted="localLibraryStore.refreshAll('refreshing')"
      >
        <template #browser="{ openDetails, launchPackage }">
          <div class="dashboard resource-content-scrollable">
            <div v-if="isScanning" class="scan-banner obsidian-surface">
              <UiProgress
                circular
                :value="scanProgress?.processed_files || 0"
                :max="scanProgress?.total_files || 1"
                :label="t('toolbar.scanning')"
              />
              <div class="scan-text">
                <strong>{{ t('toolbar.scanning') }}</strong>
                <span :title="scanProgress?.current_file">{{ scanProgress?.current_file }}</span>
                <UiProgress
                  :value="scanProgress?.processed_files || 0"
                  :max="scanProgress?.total_files || 1"
                  :indeterminate="!scanProgress?.total_files"
                  :label="t('toolbar.scanning')"
                />
              </div>
              <span class="scan-stats">
                {{ scanProgress?.processed_files || 0 }} / {{ scanProgress?.total_files || 0 }}
              </span>
            </div>

            <!-- 顶层指挥舱：目录环境状态 + 快捷传送胶囊组（聚光灯 + 微视差） -->
            <section class="cockpit-hero" :aria-label="t('dashboard.quickOpen')">
              <div class="cockpit-env">
                <span class="env-pill" :class="{ ready: Boolean(vamRootPath) }" :aria-label="vamRootPath ? t('spatial.cockpitReady') : t('spatial.cockpitUnconfigured')">
                  <span class="env-dot" aria-hidden="true" />
                  {{ cockpitStatusText }}
                </span>
                <div class="env-path-clip">
                  <span v-marquee class="env-path" :title="vamRootPath || ''">{{ vamRootPath || t('gameContent.noGame') }}</span>
                </div>
              </div>
              <QuickActions
                :vam-root="vamRootPath"
                :screenshot-path="screenshotPath"
                :appearance-preset-path="appearancePresetPath"
                :clothing-preset-path="clothingPresetPath"
                @open="openPath"
                @game-config="openGameConfig"
              />
            </section>

            <!-- 中层：iOS 27 一体式四联遥测横舱 -->
            <StatsBar :stats="stats" :loading="loading" />

            <!-- 底层：非对称工作台（左沉浸画廊 · 右圆润健康分诊台） -->
            <div class="content-grid">
              <div class="dashboard-left">
                <section v-scroll-reveal class="dashboard-section">
                  <div class="section-bar">
                    <h2>{{ t('dashboard.recentPackages') }}</h2>
                    <UiButton size="sm" variant="ghost" @click="router.push('/packages')">
                      {{ t('sidebar.packages') }}
                    </UiButton>
                  </div>
                  <div v-if="loading" class="recent-grid resource-grid">
                    <PackageCard
                      v-for="i in 4"
                      :key="i"
                      :item="{ id: String(i), name: '' }"
                      loading
                    />
                  </div>
                  <div v-else-if="recentPreviewPackages.length" class="recent-grid resource-grid stagger-grid">
                    <PackageCard
                      v-for="pkg in recentPreviewPackages"
                      :key="pkg.id"
                      :item="pkg"
                      :image="thumbnails[pkg.id]"
                      :fresh="Date.now() - new Date(pkg.scan_time).getTime() < 86400000"
                      :can-launch="pkg.resource_types.includes('scene')"
                      @select="openDetails(pkg)"
                      @details="openDetails(pkg)"
                      @launch="launchPackage(pkg)"
                      @more="openDetails(pkg)"
                    />
                  </div>
                  <div v-else class="dashboard-empty">
                    <p>{{ t(vamRootPath ? 'dashboard.noRecentPackagesDesc' : 'packages.noPackagesDesc') }}</p>
                    <UiButton v-if="!vamRootPath" v-magnetic variant="primary" @click="router.push('/settings')">
                      {{ t('dashboard.selectVamDirectory') }}
                    </UiButton>
                  </div>
                </section>
              </div>

              <aside v-scroll-reveal="{ delay: 60 }" class="health-panel">
                <div class="health-head">
                  <h2>{{ t('dashboard.healthReport') }}</h2>
                  <span :class="{ 'is-ok': !totalIssues }">
                    {{ totalIssues ? t('dashboard.issuesFound', { count: totalIssues }) : t('dashboard.noIssuesFound') }}
                  </span>
                </div>
                <HealthStatus
                  :missing="stats.missing_dependencies"
                  :corrupted="stats.corrupted_packages"
                  :duplicates="stats.duplicate_resources"
                  :missing-list="missingDependenciesList"
                  :corrupted-list="corruptedPackagesList"
                  @repaired="localLibraryStore.refreshAll('refreshing')"
                />
              </aside>
            </div>
          </div>
        </template>
      </ResourceDisplay>
    </div>
  </div>
</template>

<style scoped>
.dashboard-page {
  position: relative;
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  overflow: hidden;
}

.dashboard-content {
  flex: 1;
  min-height: 0;
  padding: 0 var(--space-page-x);
}

.dashboard {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  min-width: 0;
  overflow-y: auto;
  gap: var(--space-section);
  padding: var(--space-page-y) var(--focus-room) var(--spatial-bottom-clearance);
  margin: 0 calc(-1 * var(--focus-room));
}

.cockpit-hero {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  flex-shrink: 0;
  gap: var(--space-3) var(--space-4);
  padding: var(--space-3) var(--space-4);
  border-radius: var(--radius-panel);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-panel);
  transform: translate3d(0, calc(var(--parallax-y, 0px) * -0.25), 0);
}

.cockpit-env {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  min-width: 0;
  flex: 1 1 240px;
}

.env-path-clip {
  min-width: 0;
  flex: 1;
  overflow: hidden;
}

.env-pill {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  height: 24px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  background: var(--bg-input);
  color: var(--text-tertiary);
  font-size: var(--text-xs);
  font-weight: var(--font-medium);
  flex-shrink: 0;
}

.env-pill.ready {
  background: var(--color-success-bg);
  color: var(--color-success);
}

.env-dot {
  width: 6px;
  height: 6px;
  border-radius: var(--radius-full);
  background: currentColor;
}

.env-path {
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.scan-banner {
  display: flex;
  align-items: center;
  gap: var(--space-4);
  padding: var(--space-4) var(--space-panel);
  border-radius: var(--radius-lg);
}

.scan-text {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  flex: 1;
  min-width: 0;
}

.scan-text strong {
  font-size: var(--text-md);
  font-weight: var(--font-bold);
}

.scan-text > span {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: var(--text-sm);
  color: var(--text-tertiary);
}

.scan-stats {
  font-family: var(--font-mono);
  font-size: var(--text-sm);
  color: var(--text-secondary);
}

.content-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(300px, 0.46fr);
  gap: var(--space-6);
  align-items: start;
}

.dashboard-left {
  display: flex;
  flex-direction: column;
  gap: var(--space-section);
  min-width: 0;
}

.dashboard-section {
  min-width: 0;
}

.section-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: var(--space-stack);
}

.dashboard-section h2 {
  font-size: var(--text-lg);
  font-weight: var(--font-bold);
  line-height: var(--leading-tight);
  margin: 0;
}

.health-panel {
  position: sticky;
  top: 0;
  padding: var(--space-panel);
  border-radius: var(--radius-panel);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-panel);
}

.health-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-item);
  margin-bottom: var(--space-stack);
}

.health-head h2 {
  margin: 0;
  font-size: var(--text-lg);
}

.health-head > span {
  font-size: var(--text-xs);
  color: var(--color-warning);
  background: var(--color-warning-bg);
  border-radius: var(--radius-full);
  padding: var(--space-1) var(--space-2);
}

.health-head > span.is-ok {
  color: var(--color-success);
  background: var(--color-success-bg);
}

.dashboard-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--space-4);
  padding: var(--space-8) var(--space-6);
  background: var(--bg-elevated);
  border-radius: var(--radius-xl);
  box-shadow: var(--hairline-panel);
  color: var(--text-secondary);
  font-size: var(--text-base);
}

@media (max-width: 1080px) {
  .content-grid {
    grid-template-columns: 1fr;
  }
  .health-panel {
    position: static;
  }
}

@media (max-width: 800px) {
  .dashboard-content {
    padding: 0 var(--space-4);
  }
}
</style>
