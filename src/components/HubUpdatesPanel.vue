<template>
  <section class="hub-updates-panel">
    <div class="updates-toolbar">
      <div class="updates-toolbar-row">
        <UiInput
          v-model="filterQuery"
          class="updates-search"
          search
          size="md"
          :placeholder="t('online.updates.searchPlaceholder')"
          :aria-label="t('online.updates.searchPlaceholder')"
        />
        <UiSelect
          v-model="selectedType"
          class="updates-select"
          :options="typeSelectOptions"
          :aria-label="t('online.updates.allTypes')"
        />
        <UiSelect
          v-model="selectedCreator"
          class="updates-select"
          :options="creatorSelectOptions"
          :aria-label="t('online.updates.allCreators')"
        />
        <div class="updates-toolbar-actions">
          <UiButton
            v-if="checking"
            variant="secondary"
            @click="cancelCheck"
          >
            {{ t('online.updates.cancel') }}
          </UiButton>
          <UiButton
            v-else
            variant="primary"
            icon="refresh"
            :disabled="!appStore.vamRootPath"
            @click="startCheck"
          >
            {{ hasChecked ? t('online.updates.recheck') : t('online.updates.check') }}
          </UiButton>
          <UiButton
            v-if="queueableFilteredUpdates.length"
            variant="secondary"
            icon="download"
            :disabled="queueing || checking"
            :loading="queueing"
            @click="queueAllFiltered"
          >
            {{ t('online.updates.queueAll', { count: queueableFilteredUpdates.length }) }}
          </UiButton>
        </div>
      </div>

      <div class="updates-options-row">
        <UiCheckbox v-model="trashOldVersions">
          {{ t('online.updates.trashOldVersions') }}
        </UiCheckbox>
        <UiChip
          :selected="includeIgnored"
          :count="ignores.length"
          @click="toggleIncludeIgnored"
        >
          {{ t('online.updates.showIgnored') }}
        </UiChip>
      </div>
    </div>

    <div v-if="checking" class="updates-progress-card" role="status">
      <div class="updates-progress-head">
        <span>{{ t('online.updates.checking', { checked: progress.checked, total: progress.total, found: progress.found }) }}</span>
        <span v-if="progress.current" class="updates-progress-current">{{ progress.current }}</span>
      </div>
      <UiProgress
        :value="progress.checked"
        :max="Math.max(progress.total, 1)"
        :indeterminate="progress.total === 0"
        :label="t('online.updates.check')"
      />
    </div>

    <div v-else-if="checkResult" class="updates-summary-bar" role="status">
      <span>{{ summaryText }}</span>
      <span v-if="checkResult.cancelled" class="updates-cancelled-tag">
        {{ t('online.updates.cancelledNote', { checked: checkResult.checkedCount, total: checkResult.totalCandidates }) }}
      </span>
    </div>

    <div v-if="filteredUpdates.length" class="updates-list">
      <article v-for="item in filteredUpdates" :key="item.packageKey" class="update-row">
        <div class="update-info">
          <div class="update-title-row">
            <strong class="update-name">{{ item.name }}</strong>
            <span class="update-creator">{{ item.creator }}</span>
            <span v-if="item.resourceTypes[0]" class="update-type-badge">
              {{ t(`resourceType.${item.resourceTypes[0]}`) }}
            </span>
            <span v-if="item.ignoredMode === 'package'" class="update-badge is-neutral">
              {{ t('online.updates.ignoredPackageBadge') }}
            </span>
            <span v-else-if="item.ignoredMode === 'version'" class="update-badge is-neutral">
              {{ t('online.updates.ignoredVersionBadge', { version: item.latestVersion }) }}
            </span>
          </div>

          <div class="update-meta-row">
            <span class="update-versions">v{{ item.installedVersion }} → v{{ item.latestVersion }}</span>
            <span class="update-size">{{ formatSize(item.latestSizeBytes) }}</span>
            <span class="update-delta" :class="deltaTone(item.sizeDeltaBytes)">
              {{ formatSizeDelta(item.sizeDeltaBytes) }}
            </span>
          </div>

          <p v-if="item.pinnedBy.length" class="update-pinned-note">
            <Icon name="warning" :size="14" />
            <span>{{ t('online.updates.pinnedWarning', { names: item.pinnedBy.slice(0, 3).join('、') }) }}</span>
          </p>
        </div>

        <div class="update-actions">
          <UiButton
            v-if="item.ignoredMode"
            size="sm"
            variant="ghost"
            :disabled="mutatingIgnore === item.packageKey"
            @click="restoreIgnore(item.packageKey)"
          >
            {{ t('online.updates.unignore') }}
          </UiButton>
          <template v-else>
            <UiButton
              size="sm"
              variant="ghost"
              :disabled="mutatingIgnore === item.packageKey"
              @click="ignoreVersion(item)"
            >
              {{ t('online.updates.ignoreVersion', { version: item.latestVersion }) }}
            </UiButton>
            <UiButton
              size="sm"
              variant="ghost"
              :disabled="mutatingIgnore === item.packageKey"
              @click="ignorePackage(item)"
            >
              {{ t('online.updates.ignorePackage') }}
            </UiButton>
          </template>
          <UiButton
            size="sm"
            variant="primary"
            icon="download"
            :disabled="queueing"
            @click="queueSingle(item)"
          >
            {{ t('online.updates.queueOne') }}
          </UiButton>
        </div>
      </article>
    </div>

    <EmptyState
      v-else-if="!checking"
      :title="emptyStateTitle"
      :description="emptyStateDesc"
      hide-action
    >
      <template v-if="!hasChecked && appStore.vamRootPath" #action>
        <UiButton variant="primary" icon="refresh" @click="startCheck">
          {{ t('online.updates.check') }}
        </UiButton>
      </template>
    </EmptyState>

    <details v-if="ignores.length" class="updates-ignores-box">
      <summary>{{ t('online.updates.ignoresTitle', { count: ignores.length }) }}</summary>
      <ul class="ignores-list">
        <li v-for="entry in ignores" :key="`${entry.packageKey}:${entry.ignoredVersion}`" class="ignore-row">
          <span class="ignore-key">{{ entry.packageKey }}</span>
          <span class="ignore-scope">
            {{
              entry.ignoredVersion === 0
                ? t('online.updates.ignoreAllVersionsLabel')
                : t('online.updates.ignoreSingleVersionLabel', { version: entry.ignoredVersion })
            }}
          </span>
          <UiButton
            size="sm"
            variant="ghost"
            :disabled="mutatingIgnore === entry.packageKey"
            @click="restoreIgnore(entry.packageKey, entry.ignoredVersion)"
          >
            {{ t('online.updates.unignore') }}
          </UiButton>
        </li>
      </ul>
    </details>
  </section>
