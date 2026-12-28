<template>
  <div class="profiles-view b2-page">
    <PageHeader :title="t('profiles.title')" :subtitle="t('profiles.subtitle')">
      <template #actions>
        <UiButton
          v-if="lastSnapshot"
          variant="secondary"
          icon="refresh"
          class="rollback-profile-btn"
          :disabled="busy || !vamRootPath"
          @click="handleRollback"
        >
          {{ t('profiles.rollbackAction') }}
        </UiButton>
        <UiButton
          variant="secondary"
          icon="check"
          class="enable-all-btn"
          :disabled="busy || !vamRootPath || disabledCount === 0"
          @click="handleEnableAll"
        >
          {{ t('profiles.enableAll') }}
        </UiButton>
        <UiButton
          variant="primary"
          icon="plus"
          class="new-profile-btn"
          :disabled="busy"
          @click="startNewProfile"
        >
          {{ t('profiles.newProfile') }}
        </UiButton>
      </template>
    </PageHeader>

    <div class="b2-page-body">
      <section v-if="lastSnapshot" class="rollback-banner" role="status">
        <div class="rollback-banner-text">
          <Icon name="info" :size="16" />
          <span>
            {{
              t('profiles.rollbackBanner', {
                name: lastSnapshot.profileName,
                enabled: lastSnapshot.enabledCount,
                disabled: lastSnapshot.disabledCount,
              })
            }}
          </span>
        </div>
        <UiButton size="sm" variant="secondary" :disabled="busy" @click="handleRollback">
          {{ t('profiles.rollbackAction') }}
        </UiButton>
      </section>

      <EmptyState
        v-if="!vamRootPath"
        icon="M12 2 3 7v10l9 5 9-5V7L12 2Z"
        :title="t('profiles.title')"
        :description="t('profiles.noGameRoot')"
      />

      <div v-else class="profiles-layout">
        <!-- 左侧：已保存方案列表 -->
        <section class="profiles-sidebar">
          <div class="section-head">
            <h2 class="section-title">{{ t('profiles.listTitle') }}</h2>
            <span class="count-pill">{{ profiles.length }}</span>
          </div>

          <div v-if="loadingProfiles" class="state-box" role="status">
            <span class="spinner-ring sm" aria-hidden="true" />
            <span>{{ t('common.loading') }}</span>
          </div>

          <EmptyState
            v-else-if="profiles.length === 0"
            icon="M4 7h16M4 12h16M4 17h10"
            :title="t('profiles.listEmpty')"
            :description="t('profiles.listEmptyDesc')"
            hide-action
          />

          <ul v-else class="profile-list">
            <li
              v-for="profile in profiles"
              :key="profile.id"
              class="profile-item"
              :class="{ active: editingId === profile.id }"
            >
              <button
                type="button"
                class="profile-item-btn"
                @click="selectProfile(profile)"
              >
                <strong class="profile-item-name">{{ profile.name }}</strong>
                <span class="profile-item-meta">
                  {{ t('profiles.packageCount', { count: profile.packageIds.length }) }}
                </span>
                <span v-if="profile.description" class="profile-item-desc">
                  {{ profile.description }}
                </span>
              </button>
              <UiButton
                size="sm"
                variant="ghost"
                icon="trash"
                icon-only
                class="profile-delete-btn"
                :aria-label="t('profiles.deleteBtn')"
                :disabled="busy"
                @click.stop="handleDeleteProfile(profile)"
              />
            </li>
          </ul>
        </section>

        <!-- 右侧：方案配置、核心包选择与依赖闭包预览 -->
        <section class="profiles-editor">
          <div class="editor-card">
            <div class="section-head">
              <h2 class="section-title">
                {{ editingId ? t('profiles.editorTitleEdit') : t('profiles.editorTitleNew') }}
              </h2>
              <div class="editor-head-actions">
                <UiButton
                  variant="secondary"
                  :loading="saving"
                  :disabled="busy || !draftName.trim()"
                  class="save-profile-btn"
                  @click="handleSaveProfile"
                >
                  {{ t('profiles.saveBtn') }}
                </UiButton>
                <UiButton
                  variant="primary"
                  icon="play"
                  class="apply-profile-btn"
                  :disabled="busy || !preview || preview.rootPackageIds.length === 0"
                  @click="applyModalOpen = true"
                >
                  {{ t('profiles.applyBtn') }}
                </UiButton>
              </div>
            </div>

            <div class="editor-fields">
              <div class="field-group">
                <span class="field-label">{{ t('profiles.nameLabel') }}</span>
                <UiInput
                  v-model="draftName"
                  size="md"
                  maxlength="80"
                  :placeholder="t('profiles.namePlaceholder')"
                  :disabled="busy"
                />
              </div>
              <div class="field-group">
                <span class="field-label">{{ t('profiles.descLabel') }}</span>
                <UiInput
                  v-model="draftDescription"
                  size="md"
                  maxlength="200"
                  :placeholder="t('profiles.descPlaceholder')"
                  :disabled="busy"
                />
              </div>
            </div>
          </div>

          <!-- 依赖闭包实时预览 -->
          <div class="editor-card">
            <div class="section-head">
              <h3 class="section-title">{{ t('profiles.previewTitle') }}</h3>
              <span v-if="previewLoading" class="spinner-ring sm" aria-hidden="true" />
            </div>

            <p v-if="!selectedIds.size" class="muted-hint">
              {{ t('profiles.previewEmpty') }}
            </p>
            <div v-else-if="preview" class="preview-summary-wrap">
              <div class="closure-stats">
                <div class="closure-stat">
                  <span class="stat-label">{{ t('profiles.statRoots') }}</span>
                  <strong class="stat-val">{{ preview.rootPackageIds.length }}</strong>
                </div>
                <div class="closure-stat">
                  <span class="stat-label">{{ t('profiles.statDeps') }}</span>
                  <strong class="stat-val">{{ preview.dependencyPackageIds.length }}</strong>
                </div>
                <div class="closure-stat is-enable">
                  <span class="stat-label">{{ t('profiles.statToEnable') }}</span>
                  <strong class="stat-val">{{ preview.toEnableIds.length }}</strong>
                </div>
                <div class="closure-stat is-disable">
                  <span class="stat-label">{{ t('profiles.statToDisable') }}</span>
                  <strong class="stat-val">{{ preview.toDisableIds.length }}</strong>
                </div>
              </div>
              <div class="closure-submeta">
                <span>{{ t('profiles.statAlreadyEnabled', { count: preview.alreadyEnabledCount }) }}</span>
                <span>{{ t('profiles.statAlreadyDisabled', { count: preview.alreadyDisabledCount }) }}</span>
              </div>

              <div v-if="preview.missingDependencies.length > 0" class="missing-warn">
                <div class="missing-warn-head">
                  <Icon name="warning" :size="16" />
                  <strong>{{ t('profiles.missingWarnTitle', { count: preview.missingDependencies.length }) }}</strong>
                </div>
                <p>{{ t('profiles.missingWarnDesc') }}</p>
              </div>
            </div>
          </div>

          <!-- 核心场景 / 资源包选择器 -->
          <div class="editor-card picker-card">
            <div class="section-head">
              <h3 class="section-title">{{ t('profiles.pickerTitle') }}</h3>
              <span class="count-pill">{{ selectedIds.size }}</span>
            </div>

            <div class="picker-toolbar">
              <UiInput
                v-model="pickerQuery"
                search
                size="md"
                class="picker-search"
                :placeholder="t('profiles.pickerSearchPlaceholder')"
              />
              <div class="chip-row">
                <UiChip
                  v-for="ft in pickerTypes"
                  :key="ft.value"
                  :selected="pickerType === ft.value"
                  @click="pickerType = ft.value"
                >
                  {{ ft.label }}
                </UiChip>
                <UiChip
                  :selected="pickerSelectedOnly"
                  :count="selectedIds.size"
                  @click="pickerSelectedOnly = !pickerSelectedOnly"
                >
                  {{ t('profiles.pickerSelectedOnly') }}
                </UiChip>
              </div>
              <UiButton
                v-if="selectedIds.size > 0"
                size="sm"
                variant="ghost"
                @click="clearSelection"
              >
                {{ t('profiles.pickerClear') }}
              </UiButton>
            </div>

            <ul class="picker-list">
              <li
                v-for="pkg in filteredPickerPackages"
                :key="pkg.id"
                class="picker-row"
                :class="{ selected: selectedIds.has(pkg.id) }"
              >
                <UiCheckbox
                  :model-value="selectedIds.has(pkg.id)"
                  @update:model-value="toggleSelected(pkg.id, $event)"
                >
                  <span class="picker-row-copy">
                    <strong class="picker-row-name">{{ pkg.name }}</strong>
                    <span class="picker-row-id">{{ pkg.id }} · {{ formatSize(pkg.size_bytes) }}</span>
                  </span>
                </UiCheckbox>
                <span v-if="pkg.enabled === false" class="disabled-pill">
                  {{ t('profiles.pickerDisabledTag') }}
                </span>
              </li>
            </ul>
          </div>
        </section>
      </div>
    </div>

    <!-- 应用方案确认预览弹窗 -->
    <UiModal
      v-if="applyModalOpen && preview"
      large
      :title="t('profiles.applyConfirmTitle', { name: draftName.trim() || t('profiles.title') })"
      :description="t('profiles.applyConfirmDesc', { enable: preview.toEnableIds.length, disable: preview.toDisableIds.length })"
      :close-disabled="applying"
      @close="applyModalOpen = false"
    >
      <div class="apply-modal-body">
        <section v-if="preview.toEnableIds.length > 0" class="apply-group">
          <h4 class="apply-group-title is-enable">
            {{ t('profiles.applyListEnable', { count: preview.toEnableIds.length }) }}
          </h4>
          <ul class="apply-id-list">
            <li v-for="id in preview.toEnableIds.slice(0, 60)" :key="id">{{ id }}</li>
          </ul>
        </section>
        <section v-if="preview.toDisableIds.length > 0" class="apply-group">
          <h4 class="apply-group-title is-disable">
            {{ t('profiles.applyListDisable', { count: preview.toDisableIds.length }) }}
          </h4>
          <ul class="apply-id-list">
            <li v-for="id in preview.toDisableIds.slice(0, 60)" :key="id">{{ id }}</li>
          </ul>
        </section>
      </div>
      <template #footer>
        <UiButton variant="secondary" :disabled="applying" @click="applyModalOpen = false">
          {{ t('common.cancel') }}
        </UiButton>
        <UiButton
          variant="primary"
          class="confirm-apply-profile-btn"
          :loading="applying"
          :disabled="applying"
          @click="confirmApplyProfile"
        >
          {{ t('profiles.applyConfirmBtn') }}
        </UiButton>
      </template>
    </UiModal>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { storeToRefs } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import PageHeader from '@/components/layout/PageHeader.vue'
