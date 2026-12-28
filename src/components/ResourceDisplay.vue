<script setup lang="ts">
import PackageCard from '@/components/packages/PackageCard.vue'
import PackageDetails from '@/components/packages/PackageDetails.vue'
import UiButton from '@/components/ui/UiButton.vue'
import UiSegmented from '@/components/ui/UiSegmented.vue'
import UiSelect from '@/components/ui/UiSelect.vue'
import UiMenu from '@/components/ui/UiMenu.vue'
import UiCheckbox from '@/components/ui/UiCheckbox.vue'
import { resourceColor, resourceThumbnail, resourceVersion } from '@/utils/resourcePresentation'

import { formatSize } from '@/utils/bytes'
import { ref, watch, computed, onUnmounted, useSlots } from 'vue'
import { useI18n } from 'vue-i18n'
import EmptyState from '@/components/common/EmptyState.vue'
import { useNotification } from '@/composables/useNotification'
import type { PackageDisplayItem } from '@/types/package'
import CleanupToolbar from '@/components/CleanupToolbar.vue'
import { useCleanupStore } from '@/stores/cleanup'
import { useResourceActions } from '@/composables/useResourceActions'
import { useFavoritesStore } from '@/stores/favorites'
import { loadPackageThumbnails, resourceCacheRevision } from '@/utils/resourceCache'

export interface StatusTag {
  label: string
  tone: 'error' | 'warning' | 'neutral'
}

interface QuickDeleteResult {
  deleted_package_ids: string[]
  skipped_package_ids: string[]
  deleted_count: number
  skipped_count: number
  deleted_file_count: number
  freed_bytes: number
}

const props = withDefaults(
  defineProps<{
    packages: PackageDisplayItem[]
    viewMode: 'large-card' | 'small-card' | 'list'
    resultCountLabel: string
    emptyTitle: string
    emptyDescription: string
    emptyIcon?: string
    showQuickDelete?: boolean
    hideControls?: boolean
    previewList?: boolean
    missingCounts?: Record<string, number>
    organizing?: boolean
    /** Short status tags per package id, e.g. problems found by the cleanup check. */
    statusTags?: Record<string, StatusTag[]>
    /** 全局已有标签列表，用于详情页推荐与清理页批量打标。 */
    availableTags?: string[]
    /** 后端分页受控模式（大库模式由父级提供当前页切片与总数）。 */
    serverPaged?: boolean
    totalCount?: number
    page?: number
    pageSize?: number
  }>(),
  {
    emptyIcon: 'M12 2L3 7V17L12 22L21 17V7L12 2ZM12 12L21 7M12 12V22M12 12L3 7',
    showQuickDelete: false,
    organizing: false,
    availableTags: () => [],
    serverPaged: false,
  },
)

const emit = defineEmits<{
  'update:viewMode': [mode: 'large-card' | 'small-card' | 'list']
  'update:page': [page: number]
  'update:pageSize': [size: number]
  'packageDeleted': [result: QuickDeleteResult]
  'tagsChange': [packageId: string, tags: string[]]
  'enabledChange': [packageId: string, enabled: boolean]
}>()

const { t } = useI18n()
const notify = useNotification()
const slots = useSlots()
const cleanup = useCleanupStore()
const favorites = useFavoritesStore()
async function unprotect(id: string) { try { await cleanup.update('unprotect', [id]) } catch (e) { notify.error(String(e)) } }

function getVarFileName(pkg: { id: string; file_path?: string } | null): string {
  if (!pkg) return ''
  if (pkg.file_path) {
    const parts = pkg.file_path.split(/[/\\]/)
    const last = parts[parts.length - 1]
    if (last && last.endsWith('.var')) return last
  }
  return pkg.id ? `${pkg.id}.var` : ''
}

// ── 分页 ─────────────────────────────────────────────────────
const pageSizes = [50, 100, 200, 400]
const localPage = ref(1)
const localPageSize = ref(100)

const currentPage = computed({
  get: () => (props.serverPaged && props.page !== undefined ? props.page : localPage.value),
  set: (value: number) => {
    const next = Math.max(1, value)
    localPage.value = next
    if (props.serverPaged) emit('update:page', next)
  },
})