</template>

<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import UiButton from '@/components/ui/UiButton.vue'
import UiInput from '@/components/ui/UiInput.vue'
import UiSelect from '@/components/ui/UiSelect.vue'
import UiCheckbox from '@/components/ui/UiCheckbox.vue'
import UiChip from '@/components/ui/UiChip.vue'
import UiProgress from '@/components/ui/UiProgress.vue'
import Icon from '@/components/ui/Icon.vue'
import EmptyState from '@/components/common/EmptyState.vue'
import { formatSize } from '@/utils/bytes'
import { useAppStore } from '@/stores/app'
import { useDownloadStore } from '@/stores/download'
import { useNotification } from '@/composables/useNotification'

export interface HubPackageUpdateItem {
  packageKey: string
  creator: string
  name: string
  resourceTypes: string[]
  installedVersion: number
  installedPackageId: string
  installedSizeBytes: number
  latestVersion: number
  latestFilename: string
  latestSizeBytes: number
  sizeDeltaBytes: number
  downloadUrl: string
  resourceId?: string | null
  title?: string | null
  ignoredMode?: 'package' | 'version' | null
  pinnedBy: string[]
}

export interface HubUpdateCheckResult {
  updates: HubPackageUpdateItem[]
  checkedCount: number
  totalCandidates: number
  notFoundCount: number
  errorCount: number
  ignoredCount: number
  cancelled: boolean
}

export interface HubUpdateIgnoreEntry {
  packageKey: string
  ignoredVersion: number
  createdAt: string
}