import EmptyState from '@/components/common/EmptyState.vue'
import UiButton from '@/components/ui/UiButton.vue'
import UiInput from '@/components/ui/UiInput.vue'
import UiChip from '@/components/ui/UiChip.vue'
import UiCheckbox from '@/components/ui/UiCheckbox.vue'
import UiModal from '@/components/ui/UiModal.vue'
import Icon from '@/components/ui/Icon.vue'
import { useAppStore } from '@/stores/app'
import { useLocalLibraryStore } from '@/stores/localLibrary'
import { useConfirm } from '@/composables/useConfirm'
import { useNotification } from '@/composables/useNotification'
import { formatSize } from '@/utils/bytes'

interface SceneProfile {
  id: string
  name: string
  description: string
  packageIds: string[]
  createdAt: string
  updatedAt: string
}

interface ProfileMissingDependency {
  packageId: string
  dependsOnId: string
  status: string
}

interface SceneProfilePreview {
  rootPackageIds: string[]
  dependencyPackageIds: string[]
  requiredPackageIds: string[]
  toEnableIds: string[]
  toDisableIds: string[]
  alreadyEnabledCount: number
  alreadyDisabledCount: number
  totalPackageCount: number
  missingDependencies: ProfileMissingDependency[]
}

interface ProfileRollbackSnapshot {
  appliedAt: string
  profileId: string | null
  profileName: string
  enabledCount: number
  disabledCount: number
  changes: { packageId: string; fromPath: string; toPath: string; wasEnabled: boolean }[]
}