const pageSize = computed({
  get: () => (props.serverPaged && props.pageSize !== undefined ? props.pageSize : localPageSize.value),
  set: (value: number) => {
    localPageSize.value = value
    if (props.serverPaged) emit('update:pageSize', value)
  },
})

watch(
  () => [props.packages.length, props.viewMode],
  () => {
    if (!props.serverPaged) localPage.value = 1
  },
)

const effectiveTotal = computed(() =>
  props.serverPaged ? (props.totalCount ?? props.packages.length) : props.packages.length,
)
const totalPages = computed(() => Math.max(1, Math.ceil(effectiveTotal.value / pageSize.value)))
const paginatedPackages = computed(() => {
  if (props.serverPaged) return props.packages
  const start = (currentPage.value - 1) * pageSize.value
  return props.packages.slice(start, start + pageSize.value)
})
const paginationInfo = computed(() => {
  if (effectiveTotal.value === 0) return '0 / 0'
  const start = (currentPage.value - 1) * pageSize.value + 1
  const end = Math.min(start + paginatedPackages.value.length - 1, effectiveTotal.value)
  return `${start}-${end} / ${effectiveTotal.value}`
})

// URLs and negative results are shared across pages; no 50-image eviction loop.
const thumbnails = ref<Record<string, string | null>>({})
const thumbErrors = ref<Set<string>>(new Set())
let thumbnailEpoch = 0
function onThumbError(id: string) { thumbErrors.value.add(id); delete thumbnails.value[id] }
watch([paginatedPackages, resourceCacheRevision], () => {
  const epoch = ++thumbnailEpoch
  thumbErrors.value.clear()
  if (slots.browser) return
  void loadPackageThumbnails(paginatedPackages.value, (id, url, error) => {
    if (error) thumbErrors.value.add(id)
    else thumbnails.value[id] = url
  }, () => epoch === thumbnailEpoch)
}, { immediate: true })
onUnmounted(() => { ++thumbnailEpoch })

// Shared details own all preview, action and dependency behavior.
const selectedPackage = ref<PackageDisplayItem | null>(null)
const packageDetails = ref<InstanceType<typeof PackageDetails> | null>(null)
const extractingCharacter = ref(false)
watch(() => props.packages, packages => {
  const previous = selectedPackage.value
  if (!previous) return
  const latest = packages.find(pkg => pkg.id === previous.id)
  if (!latest) return
  selectedPackage.value = latest
  if (latest.file_path !== previous.file_path || latest.scan_time !== previous.scan_time) {
    delete thumbnails.value[latest.id]; thumbErrors.value.delete(latest.id)
  }
})
function selectPackage(pkg: PackageDisplayItem) {
  if (extractingCharacter.value) return
  packageDetails.value?.resetNavigation()
  selectedPackage.value = pkg
}
// ── 工具函数 ────────────────────────────────────────────────

function formatTime(iso: string): string {
  if (!iso) return '-'
  try {
    const d = new Date(iso)
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
  } catch { return iso.slice(0, 10) }
}

function resourceTypeLabel(type: string): string {
  const key = `resourceType.${type}`
  const translated = t(key)
  return translated !== key ? translated : type
}