interface HubUpdateProgressPayload {
  checked: number
  total: number
  found: number
  current: string
  cancelled: boolean
}

const { t } = useI18n()
const appStore = useAppStore()
const downloadStore = useDownloadStore()
const notify = useNotification()

const checking = ref(false)
const queueing = ref(false)
const hasChecked = ref(false)
const includeIgnored = ref(false)
const trashOldVersions = ref(false)
const filterQuery = ref('')
const selectedType = ref('all')
const selectedCreator = ref('')
const mutatingIgnore = ref('')
const checkResult = ref<HubUpdateCheckResult | null>(null)
const ignores = ref<HubUpdateIgnoreEntry[]>([])
const progress = ref<HubUpdateProgressPayload>({
  checked: 0,
  total: 0,
  found: 0,
  current: '',
  cancelled: false,
})

const resourceTypeOptions = [
  'scene',
  'appearance',
  'clothing',
  'hair',
  'morph',
  'plugin',
  'texture',
  'asset',
  'sound',
  'other',
]

let unlistenProgress: UnlistenFn | null = null

const creatorOptions = computed(() => {
  const creators = new Set<string>()
  for (const item of checkResult.value?.updates || []) {
    if (item.creator) creators.add(item.creator)
  }
  return [...creators].sort((a, b) => a.localeCompare(b))
})

const typeSelectOptions = computed(() => [
  { value: 'all', label: t('online.updates.allTypes') },
  ...resourceTypeOptions.map(type => ({
    value: type,
    label: t(type === 'other' ? 'packages.filterOther' : `resourceType.${type}`),
  })),
])

const creatorSelectOptions = computed(() => [
  { value: '', label: t('online.updates.allCreators') },
  ...creatorOptions.value.map(creator => ({
    value: creator,
    label: creator,
  })),
])

const filteredUpdates = computed(() => {
  const list = checkResult.value?.updates || []
  const needle = filterQuery.value.trim().toLowerCase()
  return list.filter(item => {
    if (!includeIgnored.value && item.ignoredMode) return false
    if (selectedType.value !== 'all' && !item.resourceTypes.includes(selectedType.value)) return false
    if (selectedCreator.value && item.creator !== selectedCreator.value) return false
    if (needle && !item.name.toLowerCase().includes(needle) && !item.creator.toLowerCase().includes(needle) && !item.packageKey.includes(needle)) {
      return false
    }
    return true
  })
})

const queueableFilteredUpdates = computed(() =>
  filteredUpdates.value.filter(item => !item.ignoredMode),
)

const summaryText = computed(() => {
  if (!checkResult.value) return ''
  let text = t('online.updates.summary', {
    checked: checkResult.value.checkedCount,
    total: checkResult.value.totalCandidates,
    found: checkResult.value.updates.length,
    notFound: checkResult.value.notFoundCount,
  })
  if (checkResult.value.ignoredCount > 0) {
    text += t('online.updates.summaryIgnored', { ignored: checkResult.value.ignoredCount })
  }
  if (checkResult.value.errorCount > 0) {
    text += t('online.updates.summaryErrors', { errors: checkResult.value.errorCount })
  }
  return text
})

const emptyStateTitle = computed(() => {
  if (!hasChecked.value) return t('online.updates.emptyIdleTitle')
  if ((checkResult.value?.updates.length || 0) > 0) return t('online.updates.emptyFilteredTitle')
  return t('online.updates.emptyNoUpdatesTitle')
})

const emptyStateDesc = computed(() => {
  if (!hasChecked.value) return t('online.updates.emptyIdleDesc')
  if ((checkResult.value?.updates.length || 0) > 0) return t('online.updates.emptyFilteredDesc')
  return t('online.updates.emptyNoUpdatesDesc')
})

function formatSizeDelta(delta: number): string {
  if (delta === 0) return t('online.updates.sizeDeltaSame')
  const sign = delta > 0 ? '+' : '−'
  return `${sign}${formatSize(Math.abs(delta))}`
}

function deltaTone(delta: number): string {
  if (delta > 0) return 'is-larger'
  if (delta < 0) return 'is-smaller'
  return 'is-same'
}