interface ProfileApplyResult {
  profileName: string
  enabledCount: number
  disabledCount: number
  changedFileCount: number
  hasRollbackSnapshot: boolean
}

interface TogglePackagesResult {
  enabled: boolean
  changedPackageIds: string[]
  changedFileCount: number
  unchangedCount: number
}

const { t } = useI18n()
const appStore = useAppStore()
const localLibraryStore = useLocalLibraryStore()
const confirmDialog = useConfirm()
const notify = useNotification()
const { vamRootPath } = storeToRefs(appStore)
const { packages } = storeToRefs(localLibraryStore)

const loadingProfiles = ref(false)
const saving = ref(false)
const applying = ref(false)
const previewLoading = ref(false)
const applyModalOpen = ref(false)

const profiles = ref<SceneProfile[]>([])
const lastSnapshot = ref<ProfileRollbackSnapshot | null>(null)
const editingId = ref<string | null>(null)
const draftName = ref('')
const draftDescription = ref('')
const selectedIds = ref(new Set<string>())
const preview = ref<SceneProfilePreview | null>(null)

const pickerQuery = ref('')
const pickerType = ref('all')
const pickerSelectedOnly = ref(false)

const busy = computed(() => loadingProfiles.value || saving.value || applying.value)
const disabledCount = computed(() => packages.value.filter(pkg => pkg.enabled === false).length)

