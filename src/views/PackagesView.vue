<script setup lang="ts">
import PageHeader from '@/components/layout/PageHeader.vue'
import UiButton from '@/components/ui/UiButton.vue'
import UiChip from '@/components/ui/UiChip.vue'
import UiSegmented from '@/components/ui/UiSegmented.vue'
import UiSelect from '@/components/ui/UiSelect.vue'
import UiMenu, { type MenuItem } from '@/components/ui/UiMenu.vue'
import Icon from '@/components/ui/Icon.vue'
import { formatSize } from '@/utils/bytes'
import { resourceColor } from '@/utils/resourcePresentation'

import { computed, onMounted, onUnmounted, onActivated, onDeactivated, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { storeToRefs } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import { useAppStore } from '@/stores/app'
import { useLocalLibraryStore } from '@/stores/localLibrary'
import { useFavoritesStore } from '@/stores/favorites'
import SearchInput from '@/components/common/SearchInput.vue'
import ResourceDisplay from '@/components/ResourceDisplay.vue'
import ShareModal from '@/components/ShareModal.vue'
import type { PackageDisplayItem } from '@/types/package'
import { vMagnetic } from '@/composables/useMotion'

const { t } = useI18n()
const router = useRouter()
const appStore = useAppStore()
const localLibraryStore = useLocalLibraryStore()
const { vamRootPath, isScanning, searchQuery } = storeToRefs(appStore)
const { packages, packageFolders: folderPaths, allTags } = storeToRefs(localLibraryStore)

const viewMode = ref<'large-card' | 'small-card' | 'list'>('large-card')
const sortBy = ref('imported')
const selectedType = ref('all')
const selectedFolder = ref('')
const selectedTag = ref('')
const tagMenuOpen = ref(false)
const tagShareVisible = ref(false)
const sortMenuOpen = ref(false)
const packageNameQuery = ref('')
const isFolderPanelOpen = ref(false)
const expandedFolders = ref(new Set<string>())

interface FolderNode {
  label: string
  path: string
  count: number
  children: Map<string, FolderNode>
}

interface FlatFolderNode {
  label: string
  fullLabel: string
  path: string
  count: number
  depth: number
  hasChildren: boolean
  isExpanded: boolean
}

const typeFilters = computed(() => [
  { value: 'all', label: t('packages.filterAll') },
  { value: 'scene', label: t('resourceType.scene') },
  { value: 'appearance', label: t('packages.filterCharacter') },
  { value: 'clothing', label: t('resourceType.clothing') },
  { value: 'hair', label: t('resourceType.hair') },
  { value: 'morph', label: t('resourceType.morph') },
  { value: 'plugin', label: t('resourceType.plugin') },
  { value: 'texture', label: t('resourceType.texture') },
  { value: 'asset', label: t('resourceType.asset') },
  { value: 'sound', label: t('resourceType.sound') },
  { value: 'other', label: t('packages.filterOther') },
])


const availableTags = computed(() => {
  const tagSet = new Set<string>(allTags.value || [])
  for (const pkg of packages.value) {
    for (const tag of pkg.tags || []) {
      if (tag) tagSet.add(tag)
    }
  }
  return [...tagSet].sort((a, b) => a.localeCompare(b))
})

const tagCounts = computed(() => {
  const counts = new Map<string, number>()
  for (const pkg of packages.value) {
    for (const tag of pkg.tags || []) {
      counts.set(tag, (counts.get(tag) || 0) + 1)
    }
  }
  return counts
})

const filteredPackages = computed(() => {
  let list = packages.value
  if (selectedFolder.value) {
    list = list.filter(p => isPackageInSelectedFolder(p))
  }
  if (selectedType.value !== 'all') {
    list = list.filter(p => p.resource_types.includes(selectedType.value))
  }
  if (selectedTag.value) {
    list = list.filter(p => (p.tags || []).includes(selectedTag.value))

  }
  const nameQuery = packageNameQuery.value.toLowerCase().trim()
  if (nameQuery) {
    list = list.filter(p =>
      p.name.toLowerCase().includes(nameQuery) ||
      p.id.toLowerCase().includes(nameQuery) ||
      `${p.id.toLowerCase()}.var`.includes(nameQuery) ||
      p.creator.toLowerCase().includes(nameQuery) ||
      (p.tags || []).some(tag => tag.toLowerCase().includes(nameQuery))
    )
  }
  const query = searchQuery.value.toLowerCase().trim()
  if (query) {
    list = list.filter(p =>
      p.creator.toLowerCase().includes(query) ||
      p.name.toLowerCase().includes(query) ||
      p.id.toLowerCase().includes(query) ||
      `${p.id.toLowerCase()}.var`.includes(query) ||
      (p.tags || []).some(tag => tag.toLowerCase().includes(query))
    )
  }
  return list
})

const addonPackagesPath = computed(() => (
  vamRootPath.value ? normalizeSlashes(`${vamRootPath.value}/AddonPackages`) : ''
))

const libraryPackagesPath = computed(() => (
  vamRootPath.value ? normalizeSlashes(`${vamRootPath.value}/VAMBoxLibrary/AddonPackages`) : ''
))

const packageRootPaths = computed(() => (
  [addonPackagesPath.value, libraryPackagesPath.value].filter(Boolean)
))

const flatFolderNodes = computed(() => {
  const root: FolderNode = {
    label: t('packages.addonPackages'),
    path: '',
    count: packages.value.length,
    children: new Map(),
  }

  for (const folderPath of folderPaths.value) {
    ensureFolderPath(root, folderPath)
  }

  for (const pkg of packages.value) {
    const dir = packageRelativeDir(pkg)
    if (!dir) continue

    const nodes = ensureFolderPath(root, dir)
    for (const node of nodes) node.count += 1
  }

  const nodes: FlatFolderNode[] = []
  flattenFolder(root, 0, nodes)
  return nodes
})

const sortedPackages = computed(() => {
  const sorted = [...filteredPackages.value]
  switch (sortBy.value) {
    case 'size':
      sorted.sort((a, b) => b.size_bytes - a.size_bytes || comparePackageName(a, b))
      break
    case 'creator':
      sorted.sort(comparePackageName)
      break
    case 'created':
      sorted.sort((a, b) => timeValue(b.created_time) - timeValue(a.created_time) || comparePackageName(a, b))
      break
    case 'imported':
      sorted.sort((a, b) => timeValue(b.scan_time) - timeValue(a.scan_time) || comparePackageName(a, b))
      break
    case 'name':
    default:
      sorted.sort(comparePackageName)
      break
  }
  return sorted
})

onMounted(async () => {
  await localLibraryStore.ensureLoaded()
})

watch(vamRootPath, async () => {
  await localLibraryStore.refreshAll('loading')
})

async function handleScan() {
  if (!vamRootPath.value || isScanning.value) return
  try {
    await appStore.startScan(vamRootPath.value)
  } catch {
    // Handle silently
  }
}

function goToSettings() {
  router.push('/settings')
}

function selectType(type: string) {
  selectedType.value = type

}

function toggleFolder(path: string) {
  const next = new Set(expandedFolders.value)
  if (next.has(path)) {
    next.delete(path)
  } else {
    next.add(path)
  }
  expandedFolders.value = next
}

function normalizeSlashes(path: string): string {
  return path.replace(/\\/g, '/').replace(/\/+$/, '')
}

function comparePath(path: string): string {
  return normalizeSlashes(path).toLowerCase()
}

function packageRelativeDir(pkg: PackageDisplayItem): string {
  if (packageRootPaths.value.length === 0) return ''
  const filePath = normalizeSlashes(pkg.file_path)
  const comparableFilePath = comparePath(filePath)

  for (const rootPath of packageRootPaths.value) {
    const comparableRootPath = comparePath(rootPath)
    if (comparableFilePath === comparableRootPath || comparableFilePath.startsWith(`${comparableRootPath}/`)) {
      const relativeFile = filePath.slice(rootPath.length).replace(/^\/+/, '')
      const lastSlash = relativeFile.lastIndexOf('/')
      return lastSlash >= 0 ? relativeFile.slice(0, lastSlash) : ''
    }
  }

  return ''
}

// Check if package is inside selected folder or its subfolders
function isPackageInSelectedFolder(pkg: PackageDisplayItem): boolean {
  const dir = packageRelativeDir(pkg)
  return dir === selectedFolder.value || dir.startsWith(`${selectedFolder.value}/`)
}

function flattenFolder(node: FolderNode, depth: number, output: FlatFolderNode[]) {
  const isExpanded = expandedFolders.value.has(node.path)
  const hasChildren = node.children.size > 0

  output.push({
    label: node.label,
    fullLabel: node.path || node.label,
    path: node.path,
    count: node.count,
    depth,
    hasChildren,
    isExpanded,
  })

  if (!isExpanded) return

  const children = [...node.children.values()].sort((a, b) => a.label.localeCompare(b.label))
  for (const child of children) {
    flattenFolder(child, depth + 1, output)
  }
}

function ensureFolderPath(root: FolderNode, folderPath: string): FolderNode[] {
  let current = root
  let currentPath = ''
  const nodes: FolderNode[] = []

  for (const segment of folderPath.split('/').filter(Boolean)) {
    currentPath = currentPath ? `${currentPath}/${segment}` : segment
    if (!current.children.has(segment)) {
      current.children.set(segment, {
        label: segment,
        path: currentPath,
        count: 0,
        children: new Map(),
      })
    }
    current = current.children.get(segment)!
    nodes.push(current)
  }

  return nodes
}


async function handlePackageDeleted() {
  await localLibraryStore.refreshAll('refreshing')
}

function timeValue(value?: string): number {
  const time = value ? new Date(value).getTime() : 0
  return Number.isFinite(time) ? time : 0
}

function comparePackageName(a: PackageDisplayItem, b: PackageDisplayItem): number {
  return a.creator.localeCompare(b.creator)
    || a.name.localeCompare(b.name)
    || b.version - a.version
}

const searchInput = ref<InstanceType<typeof SearchInput> | null>(null)
const folderAnchor = ref<HTMLElement | null>(null)
const tagAnchor = ref<HTMLElement | null>(null)
const sortAnchor = ref<HTMLElement | null>(null)
const issuesOnly = ref(false)
const missingDepsOnly = ref(false)
const favoritesOnly = ref(false)
const disabledOnly = ref(false)
const sizeRange = ref<'all' | 'under10' | '10to100' | '100to500' | 'over500'>('all')
const currentPage = ref(1)
const pageSize = ref(100)

interface PackagePageResult {
  items: PackageDisplayItem[]
  total: number
  page: number
  pageSize: number
  totalLibraryCount: number
  totalSizeBytes: number
  disabledCount: number
  typeCounts: Record<string, number>
  tagCounts: Record<string, number>
  usedFts: boolean
}

const serverPage = ref<PackagePageResult | null>(null)
let pageQuerySeq = 0
let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null

const favorites = useFavoritesStore()
const favoritePackageCount = computed(() => packages.value.filter(pkg => favorites.countFor(pkg.id) > 0).length)
const disabledPackageCount = computed(() => serverPage.value?.disabledCount ?? packages.value.filter(pkg => pkg.enabled === false).length)
const missingCounts = computed(() => { const result: Record<string, number> = {}; for (const item of localLibraryStore.missingDependencies) result[item.package_id] = (result[item.package_id] || 0) + 1; return result })
const missingDepPackageCount = computed(() => Object.keys(missingCounts.value).length)
const problemIds = computed(() => new Set([...Object.keys(missingCounts.value), ...localLibraryStore.corruptedPackages.map(item => item.package_id)]))

function sizeRangeBounds(): { minSizeBytes: number | null; maxSizeBytes: number | null } {
  const mb = 1024 * 1024
  switch (sizeRange.value) {
    case 'under10':
      return { minSizeBytes: null, maxSizeBytes: 10 * mb - 1 }
    case '10to100':
      return { minSizeBytes: 10 * mb, maxSizeBytes: 100 * mb - 1 }
    case '100to500':
      return { minSizeBytes: 100 * mb, maxSizeBytes: 500 * mb - 1 }
    case 'over500':
      return { minSizeBytes: 500 * mb, maxSizeBytes: null }
    default:
      return { minSizeBytes: null, maxSizeBytes: null }
  }
}

async function fetchServerPage() {
  const seq = ++pageQuerySeq
  const combinedSearch = [packageNameQuery.value.trim(), searchQuery.value.trim()].filter(Boolean).join(' ')
  const { minSizeBytes, maxSizeBytes } = sizeRangeBounds()
  const packageIdsFilter = favoritesOnly.value
    ? packages.value.filter(pkg => favorites.countFor(pkg.id) > 0).map(pkg => pkg.id)
    : null
  try {
    const result = await invoke<PackagePageResult>('query_packages_page', {
      query: {
        search: combinedSearch || null,
        resourceType: selectedType.value,
        folderPrefix: selectedFolder.value || null,
        vamRoot: vamRootPath.value || null,
        tag: selectedTag.value || null,
        enabled: disabledOnly.value ? false : null,
        minSizeBytes,
        maxSizeBytes,
        missingDepsOnly: missingDepsOnly.value,
        issuesOnly: issuesOnly.value,
        packageIdsFilter,
        sortBy: sortBy.value,
        page: currentPage.value,
        pageSize: pageSize.value,
      },
    })
    if (seq === pageQuerySeq) {
      serverPage.value = result
    }
  } catch {
    if (seq === pageQuerySeq) {
      serverPage.value = null
    }
  }
}

function scheduleServerPage(debounced = false) {
  if (searchDebounceTimer) {
    clearTimeout(searchDebounceTimer)
    searchDebounceTimer = null
  }
  if (debounced) {
    searchDebounceTimer = setTimeout(() => {
      searchDebounceTimer = null
      void fetchServerPage()
    }, 180)
  } else {
    void fetchServerPage()
  }
}

watch(
  [selectedType, selectedFolder, selectedTag, sortBy, issuesOnly, missingDepsOnly, favoritesOnly, disabledOnly, sizeRange],
  () => {
    currentPage.value = 1
    scheduleServerPage(false)
  },
)
watch([packageNameQuery, searchQuery], () => {
  currentPage.value = 1
  scheduleServerPage(true)
})
watch([packages, vamRootPath], () => {
  scheduleServerPage(false)
})

function handlePageChange(nextPage: number) {
  currentPage.value = nextPage
  scheduleServerPage(false)
}

function handlePageSizeChange(nextSize: number) {
  pageSize.value = nextSize
  currentPage.value = 1
  scheduleServerPage(false)
}

const localDisplayPackages = computed(() => {
  const { minSizeBytes, maxSizeBytes } = sizeRangeBounds()
  return sortedPackages.value.filter(item =>
    (!issuesOnly.value || problemIds.value.has(item.id))
    && (!missingDepsOnly.value || Boolean(missingCounts.value[item.id]))
    && (!favoritesOnly.value || favorites.countFor(item.id) > 0)
    && (!disabledOnly.value || item.enabled === false)
    && (minSizeBytes === null || item.size_bytes >= minSizeBytes)
    && (maxSizeBytes === null || item.size_bytes <= maxSizeBytes))
})

const displayPackages = computed(() => serverPage.value ? serverPage.value.items : localDisplayPackages.value)
const displayTotalCount = computed(() => serverPage.value ? serverPage.value.total : localDisplayPackages.value.length)
const libraryTotalCount = computed(() => serverPage.value?.totalLibraryCount ?? packages.value.length)
const libraryTotalSizeBytes = computed(() => serverPage.value?.totalSizeBytes ?? packages.value.reduce((sum, item) => sum + item.size_bytes, 0))

const emptyTitle = computed(() => t(favoritesOnly.value && !favoritePackageCount.value ? 'ui.noFavoritePackages' : libraryTotalCount.value ? 'ui.noMatchingPackages' : 'packages.noPackages'))
const emptyDescription = computed(() => t(favoritesOnly.value && !favoritePackageCount.value ? 'ui.noFavoritePackagesHelp' : libraryTotalCount.value ? 'ui.noMatchingPackagesHelp' : 'packages.noPackagesDesc'))
function clearFilters() { favoritesOnly.value = false; issuesOnly.value = false; missingDepsOnly.value = false; disabledOnly.value = false; sizeRange.value = 'all'; selectedType.value = 'all'; selectedFolder.value = ''; selectedTag.value = ''; packageNameQuery.value = ''; appStore.searchQuery = ''; currentPage.value = 1 }
const latestScanTime = computed(() => packages.value.reduce((latest, item) => Math.max(latest, Date.parse(item.scan_time) || 0), 0))
const packageSubtitle = computed(() => [t('ui.total', { count: libraryTotalCount.value }), formatSize(libraryTotalSizeBytes.value), latestScanTime.value ? t('ui.synced', { minutes: Math.max(0, Math.floor((Date.now() - latestScanTime.value) / 60000)) }) : t('ui.notSynced')])
const viewOptions = computed(() => [{ value: 'large-card', label: t('packages.cardView'), icon: 'grid' as const }, { value: 'list', label: t('packages.listView'), icon: 'list' as const }])
const sortItems = computed<MenuItem[]>(() => [['name', 'packages.sortByName'], ['size', 'packages.sortBySize'], ['creator', 'packages.sortByCreator'], ['created', 'packages.sortByCreatedTime'], ['imported', 'packages.sortByImportTime']].map(([value, label]) => ({ value, label: t(label), checked: sortBy.value === value })))
const tagItems = computed<MenuItem[]>(() => [
  { value: '', label: `${t('packages.tagFilterAll')} (${libraryTotalCount.value})`, checked: selectedTag.value === '' },
  ...availableTags.value.map(tag => ({
    value: tag,
    label: `${tag} (${serverPage.value?.tagCounts?.[tag] ?? tagCounts.value.get(tag) ?? 0})`,
    checked: selectedTag.value === tag,
  })),
])
function typeCount(type: string) {
  if (serverPage.value?.typeCounts && type in serverPage.value.typeCounts) {
    return serverPage.value.typeCounts[type]
  }
  return type === 'all' ? packages.value.length : packages.value.filter(pkg => pkg.resource_types.includes(type)).length
}
function openFolders(event: MouseEvent) { folderAnchor.value = event.currentTarget as HTMLElement; isFolderPanelOpen.value = !isFolderPanelOpen.value }
function openTags(event: MouseEvent) { tagAnchor.value = event.currentTarget as HTMLElement; tagMenuOpen.value = !tagMenuOpen.value }
function openSort(event: MouseEvent) { sortAnchor.value = event.currentTarget as HTMLElement; sortMenuOpen.value = !sortMenuOpen.value }
function handleTagsChanged(packageId: string, tags: string[]) {
  localLibraryStore.updatePackageTags(packageId, tags)
  if (selectedTag.value && !availableTags.value.includes(selectedTag.value)) {
    selectedTag.value = ''
  }
}
function setView(value: string) { if (value === 'large-card' || value === 'small-card' || value === 'list') viewMode.value = value }
function focusSearch(event: KeyboardEvent) { if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') { event.preventDefault(); searchInput.value?.focus() } }
onMounted(() => {
  window.addEventListener('keydown', focusSearch)
  void fetchServerPage()
})
onActivated(() => window.addEventListener('keydown', focusSearch))
onDeactivated(() => window.removeEventListener('keydown', focusSearch))
onUnmounted(() => {
  window.removeEventListener('keydown', focusSearch)
  if (searchDebounceTimer) {
    clearTimeout(searchDebounceTimer)
    searchDebounceTimer = null
  }
})
</script>
<template>
  <div class="packages-view">
    <PageHeader :title="t('sidebar.packages')" :subtitle="packageSubtitle">
      <template #actions>
        <SearchInput
          shortcut="Ctrl K"
          ref="searchInput"
          v-model="packageNameQuery"
          class="package-name-search"
          :placeholder="t('packages.searchNamePlaceholder')"
        />
        <UiButton icon="sort" :aria-expanded="sortMenuOpen" aria-haspopup="menu" @click="openSort">
          {{ t('ui.sort') }}
        </UiButton>
        <UiSegmented
          :model-value="viewMode"
          :options="viewOptions"
          :label="t('ui.view')"
          icon-only
          @update:model-value="setView"
        />
        <UiButton
          v-magnetic="{ strength: 3 }"
          variant="primary"
          icon="refresh"
          :disabled="isScanning || !vamRootPath"
          :loading="isScanning"
          :loading-text="t('toolbar.scanning')"
          @click="handleScan"
        >
          {{ t('packages.scan') }}
        </UiButton>
      </template>
      <template #filters>
        <div class="type-filters">
          <UiChip
            v-for="filter in typeFilters"
            :key="filter.value"
            :selected="selectedType === filter.value"
            :count="typeCount(filter.value)"
            :color="filter.value === 'all' ? undefined : resourceColor(filter.value)"
            @click="selectType(filter.value)"
          >
            {{ filter.label }}
          </UiChip>
        </div>
        <div class="extra-filters">
          <UiButton
            size="sm"
            variant="ghost"
            icon="folder"
            :aria-expanded="isFolderPanelOpen"
            aria-haspopup="menu"
            @click="openFolders"
          >
            {{ t('ui.directory') }}: {{ selectedFolder || t('ui.all') }}
            <Icon name="chevron-down" :size="14" />
          </UiButton>
          <UiButton
            size="sm"
            :variant="selectedTag ? 'secondary' : 'ghost'"
            icon="tag"
            class="tag-filter-trigger"
            :aria-label="t('packages.tagFilterLabel')"
            :aria-expanded="tagMenuOpen"
            aria-haspopup="menu"
            @click="openTags"
          >
            {{ t('packages.tags') }}: {{ selectedTag || t('packages.tagFilterAll') }}
            <Icon name="chevron-down" :size="14" />
          </UiButton>
          <UiButton
            v-if="selectedTag"
            size="sm"
            variant="secondary"
            icon="share"
            class="tag-share-trigger"
            @click="tagShareVisible = true"
          >
            {{ t('share.shareByTag') }}
          </UiButton>
          <UiChip :selected="issuesOnly" :count="problemIds.size" @click="issuesOnly = !issuesOnly">
            {{ t('ui.issues') }}
          </UiChip>
          <UiChip :selected="missingDepsOnly" :count="missingDepPackageCount" class="missing-deps-filter-chip" @click="missingDepsOnly = !missingDepsOnly">
            {{ t('packages.missingDepsOnly') }}
          </UiChip>
          <UiChip :selected="favoritesOnly" :count="favoritePackageCount" :title="favorites.error ? t('ui.loadFailed', { error: favorites.error }) : undefined" @click="favoritesOnly = !favoritesOnly">
            {{ t('ui.favorite') }}
          </UiChip>
          <UiChip :selected="disabledOnly" :count="disabledPackageCount" class="disabled-filter-chip" @click="disabledOnly = !disabledOnly">
            {{ t('profiles.filterDisabled') }}
          </UiChip>
          <UiSelect
            v-model="sizeRange"
            size="sm"
            class="size-range-select"
            :aria-label="t('packages.sizeFilterLabel')"
            :options="[
              { value: 'all', label: t('packages.sizeFilterAll') },
              { value: 'under10', label: t('packages.sizeFilterUnder10') },
              { value: '10to100', label: t('packages.sizeFilter10To100') },
              { value: '100to500', label: t('packages.sizeFilter100To500') },
              { value: 'over500', label: t('packages.sizeFilterOver500') },
            ]"
          />
        </div>
      </template>
    </PageHeader>
    <div class="packages-content">
      <ResourceDisplay preview-list
        :packages="displayPackages"
        :view-mode="viewMode"
        :missing-counts="missingCounts"
        :available-tags="availableTags"
        :server-paged="Boolean(serverPage)"
        :total-count="displayTotalCount"
        :page="currentPage"
        :page-size="pageSize"
        :result-count-label="t('packages.packagesCount', { count: displayTotalCount })"
        :empty-title="emptyTitle"
        :empty-description="emptyDescription"
        hide-controls
        show-quick-delete
        @update:view-mode="viewMode = $event"
        @update:page="handlePageChange"
        @update:page-size="handlePageSizeChange"
        @package-deleted="handlePackageDeleted"
        @tags-change="handleTagsChanged"
        @enabled-change="handlePackageDeleted"
      >
        <template #empty-action>
          <UiButton v-if="packages.length" variant="secondary" @click="clearFilters">{{ t('ui.clearFilters') }}</UiButton>
          <UiButton v-else variant="primary" size="lg" @click="goToSettings">
            {{ t('packages.selectDirectory') }}
          </UiButton>
        </template>
      </ResourceDisplay>
    </div>
    <UiMenu
      v-model:open="sortMenuOpen"
      :anchor="sortAnchor"
      :items="sortItems"
      :label="t('ui.sort')"
      @select="sortBy = $event.value"
    />
    <UiMenu
      v-model:open="tagMenuOpen"
      :anchor="tagAnchor"
      :items="tagItems"
      :label="t('packages.tagFilterLabel')"
      @select="selectedTag = $event.value"
    />
    <UiMenu
      v-model:open="isFolderPanelOpen"
      :anchor="folderAnchor"
      :items="[]"
      :label="t('ui.folders')"
    >
      <div class="folder-tree">
        <div
          v-for="folder in flatFolderNodes"
          :key="folder.path || '__root__'"
          class="folder-tree-row"
          :class="{ active: selectedFolder === folder.path }"
          :style="{ paddingLeft: (folder.depth * 14) + 'px' }"
        >
          <UiButton
            v-if="folder.hasChildren"
            variant="ghost"
            size="sm"
            :icon="folder.isExpanded ? 'chevron-down' : 'chevron-right'"
            icon-only
            :aria-label="folder.isExpanded ? t('packages.collapseFolder') : t('packages.expandFolder')"
            @click="toggleFolder(folder.path)"
          />
          <button
            type="button"
            role="menuitemradio"
            :aria-checked="selectedFolder === folder.path"
            class="folder-tree-item"
            @click="selectedFolder = folder.path; isFolderPanelOpen = false"
          >
            <Icon name="folder" :size="16" />
            <span>{{ folder.label }}</span>
            <small>{{ folder.count }}</small>
          </button>
        </div>
      </div>
    </UiMenu>
    <ShareModal
      :visible="tagShareVisible"
      :tags="selectedTag ? [selectedTag] : []"
      @close="tagShareVisible = false"
    />
  </div>
</template>
<style scoped>
.packages-view {
  position: relative;
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  overflow: hidden;
  --resource-scroll-top: var(--space-page-y);
}
.packages-content {
  flex: 1;
  min-height: 0;
  padding: 0 var(--space-page-x);
}
.package-name-search {
  width: 280px;
  max-width: 100%;
}
.type-filters {
  display: flex;
  align-items: center;
  flex-wrap: nowrap;
  overflow-x: auto;
  scrollbar-width: none;
  gap: var(--space-2);
  max-width: 100%;
  padding: 2px 0;
}
.type-filters::-webkit-scrollbar {
  display: none;
}
.extra-filters {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-2);
}
.size-range-select {
  min-width: 128px;
}
.size-range-select :deep(.ui-select-trigger) {
  border-radius: var(--radius-full);
  font-size: var(--text-sm);
}
.folder-tree {
  min-width: 260px;
  max-width: calc(100vw - 32px);
  padding: var(--space-1);
}
.folder-tree-row {
  display: flex;
  align-items: center;
  border-radius: var(--radius-control);
}
.folder-tree-row.active {
  background: var(--obsidian-selected);
}
.folder-tree-item {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex: 1;
  min-width: 0;
  min-height: 36px;
  padding: var(--space-1) var(--space-2);
  border-radius: var(--radius-sm);
  text-align: left;
  font-size: var(--text-base);
}
.folder-tree-item span {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.folder-tree-item small {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}
@media (max-width: 800px) {
  .packages-content {
    padding: 0 var(--space-4);
  }
}
</style>