const previewId = ref('')
const previewItem = computed(() => paginatedPackages.value.find(pkg => pkg.id === previewId.value) ?? paginatedPackages.value[0])
function stepPreview(event: KeyboardEvent, pkg: PackageDisplayItem) {
  if (!props.previewList || !['ArrowUp', 'ArrowDown'].includes(event.key)) return
  const buttons = (event.currentTarget as HTMLElement).closest('.resource-list')?.querySelectorAll<HTMLElement>('.list-open')
  if (!buttons?.length) return
  event.preventDefault()
  const i = paginatedPackages.value.indexOf(pkg) + (event.key === 'ArrowUp' ? -1 : 1)
  buttons[Math.min(buttons.length - 1, Math.max(0, i))].focus()
}
const detailsExpanded = ref(false)
const viewOptions = computed(() => [
 { value: 'large-card', label: t('packages.cardView'), icon: 'grid' as const },
 { value: 'list', label: t('packages.listView'), icon: 'list' as const },
])
const { cardMenuOpen, cardMenuAnchor, cardMenuPoint, cardMenuItems, openDetails, openCardMenu, queueSceneAction, handleCardAction, packageShortcut } = useResourceActions({
  selected: selectedPackage, details: packageDetails, busy: extractingCharacter, expanded: detailsExpanded,
  key: pkg => pkg.id, select: selectPackage, isScene: pkg => pkg.resource_types.includes('scene'),
  isPackage: () => true, canDelete: () => props.showQuickDelete,
})
function closeDetails() { if (!extractingCharacter.value) selectedPackage.value = null }
function viewChanged(value: string) { if (value === 'large-card' || value === 'small-card' || value === 'list') emit('update:viewMode', value) }
defineExpose({ selectPackage, openDetails })
</script>
<template>
  <div class="resource-display">
    <div class="resource-browser">
      <slot
        name="browser"
        :select-package="selectPackage"
        :open-details="openDetails"
        :launch-package="(pkg: PackageDisplayItem) => queueSceneAction(pkg, 'launch')"
      >
        <div v-if="!hideControls" class="view-controls">
          <span class="result-count">{{ resultCountLabel }}</span>
          <div class="controls-right">
            <slot name="actions" />
            <UiSegmented
              :model-value="viewMode === 'small-card' ? 'large-card' : viewMode"
              :options="viewOptions"
              :label="t('ui.view')"
              icon-only
              @update:model-value="viewChanged"
            />
          </div>
        </div>
        <slot name="filters" />
        <div v-if="packages.length" class="resource-content-area">
          <div class="resource-content-scrollable">
            <div
              v-if="viewMode !== 'list'"
              class="package-grid resource-grid stagger-grid"
              :class="{ 'landscape-grid': viewMode === 'small-card' }"
            >
              <div v-for="pkg in paginatedPackages" :key="pkg.id" class="package-cell">
                <PackageCard
                  :item="pkg"
                  @keydown="packageShortcut($event, pkg)"
                  :image="thumbnails[pkg.id]"
                  :landscape="viewMode === 'small-card'"
                  :selected="selectedPackage?.id === pkg.id"
                  :missing="missingCounts?.[pkg.id]"
                  :favorite="favorites.countFor(pkg.id) > 0"
                  :favorite-title="t('ui.favoriteScenes', { count: favorites.countFor(pkg.id) })"
                  :can-launch="pkg.resource_types.includes('scene')"
                  :multi-select="organizing"
                  :checked="cleanup.selected.has(pkg.id.toLowerCase())"
                  :selection-disabled="organizing && cleanup.protectedIds.has(pkg.id.toLowerCase())"
                  @toggle="cleanup.toggle(pkg.id, paginatedPackages.map(p => p.id), $event.shiftKey)"
                  @select="openDetails(pkg)"
                  @details="openDetails(pkg)"
                  @launch="queueSceneAction(pkg, 'launch')"
                  @more="openCardMenu(pkg, $event)"
                  @image-error="onThumbError(pkg.id)"
                >
                  <template v-if="statusTags?.[pkg.id]?.length" #badge>
                    <span class="status-tags">
                      <span
                        v-for="tag in statusTags[pkg.id]"
                        :key="tag.label"
                        class="status-tag"
                        :class="tag.tone"
                      >{{ tag.label }}</span>
                    </span>
                  </template>
                </PackageCard>
                <UiButton
                  v-if="organizing && cleanup.markMap.get(pkg.id.toLowerCase())?.protected"
                  class="cleanup-unprotect"
                  size="sm"
                  variant="ghost"
                  @click="unprotect(pkg.id)"
                >
                  {{ t('cleanup.unprotect') }}
                </UiButton>
              </div>
            </div>
            <div v-else class="resource-list" role="table">
              <div class="list-header" role="row">
                <span>{{ t('packages.package') }}</span>
                <span>{{ t('packages.type') }}</span>
                <span>{{ t('packages.size') }}</span>
                <span>{{ t('packages.deps') }}</span>
                <span>{{ t('packages.importTime') }}</span>
              </div>
              <div
                v-for="pkg in paginatedPackages"
                :key="pkg.id"
                class="list-row"
                :class="{ selected: selectedPackage?.id === pkg.id || (previewList && !organizing && previewItem?.id === pkg.id) }"
                @pointerenter="previewList && (previewId = pkg.id)"
                role="row"
                @contextmenu.prevent="openCardMenu(pkg, $event)"
              >
                <div class="list-package" role="cell">
                  <UiCheckbox
                    v-if="organizing"
                    :model-value="cleanup.selected.has(pkg.id.toLowerCase())"
                    :disabled="cleanup.protectedIds.has(pkg.id.toLowerCase())"
                    :label="pkg.id"
                    @update:model-value="cleanup.toggle(pkg.id, paginatedPackages.map(p => p.id), false)"
                  />
                  <button
                    type="button"
                    class="list-open"
                    @focus="previewId = pkg.id"
                    @keydown="stepPreview($event, pkg); packageShortcut($event, pkg)"
                    @click="openDetails(pkg)"
                    @dblclick="openDetails(pkg)"
                    @keydown.space.prevent="openDetails(pkg)"
                  >
                    <img
                      v-if="thumbnails[pkg.id]"
                      data-resource-preview
                      :src="thumbnails[pkg.id] || undefined"
                      :alt="getVarFileName(pkg)"
                      @error="onThumbError(pkg.id)"
                    />
                    <span
                      v-else
                      class="list-placeholder"
                      :style="{ background: resourceThumbnail(pkg.resource_types[0]) }"
                    />
                    <span>
                      <strong>{{ pkg.name }}</strong>
                      <small>{{ pkg.creator }} · {{ resourceVersion(pkg) }}</small>
                    </span>
                  </button>
                  <span v-if="statusTags?.[pkg.id]?.length" class="list-tags">
                    <span
                      v-for="tag in statusTags[pkg.id]"
                      :key="tag.label"
                      class="status-tag"
                      :class="tag.tone"
                    >{{ tag.label }}</span>
                  </span>
                </div>
                <span
                  role="cell"
                  class="list-type"
                  :style="{ color: resourceColor(pkg.resource_types[0]) }"
                >
                  {{ resourceTypeLabel(pkg.resource_types[0] || 'other') }}
                </span>
                <span role="cell">{{ formatSize(pkg.size_bytes) }}</span>
                <!-- 依赖数后面直接标出缺几个；不缺就不额外写字，避免整列都是"已安装" -->
                <span role="cell" class="list-deps">
                  {{ pkg.dependency_count }}
                  <span v-if="missingCounts?.[pkg.id]" class="warning">
                    · {{ t('ui.missing', { count: missingCounts[pkg.id] }) }}
                  </span>
                </span>
                <span role="cell">{{ formatTime(pkg.scan_time) }}</span>
              </div>
            </div>
          </div>
          <aside v-if="previewList && viewMode === 'list' && !organizing && previewItem" class="list-preview" :aria-label="t('obsidian.preview')">
            <div class="list-preview-art">
              <img v-if="thumbnails[previewItem.id]" data-resource-preview :src="thumbnails[previewItem.id] || undefined" :alt="previewItem.name" />
              <span v-else>{{ resourceTypeLabel(previewItem.resource_types[0] || 'other') }}</span>
            </div>
            <div class="list-preview-copy"><h2>{{ previewItem.name }}</h2><p>{{ previewItem.creator }} · {{ resourceVersion(previewItem) }}</p>
              <dl><div><dt>{{ t('packages.size') }}</dt><dd>{{ formatSize(previewItem.size_bytes) }}</dd></div>
                <div><dt>{{ t('packages.deps') }}</dt><dd>{{ previewItem.dependency_count }}</dd></div></dl>
              <UiButton variant="secondary" @click="openDetails(previewItem)">{{ t('obsidian.details') }}</UiButton>
            </div>
          </aside>
        </div>
        <div v-else class="empty-wrapper">
          <EmptyState :icon="emptyIcon" :title="emptyTitle" :description="emptyDescription">
            <template v-if="$slots['empty-action']" #action><slot name="empty-action" /></template>
          </EmptyState>
        </div>
        <CleanupToolbar
          v-if="organizing"
          :packages="packages"
          :page-ids="paginatedPackages.map(p => p.id)"
          :available-tags="availableTags"
        />
        <nav
          v-if="packages.length"
          :aria-label="t('gameContent.pagination')"
          class="pagination-bar floating-pagination obsidian-surface"
        >
          <span class="pagination-info">{{ paginationInfo }}</span>
          <div class="pagination-controls">
            <UiSelect
              :model-value="String(pageSize)"
              size="sm"
              placement="bottom-end"
              :aria-label="t('ui.perPageLabel')"
              class="page-size-select"
              :options="pageSizes.map((size) => ({ value: String(size), label: t('ui.perPage', { count: size }) }))"
              @update:model-value="pageSize = Number($event); currentPage = 1"
            />
            <UiButton
              size="sm"
              variant="ghost"
              icon="chevrons-left"
              icon-only
              :aria-label="t('ui.firstPage')"
              :disabled="currentPage <= 1"
              @click="currentPage = 1"
            />
            <UiButton
              size="sm"
              variant="ghost"
              icon="chevron-left"
              icon-only
              :aria-label="t('gameContent.previous')"
              :disabled="currentPage <= 1"
              @click="currentPage--"
            />
            <span>{{ currentPage }} / {{ totalPages }}</span>
            <UiButton
              size="sm"
              variant="ghost"
              icon="chevron-right"
              icon-only
              :aria-label="t('gameContent.next')"
              :disabled="currentPage >= totalPages"
              @click="currentPage++"
            />
            <UiButton
              size="sm"
              variant="ghost"
              icon="chevrons-right"
              icon-only
              :aria-label="t('ui.lastPage')"
              :disabled="currentPage >= totalPages"
              @click="currentPage = totalPages"
            />
          </div>
        </nav>
      </slot>
    </div>
    <PackageDetails v-if="selectedPackage" ref="packageDetails" :key="selectedPackage.id"
      :item="selectedPackage" :image="thumbnails[selectedPackage.id]" v-model:expanded="detailsExpanded"
      :show-quick-delete="showQuickDelete" :available-tags="availableTags" @busy-change="extractingCharacter = $event" @close="closeDetails"
      @package-deleted="emit('packageDeleted', $event)" @tags-change="(id, tags) => emit('tagsChange', id, tags)" @enabled-change="(id, enabled) => emit('enabledChange', id, enabled)" />
    <UiMenu
      v-model:open="cardMenuOpen"
      :anchor="cardMenuAnchor"
      :x="cardMenuPoint.x"
      :y="cardMenuPoint.y"
      :items="cardMenuItems"
      :label="t('ui.packageActions')"
      @select="handleCardAction"
    />

  </div>