const pickerTypes = computed(() => [
  { value: 'all', label: t('profiles.pickerTypeAll') },
  { value: 'scene', label: t('resourceType.scene') },
  { value: 'appearance', label: t('resourceType.appearance') },
  { value: 'clothing', label: t('resourceType.clothing') },
  { value: 'hair', label: t('resourceType.hair') },
  { value: 'plugin', label: t('resourceType.plugin') },
])

const filteredPickerPackages = computed(() => {
  const q = pickerQuery.value.trim().toLowerCase()
  return packages.value
    .filter((pkg) => {
      if (pickerSelectedOnly.value && !selectedIds.value.has(pkg.id)) return false
      if (pickerType.value !== 'all' && !pkg.resource_types.includes(pickerType.value)) return false
      if (q) {
        return (
          pkg.id.toLowerCase().includes(q)
          || pkg.name.toLowerCase().includes(q)
          || pkg.creator.toLowerCase().includes(q)
        )
      }
      return true
    })
    .slice(0, 150)
})

let previewSeq = 0

async function refreshPreview() {
  const ids = [...selectedIds.value]
  if (!ids.length) {
    preview.value = null
    return
  }
  const seq = ++previewSeq
  previewLoading.value = true
  try {
    const result = await invoke<SceneProfilePreview>('preview_scene_profile', { packageIds: ids })
    if (seq === previewSeq) {
      preview.value = result
    }
  } catch (err) {
    if (seq === previewSeq) {
      preview.value = null
      notify.error(t('profiles.loadFailed', { error: String(err) }))
    }
  } finally {
    if (seq === previewSeq) previewLoading.value = false
  }
}

async function loadState() {
  if (!vamRootPath.value) return
  loadingProfiles.value = true
  try {
    await localLibraryStore.ensureLoaded()
    const [list, snapshot] = await Promise.all([
      invoke<SceneProfile[]>('list_scene_profiles'),
      invoke<ProfileRollbackSnapshot | null>('get_last_profile_snapshot'),
    ])
    profiles.value = list || []
    lastSnapshot.value = snapshot || null
    if (!editingId.value && profiles.value.length > 0 && !draftName.value && !selectedIds.value.size) {
      selectProfile(profiles.value[0])
    }
  } catch (err) {
    notify.error(t('profiles.loadFailed', { error: String(err) }))
  } finally {
    loadingProfiles.value = false
  }
}

onMounted(() => {
  void loadState()
})

watch(vamRootPath, () => {
  editingId.value = null
  draftName.value = ''
  draftDescription.value = ''
  selectedIds.value = new Set()
  preview.value = null
  void loadState()
})

function startNewProfile() {
  editingId.value = null
  draftName.value = ''
  draftDescription.value = ''
  selectedIds.value = new Set()
  preview.value = null
}

function selectProfile(profile: SceneProfile) {
  editingId.value = profile.id
  draftName.value = profile.name
  draftDescription.value = profile.description || ''
  selectedIds.value = new Set(profile.packageIds || [])
  void refreshPreview()
}

function toggleSelected(id: string, checked: boolean) {
  const next = new Set(selectedIds.value)
  if (checked) next.add(id)
  else next.delete(id)
  selectedIds.value = next
  void refreshPreview()
}

function clearSelection() {
  selectedIds.value = new Set()
  preview.value = null
}