async function loadIgnores() {
  try {
    ignores.value = await invoke<HubUpdateIgnoreEntry[]>('list_hub_update_ignores')
  } catch {
    ignores.value = []
  }
}

async function startCheck() {
  if (checking.value || !appStore.vamRootPath) return
  checking.value = true
  progress.value = { checked: 0, total: 0, found: 0, current: '', cancelled: false }
  try {
    const result = await invoke<HubUpdateCheckResult>('check_hub_updates', {
      includeIgnored: includeIgnored.value,
    })
    checkResult.value = result
    hasChecked.value = true
    await loadIgnores()
  } catch (err) {
    notify.error(t('online.updates.checkFailed', { error: String(err) }))
  } finally {
    checking.value = false
  }
}

async function cancelCheck() {
  try {
    await invoke('cancel_hub_update_check')
  } catch {
    // 忽略取消时的非致命错误
  }
}

function toggleIncludeIgnored() {
  includeIgnored.value = !includeIgnored.value
  if (hasChecked.value && !checking.value) {
    void startCheck()
  }
}

async function ignoreVersion(item: HubPackageUpdateItem) {
  mutatingIgnore.value = item.packageKey
  try {
    ignores.value = await invoke<HubUpdateIgnoreEntry[]>('set_hub_update_ignore', {
      packageKey: item.packageKey,
      ignoredVersion: item.latestVersion,
    })
    applyLocalIgnore(item.packageKey, 'version')
  } catch (err) {
    notify.error(t('online.updates.ignoreFailed', { error: String(err) }))
  } finally {
    mutatingIgnore.value = ''
  }
}

async function ignorePackage(item: HubPackageUpdateItem) {
  mutatingIgnore.value = item.packageKey
  try {
    ignores.value = await invoke<HubUpdateIgnoreEntry[]>('set_hub_update_ignore', {
      packageKey: item.packageKey,
      ignoredVersion: 0,
    })
    applyLocalIgnore(item.packageKey, 'package')
  } catch (err) {
    notify.error(t('online.updates.ignoreFailed', { error: String(err) }))
  } finally {
    mutatingIgnore.value = ''
  }
}

async function restoreIgnore(packageKey: string, ignoredVersion?: number) {
  mutatingIgnore.value = packageKey
  try {
    ignores.value = await invoke<HubUpdateIgnoreEntry[]>('remove_hub_update_ignore', {
      packageKey,
      ignoredVersion: ignoredVersion ?? null,
    })
    applyLocalIgnore(packageKey, null)
  } catch (err) {
    notify.error(t('online.updates.ignoreFailed', { error: String(err) }))
  } finally {
    mutatingIgnore.value = ''
  }
}

function applyLocalIgnore(packageKey: string, mode: 'package' | 'version' | null) {
  if (!checkResult.value) return
  checkResult.value = {
    ...checkResult.value,
    updates: checkResult.value.updates.map(entry =>
      entry.packageKey === packageKey ? { ...entry, ignoredMode: mode } : entry,
    ),
  }
}

function toDownloadPayload(item: HubPackageUpdateItem) {
  return {
    id: item.latestFilename.replace(/\.var$/i, ''),
    url: item.downloadUrl,
    filename: item.latestFilename,
    creator: item.creator,
    name: item.name,
    version: item.latestVersion,
    total_bytes: item.latestSizeBytes,
    trash_old_versions: trashOldVersions.value,
  }
}

async function queueSingle(item: HubPackageUpdateItem) {
  queueing.value = true
  try {
    await downloadStore.addItems([toDownloadPayload(item)])
    notify.success(t('online.updates.queuedOne', { name: item.latestFilename }))
  } catch (err) {
    notify.error(t('online.updates.queueFailed', { error: String(err) }))
  } finally {
    queueing.value = false
  }
}

async function queueAllFiltered() {
  const targets = queueableFilteredUpdates.value
  if (!targets.length || queueing.value) return
  queueing.value = true
  try {
    await downloadStore.addItems(targets.map(toDownloadPayload))
    notify.success(t('online.updates.queuedAll', { count: targets.length }))
  } catch (err) {
    notify.error(t('online.updates.queueFailed', { error: String(err) }))
  } finally {
    queueing.value = false
  }
}