</template>
<style scoped>
.resource-display {
  display: flex;
  gap: var(--space-4);
  height: 100%;
  min-width: 0;
  min-height: 0;
  position: relative;
  overflow: hidden;
}
.resource-browser {
  position: relative;
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}
.view-controls {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--space-3);
}
.controls-right {
  display: flex;
  gap: var(--space-2);
  align-items: center;
  flex-wrap: wrap;
}
.result-count,
.pagination-info {
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-secondary);
}
.resource-content-area {
  flex: 1;
  min-height: 0;
  display: flex;
}
.resource-content-scrollable {
  flex: 1;
  overflow: auto;
  min-height: 0;
  min-width: 0;
  padding: var(--resource-scroll-top, var(--space-1)) var(--space-1) var(--spatial-bottom-clearance);
}

.package-cell {
  min-width: 0;
  position: relative;
}
/* 卡片上的状态标签放在类型角标下面，和它左对齐。 */
.status-tags {
  position: absolute;
  top: calc(var(--space-2) + 22px + var(--space-1));
  left: var(--space-2);
  z-index: 2;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--space-1);
  pointer-events: none;
}
.list-tags {
  display: flex;
  flex-shrink: 0;
  gap: var(--space-1);
}
.status-tag {
  display: inline-flex;
  align-items: center;
  min-height: 22px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  font-size: var(--text-xs);
  font-weight: var(--font-medium);
  white-space: nowrap;
  background: var(--material-chip);
  box-shadow: var(--surface-outline);
  color: var(--text-primary);
}
.status-tag.error {
  background: var(--color-error);
  color: var(--color-error-ink);
}
.status-tag.warning {
  background: var(--color-warning);
  color: var(--color-warning-ink);
}
.cleanup-unprotect {
  position: absolute;
  bottom: 58px;
  left: 8px;
  z-index: 4;
  background: var(--material-on-image);
  color: var(--card-scrim-text);
  box-shadow: none;
}
.cleanup-unprotect:hover:not(:disabled) {
  background: color-mix(in srgb, var(--material-on-image) 88%, var(--card-scrim-text));
  color: var(--card-scrim-text);
}
.list-header,
.list-row {
  display: grid;
  grid-template-columns: minmax(200px, 1fr) 88px 96px 96px 112px;
  align-items: center;
  gap: var(--space-3);
  min-width: 680px;
}
.list-header {
  height: 36px;
  padding: 0 var(--space-3);
  font-size: var(--text-xs);
  color: var(--text-tertiary);
}
.list-row {
  min-height: 54px;
  border-radius: var(--radius-control);
  font-size: var(--text-sm);
  padding: 0 var(--space-3);
  transition: background-color var(--duration-fast) var(--ease-out);
}
.list-row + .list-row {
  border-top: 1px solid var(--border-subtle);
}
.list-row:hover {
  background: var(--bg-hover);
}
.list-row.selected {
  background: var(--accent-subtle);
  box-shadow: inset 0 0 0 1px var(--border-accent);
}
.list-package,
.list-open {
  display: flex;
  align-items: center;
  min-width: 0;
  gap: var(--space-3);
}
.list-open {
  width: 100%;
  text-align: left;
  border-radius: var(--radius-sm);
}
.list-open img,
.list-placeholder {
  width: 40px;
  height: 30px;
  flex-shrink: 0;
  object-fit: cover;
  border-radius: var(--radius-xs);
  background: var(--thumb-other);
}
.list-open > span:last-child {
  min-width: 0;
}
.list-open strong,
.list-open small {
  display: block;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.list-open strong {
  font-size: var(--text-base);
}
.list-open small {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}
.warning {
  color: var(--color-warning);
}
.pagination-controls {
  display: flex;
  align-items: center;
  gap: var(--space-1);
  font-size: var(--text-sm);
}
/* 与旁边 32 高的翻页按钮同高 */
.page-size-select {
  min-width: 96px;
  margin-right: var(--space-2);
}
.page-size-select :deep(.ui-select-trigger) {
  border-radius: var(--radius-full);
  font-size: var(--text-xs);
}
.pagination-controls > span {
  min-width: 48px;
  text-align: center;
  color: var(--text-primary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  font-variant-numeric: tabular-nums;
}
.empty-wrapper {
  flex: 1;
  min-height: 0;
  overflow: auto;
  display: flex;
  padding-top: var(--resource-scroll-top, 0px);
}
.empty-wrapper > :deep(.empty-state) {
  margin: auto;
}
@media (max-width: 760px) {
  .resource-display {
    flex-direction: column;
  }
}
.list-preview { align-self: flex-start; width: clamp(240px, 25%, 360px); margin-left: var(--space-grid); background: var(--material-content); border-radius: var(--radius-panel); box-shadow: var(--hairline-panel); overflow: auto; max-height: calc(100% - var(--spatial-bottom-clearance)); }
.list-preview-art { display: grid; place-items: center; aspect-ratio: 3 / 2; background: var(--bg-base); color: var(--text-secondary); }
.list-preview-art img { display: block; width: 100%; height: 100%; min-height: 0; object-fit: contain; }
.list-preview-copy { display: grid; justify-items: start; gap: var(--space-3); padding: var(--space-panel); overflow-wrap: anywhere; }
.list-preview-copy h2, .list-preview-copy p, .list-preview-copy dl, .list-preview-copy dd { margin: 0; }
.list-preview-copy h2 { font-size: var(--text-xl); }
.list-preview-copy p, .list-preview-copy dt { color: var(--text-secondary); }
.list-preview-copy dl { width: 100%; }
.list-preview-copy dl div { display: flex; justify-content: space-between; padding-block: var(--space-2); border-bottom: 1px solid var(--border-subtle); }
@media (max-width: 1250px) { .list-preview { display: none; } }
</style>