async function handleSaveProfile() {
  const name = draftName.value.trim()
  if (!name) return
  saving.value = true
  try {
    const saved = await invoke<SceneProfile>('save_scene_profile', {
      profile: {
        id: editingId.value,
        name,
        description: draftDescription.value.trim(),
        packageIds: [...selectedIds.value],
      },
    })
    editingId.value = saved.id
    profiles.value = [saved, ...profiles.value.filter(p => p.id !== saved.id)]
    notify.success(t('profiles.savedToast'))
  } catch (err) {
    notify.error(t('profiles.saveFailed', { error: String(err) }))
  } finally {
    saving.value = false
  }
}

async function handleDeleteProfile(profile: SceneProfile) {
  const ok = await confirmDialog({
    title: t('profiles.deleteConfirmTitle'),
    message: t('profiles.deleteConfirmBody', { name: profile.name }),
    confirmText: t('profiles.deleteConfirmBtn'),
    danger: true,
  })
  if (!ok) return
  try {
    await invoke('delete_scene_profile', { profileId: profile.id })
    profiles.value = profiles.value.filter(p => p.id !== profile.id)
    if (editingId.value === profile.id) startNewProfile()
    notify.success(t('profiles.deletedToast'))
  } catch (err) {
    notify.error(t('profiles.deleteFailed', { error: String(err) }))
  }
}

async function confirmApplyProfile() {
  if (applying.value || !selectedIds.value.size) return
  applying.value = true
  try {
    const result = await invoke<ProfileApplyResult>('apply_scene_profile', {
      profileId: editingId.value,
      profileName: draftName.value.trim() || t('profiles.title'),
      packageIds: [...selectedIds.value],
    })
    applyModalOpen.value = false
    if (result.changedFileCount > 0) {
      notify.success(
        t('profiles.applySuccess', {
          name: result.profileName,
          enabled: result.enabledCount,
          disabled: result.disabledCount,
        }),
      )
    } else {
      notify.info(t('profiles.applyNoChanges', { name: result.profileName }))
    }
    await localLibraryStore.refreshAll('refreshing')
    lastSnapshot.value = await invoke<ProfileRollbackSnapshot | null>('get_last_profile_snapshot')
    await refreshPreview()
  } catch (err) {
    notify.error(t('profiles.applyFailed', { error: String(err) }))
  } finally {
    applying.value = false
  }
}

async function handleRollback() {
  if (!lastSnapshot.value || applying.value) return
  const ok = await confirmDialog({
    title: t('profiles.rollbackConfirmTitle'),
    message: t('profiles.rollbackConfirmBody', {
      name: lastSnapshot.value.profileName,
      count: lastSnapshot.value.changes.length,
    }),
    confirmText: t('profiles.rollbackConfirmBtn'),
  })
  if (!ok) return
  applying.value = true
  try {
    const result = await invoke<ProfileApplyResult>('rollback_last_scene_profile')
    notify.success(t('profiles.rollbackSuccess', { count: result.changedFileCount }))
    lastSnapshot.value = null
    await localLibraryStore.refreshAll('refreshing')
    await refreshPreview()
  } catch (err) {
    notify.error(t('profiles.rollbackFailed', { error: String(err) }))
  } finally {
    applying.value = false
  }
}

async function handleEnableAll() {
  if (applying.value) return
  const ok = await confirmDialog({
    title: t('profiles.enableAllConfirmTitle'),
    message: t('profiles.enableAllConfirmBody'),
    confirmText: t('profiles.enableAllConfirmBtn'),
  })
  if (!ok) return
  applying.value = true
  try {
    const result = await invoke<TogglePackagesResult>('enable_all_packages')
    if (result.changedPackageIds.length > 0) {
      notify.success(t('profiles.enableAllSuccess', { count: result.changedPackageIds.length }))
      await localLibraryStore.refreshAll('refreshing')
      await refreshPreview()
    } else {
      notify.info(t('profiles.enableAllNone'))
    }
  } catch (err) {
    notify.error(t('profiles.enableAllFailed', { error: String(err) }))
  } finally {
    applying.value = false
  }
}
</script>

<style scoped>
.rollback-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-4);
  padding: var(--space-3) var(--space-panel);
  border-radius: var(--radius-lg);
  background: var(--color-info-bg);
  color: var(--color-info);
  font-size: var(--text-sm);
}

.rollback-banner-text {
  display: flex;
  align-items: center;
  gap: var(--space-item);
  min-width: 0;
}

.profiles-layout {
  display: grid;
  grid-template-columns: 300px minmax(0, 1fr);
  gap: var(--space-section);
  align-items: start;
}