watch(
  () => appStore.vamRootPath,
  () => {
    checkResult.value = null
    hasChecked.value = false
    selectedCreator.value = ''
    void loadIgnores()
  },
)

onMounted(async () => {
  void loadIgnores()
  try {
    unlistenProgress = await listen<HubUpdateProgressPayload>('hub-update-check-progress', event => {
      progress.value = event.payload
    })
  } catch {
    // 非 Tauri 测试环境忽略事件注册失败
  }
})

onUnmounted(() => {
  unlistenProgress?.()
  unlistenProgress = null
})
</script>

<style scoped>
.hub-updates-panel {
  display: flex;
  flex-direction: column;
  gap: var(--space-section);
  min-height: 0;
}

.updates-toolbar {
  display: flex;
  flex-direction: column;
  gap: var(--space-stack);
  padding: var(--space-panel);
  border-radius: var(--radius-lg);
  background: var(--bg-elevated);
}

.updates-toolbar-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-item);
}

.updates-search {
  width: 240px;
  max-width: 100%;
}

.updates-select {
  width: 160px;
}

.updates-toolbar-actions {
  display: flex;
  align-items: center;
  gap: var(--space-item);
  margin-left: auto;
  flex-wrap: wrap;
}

.updates-options-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--space-item);
}

.updates-progress-card,
.updates-summary-bar {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  padding: var(--space-4) var(--space-panel);
  border-radius: var(--radius-lg);
  background: var(--bg-elevated);
  color: var(--text-secondary);
  font-size: var(--text-sm);
}

.updates-progress-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-item);
  flex-wrap: wrap;
}

.updates-progress-current {
  color: var(--text-tertiary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
}

.updates-cancelled-tag {
  color: var(--color-warning);
  font-size: var(--text-xs);
}

.updates-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
}

.update-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-4);
  padding: var(--space-4) var(--space-panel);
  border-radius: var(--radius-card);
  background: var(--bg-elevated);
  flex-wrap: wrap;
}

.update-info {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  flex: 1;
  min-width: 0;
}

.update-title-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-item);
}

.update-name {
  font-size: var(--text-md);
  font-weight: var(--font-bold);
  color: var(--text-primary);
  overflow-wrap: anywhere;
}

.update-creator {
  font-size: var(--text-sm);
  color: var(--text-tertiary);
}

.update-type-badge,
.update-badge {
  display: inline-flex;
  align-items: center;
  min-height: 22px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  font-size: var(--text-xs);
  font-weight: var(--font-bold);
  background: var(--bg-control);
  color: var(--text-secondary);
}

.update-meta-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-stack);
  font-size: var(--text-sm);
  color: var(--text-secondary);
}

.update-versions {
  font-weight: var(--font-semibold);
  color: var(--accent-primary);
}

.update-size {
  color: var(--text-secondary);
}

.update-delta {
  font-size: var(--text-xs);
  font-weight: var(--font-semibold);
}

.update-delta.is-larger {
  color: var(--color-warning);
}

.update-delta.is-smaller {
  color: var(--color-success);
}

.update-delta.is-same {
  color: var(--text-tertiary);
}

.update-pinned-note {
  display: flex;
  align-items: center;
  gap: var(--space-1);
  margin: var(--space-1) 0 0;
  color: var(--color-warning);
  font-size: var(--text-xs);
}

.update-actions {
  display: flex;
  align-items: center;
  gap: var(--space-1);
  flex-wrap: wrap;
  flex-shrink: 0;
}

.updates-ignores-box {
  padding: var(--space-4) var(--space-panel);
  border-radius: var(--radius-lg);
  background: var(--bg-elevated);
  color: var(--text-secondary);
  font-size: var(--text-sm);
}

.ignores-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  margin: var(--space-stack) 0 0;
  padding: 0;
  list-style: none;
}

.ignore-row {
  display: flex;
  align-items: center;
  gap: var(--space-stack);
  padding-top: var(--space-item);
  border-top: 1px solid var(--border-subtle);
}

.ignore-key {
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-primary);
  flex: 1;
}

.ignore-scope {
  font-size: var(--text-xs);
  color: var(--text-tertiary);
}
</style>