.profiles-sidebar,
.editor-card {
  display: flex;
  flex-direction: column;
  gap: var(--space-stack);
  padding: var(--space-panel);
  border-radius: var(--radius-lg);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-panel);
}

.profiles-editor {
  display: flex;
  flex-direction: column;
  gap: var(--space-section);
  min-width: 0;
}

.section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-item);
}

.section-title {
  color: var(--text-primary);
  font-size: var(--text-md);
  font-weight: var(--font-semibold);
}

.count-pill {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-height: 22px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  background: var(--bg-control);
  color: var(--text-secondary);
  font-size: var(--text-xs);
  font-weight: var(--font-bold);
}

.state-box {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: var(--space-item);
  padding: var(--space-6) 0;
  color: var(--text-secondary);
  font-size: var(--text-sm);
}

.profile-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
}

.profile-item {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  border-radius: var(--radius-control);
  background: var(--bg-input);
  transition:
    background-color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out);
}

.profile-item:hover {
  background: var(--bg-control);
}

.profile-item.active {
  background: var(--accent-subtle);
  box-shadow: inset 0 0 0 1px var(--border-accent);
}

.profile-item-btn {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--space-1);
  padding: var(--space-3) var(--space-3);
  text-align: left;
}

.profile-item-name {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-primary);
  font-size: var(--text-sm);
  font-weight: var(--font-semibold);
}

.profile-item-meta,
.profile-item-desc {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}

.profile-delete-btn {
  margin-right: var(--space-2);
}

.editor-head-actions {
  display: flex;
  align-items: center;
  gap: var(--space-item);
}

.editor-fields {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--space-4);
}

.field-group {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
}

.field-label {
  color: var(--text-secondary);
  font-size: var(--text-xs);
  font-weight: var(--font-semibold);
}

.muted-hint {
  color: var(--text-tertiary);
  font-size: var(--text-sm);
}

.preview-summary-wrap {
  display: flex;
  flex-direction: column;
  gap: var(--space-stack);
}

.closure-stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: var(--space-3);
}

.closure-stat {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  padding: var(--space-3) var(--space-4);
  border-radius: var(--radius-md);
  background: var(--bg-input);
}

.stat-label {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}

.stat-val {
  color: var(--text-primary);
  font-size: var(--text-xl);
  font-weight: var(--font-heavy);
}

.closure-stat.is-enable .stat-val {
  color: var(--color-success);
}

.closure-stat.is-disable .stat-val {
  color: var(--color-warning);
}

.closure-submeta {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-4);
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}

.missing-warn {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  padding: var(--space-3) var(--space-4);
  border-radius: var(--radius-md);
  background: var(--color-warning-bg);
  color: var(--color-warning);
  font-size: var(--text-xs);
}

.missing-warn-head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  font-size: var(--text-sm);
}

.picker-toolbar {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
}

.picker-search {
  max-width: 420px;
}

.picker-list {
  display: flex;
  flex-direction: column;
  max-height: 360px;
  overflow-y: auto;
  border-radius: var(--radius-md);
  background: var(--bg-input);
}

.picker-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  padding: var(--space-2) var(--space-4);
}

.picker-row + .picker-row {
  border-top: 1px solid var(--border-subtle);
}

.picker-row.selected {
  background: var(--accent-subtle);
}

.picker-row-copy {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.picker-row-name {
  color: var(--text-primary);
  font-size: var(--text-sm);
  font-weight: var(--font-semibold);
}

.picker-row-id {
  color: var(--text-tertiary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
}

.disabled-pill {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  min-height: 22px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  background: var(--bg-control);
  color: var(--text-secondary);
  font-size: var(--text-xs);
  font-weight: var(--font-bold);
}

.apply-modal-body {
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
}

.apply-group {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}

.apply-group-title {
  font-size: var(--text-sm);
  font-weight: var(--font-bold);
}

.apply-group-title.is-enable {
  color: var(--color-success);
}

.apply-group-title.is-disable {
  color: var(--color-warning);
}

.apply-id-list {
  max-height: 180px;
  overflow-y: auto;
  padding: var(--space-3) var(--space-4);
  border-radius: var(--radius-md);
  background: var(--bg-input);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-secondary);
  line-height: 1.7;
}

@media (max-width: 960px) {
  .profiles-layout {
    grid-template-columns: 1fr;
  }
  .editor-fields,
  .closure-stats {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
</style>
