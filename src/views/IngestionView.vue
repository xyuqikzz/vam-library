<template>
  <div class="ingestion-view b2-page">
    <PageHeader
      :title="$t('ingestion.title')"
      :subtitle="t(sourceFiles.length ? 'ingestion.externalDescription' : 'ingestion.description')"
    >
      <template #actions>
        <UiButton
          :disabled="sourceBusy || (!sourceFiles.length && !sourceDir.trim()) || !targetDir"
          @click="handlePreview()"
          variant="primary"
        >
          {{ scanning ? t('ingestion.scanning') : t('ingestion.preview') }}
        </UiButton>
      </template>
    </PageHeader>
    <div class="b2-page-body">
      <Transition name="status">
        <section
          v-if="busy"
          ref="progressPanel"
          class="progress-panel glass-panel"
          role="status"
          aria-live="polite"
        >
          <div class="progress-heading">
            <div class="progress-title">
              <span class="progress-spinner" aria-hidden="true" />
              <h3>{{ t(executing ? 'ingestion.executing' : 'ingestion.scanning') }}</h3>
            </div>
            <span v-if="executing" class="progress-percentage">{{ progressPercent }}%</span>
          </div>
          <progress
            :value="executing ? processedGroups : undefined"
            :max="Math.max(progress?.total || 0, 1)"
            :aria-label="t(executing ? 'ingestion.executing' : 'ingestion.scanning')"
          />
          <p v-if="executing && progress" class="text-secondary">
            {{ t('ingestion.result', progress) }}
          </p>
        </section>
      </Transition>

      <section class="config-panel glass-panel" :class="{ 'is-drag-over': dragOver }">
        <template v-if="sourceFiles.length">
          <span class="field-label">
            {{ t('ingestion.externalFiles', { count: sourceFiles.length }) }}
          </span>
          <ul class="selected-files">
            <li v-for="path in sourceFiles" :key="path">{{ path }}</li>
          </ul>
          <div class="selected-files-actions">
            <UiButton :disabled="sourceBusy" icon="upload" class="choose-files-btn" @click="chooseFiles" variant="secondary">
              {{ t('ingestion.chooseFiles') }}
            </UiButton>
            <UiButton :disabled="sourceBusy" @click="chooseSource()" variant="ghost">
              {{ t('ingestion.externalChooseFolder') }}
            </UiButton>
          </div>
        </template>
        <label v-else for="ingestion-source">{{ t('ingestion.source') }}</label>
        <div v-if="!sourceFiles.length" class="directory-row">
          <div ref="sourcePicker" class="source-picker" @focusout="handleSourceFocusOut">
            <UiInput
              id="ingestion-source"
              ref="sourceInput"
              v-model="sourceDir"
              :disabled="sourceBusy"
              :placeholder="t('ingestion.sourcePlaceholder')"
              role="combobox"
              aria-autocomplete="none"
              aria-haspopup="listbox"
              :aria-expanded="sourceMenuOpen"
              aria-controls="ingestion-common-paths"
              :aria-activedescendant="sourceMenuOpen && activePathIndex >= 0 ? `ingestion-common-path-${activePathIndex}` : undefined"
              autocomplete="off"
              @focus="openSourceMenu"
              @click="openSourceMenu"
              @keydown="handleSourceKeydown"
            />
            <div v-if="sourceMenuOpen" class="source-dropdown">
              <p class="source-dropdown-title">{{ t('ingestion.commonPaths') }}</p>
              <div
                id="ingestion-common-paths"
                class="common-path-list"
                role="listbox"
                :aria-label="t('ingestion.commonPaths')"
              >
                <button
                  v-for="(path, index) in ingestionStore.commonPaths"
                  :id="`ingestion-common-path-${index}`"
                  :key="path"
                  type="button"
                  tabindex="-1"
                  class="common-path-option"
                  :class="{ active: activePathIndex === index }"
                  role="option"
                  :aria-selected="sourceDir === path"
                  :title="path"
                  @mouseenter="activePathIndex = index"
                  @click="selectCommonPath(path)"
                >
                  <Icon :size="16" name="outline-27" />
                  <span>{{ path }}</span>
                  <Icon
                    v-if="sourceDir === path"
                    class="common-path-check"
                    :size="16"
                    name="outline-28"
                  />
                </button>
              </div>
              <div
                v-if="ingestionStore.commonPaths.length"
                class="source-dropdown-divider"
                role="separator"
              />
              <button type="button" class="add-common-path" @click="chooseSource(true)">
                <Icon :size="16" name="outline-29" />
                <span>{{ t('ingestion.addCommonPath') }}</span>
              </button>
              <p v-if="sourceMenuError" class="source-dropdown-error error-message" role="alert">
                {{ sourceMenuError }}
              </p>
            </div>
          </div>
          <UiButton :disabled="sourceBusy" size="lg" @click="chooseSource()" variant="secondary">
            {{ t('settings.browse') }}
          </UiButton>
          <UiButton :disabled="sourceBusy" size="lg" icon="upload" class="choose-files-btn" @click="chooseFiles" variant="secondary">
            {{ t('ingestion.chooseFiles') }}
          </UiButton>
        </div>
        <p class="archive-drop-hint">{{ t('ingestion.dropHint') }}</p>
        <div class="target-directory">
          <span class="field-label">{{ t('ingestion.target') }}</span>
          <p class="target-path">{{ targetDir || t('ingestion.noGame') }}</p>
        </div>
        <fieldset :disabled="busy" class="rules">
          <legend>{{ t('ingestion.rule') }}</legend>
          <div class="rule-options">
            <label
              v-for="rule in rules"
              :key="rule.value"
              class="rule-option choice-card motion-hover-lift"
              :class="{ selected: mode === rule.value, 'custom-rule': rule.value === 'custom' }"
            >
              <input
                v-model="mode"
                type="radio"
                name="ingestion-rule"
                :value="rule.value"
                :aria-labelledby="`ingestion-rule-${rule.value}`"
                :aria-describedby="`ingestion-rule-help-${rule.value}`"
              />
              <span class="rule-icon" aria-hidden="true">
                <Icon :size="24" :path="rule.icon" />
              </span>
              <span class="rule-content">
                <span :id="`ingestion-rule-${rule.value}`" class="rule-title">
                  {{ t(rule.label) }}
                </span>
                <span :id="`ingestion-rule-help-${rule.value}`" class="rule-description">
                  {{ t(`ingestion.ruleHelp.${rule.value}`) }}
                </span>
              </span>
            </label>
          </div>
        </fieldset>
        <template v-if="mode === 'custom'">
          <label for="ingestion-custom">{{ t('ingestion.customFolder') }}</label>
          <UiInput
            id="ingestion-custom"
            v-model="customFolder"
            :disabled="busy"
            :placeholder="t('ingestion.customPlaceholder')"
          />
        </template>
        <div class="policy-notes">
          <p class="policy-note">{{ t('ingestion.policy') }}</p>
          <p class="dependency-note">{{ t('ingestion.dependencyNote') }}</p>
        </div>
      </section>

      <div v-if="missingExtractorDetail" class="missing-extractor-alert" role="alert">
        <div class="missing-extractor-head">
          <Icon name="warning" :size="18" />
          <strong>{{ t('ingestion.missingExtractorTitle') }}</strong>
        </div>
        <p>{{ t('ingestion.missingExtractorHint') }}</p>
        <details>
          <summary>{{ t('cleanup.errorDetails') }}</summary>
          <p class="missing-extractor-raw">{{ missingExtractorDetail }}</p>
        </details>
      </div>
      <p v-else-if="error" class="error-message" role="alert">{{ error }}</p>
      <IngestionPreviewDialog
        v-if="preview"
        :key="preview.plan_id"
        :preview="preview"
        :busy="sourceBusy"
        :consumed="consumed"
        @close="cancelPreview(true)"
        @execute="handleExecute"
        @repair="handlePreview(true)"
      />

      <UiModal
        ref="resultDialog"
        aria-labelledby="ingestion-result-title"
        aria-describedby="ingestion-result-summary"
        imperative
        :show-close="false"
      >
        <div class="result-heading">
          <span class="result-icon" :class="{ incomplete: runIncomplete }" aria-hidden="true">
            <Icon
              :size="24"
              :path="runIncomplete ? 'M12 8v5m0 3h.01M10.3 3.9 2.2 18a2 2 0 0 0 1.7 3h16.2a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z' : 'M5 12l4 4L19 6'"
            />
          </span>
          <h3 id="ingestion-result-title">
            {{ t(runIncomplete ? 'ingestion.incomplete' : 'ingestion.finished') }}
          </h3>
        </div>
        <p id="ingestion-result-summary" class="text-secondary">
          {{ status ? t('ingestion.result', status) : error }}
        </p>
        <dl v-if="status" class="result-stats">
          <div>
            <dt>{{ t('ingestion.imported') }}</dt>
            <dd>{{ status.moved }}</dd>
          </div>
          <div>
            <dt>{{ t('ingestion.recycled') }}</dt>
            <dd>{{ status.retired }}</dd>
          </div>
          <div :class="{ 'failed-stat': status.failed > 0 }">
            <dt>{{ t('migration.failed') }}</dt>
            <dd>{{ status.failed }}</dd>
          </div>
        </dl>
        <div v-if="status?.errors.length || (status && error)" class="result-errors" role="alert">
          <p v-if="error" class="error-message">{{ error }}</p>
          <p v-for="(message, index) in status?.errors" :key="index" class="error-message">
            {{ message }}
          </p>
        </div>
        <p class="result-help text-secondary">
          {{ t(result ? 'ingestion.afterRun' : 'ingestion.retryAfterFailure') }}
        </p>
        <div class="result-actions">
          <RouterLink
            v-if="status?.retired"
            to="/trash"
            class="btn btn-secondary"
            @click="resultDialog?.close()"
          >
            {{ t('ingestion.openTrash') }}
          </RouterLink>
          <UiButton autofocus @click="resultDialog?.close()" variant="primary">
            {{ t('common.confirm') }}
          </UiButton>
        </div>
      </UiModal>
    </div>
  </div>
</template>

<script setup lang="ts">
import PageHeader from '@/components/layout/PageHeader.vue'
import UiModal from '@/components/ui/UiModal.vue'
import IngestionPreviewDialog from '@/components/IngestionPreviewDialog.vue'
import type { IngestionPreview } from '@/types/ingestion'
import Icon from '@/components/ui/Icon.vue'
import UiInput from '@/components/ui/UiInput.vue'
import UiButton from '@/components/ui/UiButton.vue'
import { computed, nextTick, onActivated, onDeactivated, onMounted, onUnmounted, ref, watch } from 'vue'
import { onBeforeRouteLeave, useRoute } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import { useAppStore } from '@/stores/app'
import { useIngestionStore } from '@/stores/ingestion'

interface IngestionResult {
  plan_id: string
  completed: number
  moved: number
  retired: number
  failed: number
  total: number
  errors: string[]
}

const { t, locale } = useI18n()
const appStore = useAppStore()
const ingestionStore = useIngestionStore()
const route = useRoute()
const sourceDir = ref('')
const sourceFiles = ref<string[]>([])
const sourcePicker = ref<HTMLElement | null>(null)
const sourceInput = ref<{ focus: () => void; select: () => void } | null>(null)
const sourceMenuOpen = ref(false)
const sourceMenuError = ref('')
const activePathIndex = ref(-1)
const choosingSource = ref(false)
const mode = ref('by_type')
const customFolder = ref('')
const scanning = ref(false)
const executing = ref(false)
const busy = computed(() => scanning.value || executing.value)
const sourceBusy = computed(() => busy.value || choosingSource.value)
const consumed = ref(false)
const error = ref('')
const dragOver = ref(false)
const preview = ref<IngestionPreview | null>(null)
const missingExtractorDetail = computed(() => {
  const marker = 'INGESTION_MISSING_EXTRACTOR:'
  const idx = error.value.indexOf(marker)
  return idx >= 0 ? error.value.slice(idx + marker.length).trim() : ''
})
let unlistenDragDrop: (() => void) | null = null
const previewOpen = ref(false)
const progress = ref<IngestionResult | null>(null)
const result = ref<IngestionResult | null>(null)
const status = computed(() => result.value || progress.value)
const progressPanel = ref<HTMLElement | null>(null)
const resultDialog = ref<InstanceType<typeof UiModal> | null>(null)
const processedGroups = computed(() => (progress.value?.completed || 0) + (progress.value?.failed || 0))
const progressPercent = computed(() => progress.value?.total ? Math.min(100, Math.round(processedGroups.value / progress.value.total * 100)) : 0)
const runIncomplete = computed(() => !!error.value || !!status.value && (status.value.failed > 0 || status.value.errors.length > 0 || status.value.completed < status.value.total))
const targetDir = computed(() => appStore.installContext?.realAddonDir || (appStore.vamRootPath ? `${appStore.vamRootPath}/AddonPackages` : ''))
const rules = [
  { value: 'flatten', label: 'migration.modeFlatten', icon: 'M12 3v12m-5-5 5 5 5-5M4 20h16' },
  { value: 'by_type', label: 'migration.modeByType', icon: 'M3 3h6v6H3zM15 3h6v6h-6zM3 15h6v6H3zM15 15h6v6h-6z' },
  { value: 'by_creator', label: 'migration.modeByCreator', icon: 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2m20 0v-2a4 4 0 0 0-3-3.9M13 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0Zm3-3.9a4 4 0 0 1 0 7.8' },
  { value: 'by_scene', label: 'migration.modeByScene', icon: 'M3 4h18v16H3zM3 8h18M6 6h.01M9 6h.01' },
  { value: 'custom', label: 'migration.modeByCustom', icon: 'M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v10H3ZM12 11v6m-3-3h6' },
]

watch([sourceDir, sourceFiles, mode, customFolder, targetDir, locale], () => {
  cancelPreview(true)
  error.value = ''
})
watch([sourceBusy, previewOpen], ([isBusy, isPreviewOpen]) => {
  ingestionStore.busy = isBusy || isPreviewOpen
  if (isBusy || isPreviewOpen) closeSourceMenu()
}, { flush: 'sync' })
watch(() => ingestionStore.selection, applyExternalSelection, { immediate: true })
onActivated(applyExternalSelection)
onDeactivated(() => { cancelPreview(true); resultDialog.value?.close(); closeSourceMenu() })
onMounted(() => {
  document.addEventListener('pointerdown', handleSourceOutsideClick)
  void setupDragDropListener()
})
onUnmounted(() => {
  document.removeEventListener('pointerdown', handleSourceOutsideClick)
  unlistenDragDrop?.()
  unlistenDragDrop = null
  cancelPreview(true)
})
onBeforeRouteLeave(() => !sourceBusy.value)

async function setupDragDropListener() {
  try {
    const { getCurrentWebview } = await import('@tauri-apps/api/webview')
    const webview = getCurrentWebview()
    if (!webview || typeof webview.onDragDropEvent !== 'function') return
    unlistenDragDrop = await webview.onDragDropEvent((event) => {
      if (sourceBusy.value) return
      if (event.payload.type === 'enter' || event.payload.type === 'over') {
        dragOver.value = true
      } else if (event.payload.type === 'leave') {
        dragOver.value = false
      } else if (event.payload.type === 'drop') {
        dragOver.value = false
        const dropped = (event.payload.paths || []).filter(Boolean)
        if (dropped.length > 0) {
          sourceFiles.value = dropped
          sourceDir.value = ''
        }
      }
    })
  } catch {
    // 非桌面运行时或测试环境下静默跳过原生拖拽监听
  }
}

function openSourceMenu() {
  if (sourceBusy.value) return
  sourceMenuOpen.value = true
}

function closeSourceMenu() {
  sourceMenuOpen.value = false
  activePathIndex.value = -1
}

function cancelPreview(releaseBackend = false) {
  const hadActivePreview = Boolean(preview.value)
  previewOpen.value = false
  preview.value = null
  if (releaseBackend && hadActivePreview) {
    void invoke('cancel_ingestion_preview').catch(() => {})
  }
}

function handleSourceOutsideClick(event: PointerEvent) {
  if (event.target instanceof Node && !sourcePicker.value?.contains(event.target)) closeSourceMenu()
}

function handleSourceFocusOut(event: FocusEvent) {
  if (!(event.relatedTarget instanceof Node) || !sourcePicker.value?.contains(event.relatedTarget)) closeSourceMenu()
}

function selectCommonPath(path: string) {
  if (sourceBusy.value) return
  sourceDir.value = path
  sourceMenuError.value = ''
  sourceInput.value?.focus()
  closeSourceMenu()
}

function handleSourceKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape' && sourceMenuOpen.value) {
    event.preventDefault()
    closeSourceMenu()
  } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault()
    openSourceMenu()
    const count = ingestionStore.commonPaths.length
    if (!count) return
    activePathIndex.value = activePathIndex.value < 0
      ? (event.key === 'ArrowDown' ? 0 : count - 1)
      : (activePathIndex.value + (event.key === 'ArrowDown' ? 1 : -1) + count) % count
    void nextTick(() => document.getElementById(`ingestion-common-path-${activePathIndex.value}`)?.scrollIntoView({ block: 'nearest' }))
  } else if (event.key === 'Enter' && sourceMenuOpen.value && activePathIndex.value >= 0) {
    event.preventDefault()
    selectCommonPath(ingestionStore.commonPaths[activePathIndex.value])
  }
}

async function applyExternalSelection() {
  const selection = ingestionStore.selection
  if (!selection || sourceBusy.value || previewOpen.value || route.name !== 'ingestion') return
  ingestionStore.selection = null
  sourceFiles.value = selection.files
  sourceDir.value = ''
  mode.value = selection.mode
  await handlePreview()
}

async function chooseSource(saveCommon = false) {
  if (sourceBusy.value) return
  choosingSource.value = true
  sourceMenuError.value = ''
  try {
    const selected = await open({ directory: true, multiple: false })
    if (typeof selected === 'string') {
      sourceFiles.value = []
      sourceDir.value = selected
      if (saveCommon) {
        try { ingestionStore.addCommonPath(selected) }
        catch (err) { sourceMenuError.value = t('ingestion.commonPathSaveFailed', { error: String(err) }) }
      }
    }
  } catch (err) { error.value = String(err) }
  finally {
    choosingSource.value = false
    if (saveCommon) {
      await nextTick()
      sourceInput.value?.focus()
      openSourceMenu()
    }
  }
}

async function chooseFiles() {
  if (sourceBusy.value) return
  choosingSource.value = true
  sourceMenuError.value = ''
  try {
    const selected = await open({
      directory: false,
      multiple: true,
      filters: [{
        name: t('ingestion.chooseFilesFilter'),
        extensions: ['var', 'zip', '7z', 'rar', 'jpg', 'jpeg', 'png', 'webp', 'ico'],
      }],
    })
    const picked = Array.isArray(selected)
      ? selected.filter((item): item is string => typeof item === 'string' && Boolean(item))
      : typeof selected === 'string' && selected
        ? [selected]
        : []
    if (picked.length > 0) {
      sourceFiles.value = picked
      sourceDir.value = ''
    }
  } catch (err) { error.value = String(err) }
  finally { choosingSource.value = false }
}

async function handlePreview(repairMetadata = false) {
  if (sourceBusy.value) return
  scanning.value = true
  cancelPreview(false)
  result.value = null
  progress.value = null
  resultDialog.value?.close()
  error.value = ''
  consumed.value = false
  const config = { source_dir: sourceDir.value.trim(), source_files: sourceFiles.value.length ? [...sourceFiles.value] : null, mode: mode.value, custom_folder: customFolder.value, locale: locale.value, repair_metadata: repairMetadata }
  const target = targetDir.value
  try {
    const response = await invoke<IngestionPreview>('preview_ingestion', { config })
    if (target === targetDir.value && config.locale === locale.value) {
      preview.value = response
      previewOpen.value = true
    }
  } catch (err) { cancelPreview(false); error.value = String(err) }
  finally { scanning.value = false }
}

async function handleExecute(acceptedIncompleteRepairs: string[] = []) {
  if (!preview.value || sourceBusy.value || consumed.value) return
  const planId = preview.value.plan_id
  progress.value = { plan_id: planId, completed: 0, moved: 0, retired: 0, failed: 0, total: preview.value.groups.length, errors: [] }
  result.value = null
  executing.value = true
  consumed.value = true
  error.value = ''
  cancelPreview(false)
  let unlisten: (() => void) | undefined
  try {
    await nextTick()
    progressPanel.value?.scrollIntoView({ block: 'start', behavior: 'auto' })
    unlisten = await listen<IngestionResult>('ingestion-progress', event => {
      if (event.payload.plan_id === planId) progress.value = event.payload
    })
    result.value = await invoke<IngestionResult>('execute_ingestion', { planId, ...(acceptedIncompleteRepairs.length ? { acceptedIncompleteRepairs } : {}) })
  } catch (err) { error.value = String(err) === 'INGESTION_REPAIR_MISSING_ACKNOWLEDGEMENT' ? t('ingestionRepair.missingAcknowledgement') : String(err) }
  finally {
    unlisten?.()
    executing.value = false
    await nextTick()
    resultDialog.value?.showModal()
  }
}
</script>

<style scoped>
.ingestion-view {
  display: flex;
  flex-direction: column;
  min-width: 0;
}
h2 {
  font-size: var(--text-xl);
  margin-bottom: var(--space-2);
}
h3 {
  font-size: var(--text-base);
  margin-bottom: var(--space-2);
}
p {
  font-size: var(--text-sm);
  line-height: 1.7;
  overflow-wrap: anywhere;
}
.config-panel,
.progress-panel {
  padding: var(--space-5);
  min-width: 0;
  border-radius: var(--radius-md);
}
.config-panel {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}
.config-panel.is-drag-over {
  box-shadow: var(--ring-selected);
}
.selected-files-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-item);
}
.archive-drop-hint {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}
.missing-extractor-alert {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  padding: var(--space-panel);
  border-radius: var(--radius-lg);
  background: var(--color-warning-bg);
  color: var(--color-warning);
  font-size: var(--text-sm);
}
.missing-extractor-head {
  display: flex;
  align-items: center;
  gap: var(--space-item);
  font-size: var(--text-base);
}
.missing-extractor-raw {
  margin-top: var(--space-item);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-secondary);
  overflow-wrap: anywhere;
  user-select: text;
}
.selected-files {
  max-height: 180px;
  overflow: auto;
  padding: var(--space-3) var(--space-5);
  background: var(--bg-subtle);
  border-radius: var(--radius-sm);
  font-size: var(--text-xs);
  line-height: 1.8;
  overflow-wrap: anywhere;
  user-select: text;
}
label,
legend,
.field-label {
  font-size: var(--text-sm);
  font-weight: var(--font-medium);
}
.directory-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}
.source-picker {
  position: relative;
  flex: 1;
  min-width: 0;
}
.source-dropdown {
  position: absolute;
  top: calc(100% + 6px);
  left: 0;
  right: 0;
  z-index: 20;
  padding: 6px;
  border-radius: var(--radius-card);
  background: var(--bg-menu);
  box-shadow:
    var(--shadow-lg),
    inset 0 0 0 1px var(--border-menu);
}
.source-dropdown-title {
  padding: 6px 10px 4px;
  color: var(--text-tertiary);
  font-size: var(--text-xs);
  font-weight: var(--font-semibold);
  line-height: 1.4;
}
.common-path-list {
  max-height: 228px;
  overflow: auto;
}
/* 与 UiMenu 菜单项一致：36 高、圆角 10、13px / 600，悬停与键盘高亮用 --bg-active */
.common-path-option,
.add-common-path {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  width: 100%;
  min-height: 36px;
  padding: 6px 10px;
  border-radius: var(--radius-sm);
  color: var(--text-primary);
  font-size: var(--text-base);
  font-weight: var(--font-semibold);
  line-height: 1.4;
  text-align: left;
}
.common-path-option > svg {
  flex-shrink: 0;
  color: var(--text-tertiary);
}
.common-path-option > span,
.add-common-path > span {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.common-path-option:hover,
.common-path-option.active,
.add-common-path:hover,
.add-common-path:focus-visible {
  background: var(--bg-active);
}
.add-common-path:focus-visible {
  box-shadow: none !important;
}
.common-path-check {
  flex-shrink: 0;
  color: var(--accent-primary);
}
.add-common-path > svg {
  flex-shrink: 0;
  color: var(--accent-primary);
}
.source-dropdown-divider {
  height: 1px;
  margin: 6px 8px;
  background: var(--bg-active);
}
.source-dropdown-error {
  padding: 6px 10px;
  font-size: var(--text-xs);
}
.target-directory {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  align-items: baseline;
  gap: var(--space-3);
  padding: var(--space-3);
  background: var(--bg-subtle);
  border-radius: var(--radius-sm);
}
.target-directory .field-label {
  color: var(--text-secondary);
}
.target-path {
  color: var(--text-primary);
  margin: 0;
  user-select: text;
}
.rules {
  border: none;
  padding: 0;
  margin: var(--space-3) 0 0;
  min-width: 0;
}
.rule-options {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--space-4);
}
legend {
  margin-bottom: var(--space-3);
}
.rule-option {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--space-3);
  min-height: 156px;
  padding: var(--space-6);
  border: none;
  background: var(--bg-subtle);
  border-radius: var(--radius-lg);
  cursor: pointer;
  line-height: 1.5;
  transition: background var(--duration-fast) var(--ease);
}
.rules:not(:disabled) .rule-option:hover {
  background: var(--bg-hover);
}
.rules:disabled .rule-option {
  opacity: 0.5;
  cursor: not-allowed;
}
.rule-option.selected,
.rules:not(:disabled) .rule-option.selected:hover {
  background: var(--accent-subtle);
  box-shadow: inset 0 0 0 1.5px var(--accent-primary);
}
input[type='radio'] {
  position: absolute;
  top: var(--space-6);
  right: var(--space-6);
  cursor: inherit;
}
.rule-icon {
  display: grid;
  place-items: center;
  flex-shrink: 0;
  width: 48px;
  height: 48px;
  border-radius: var(--radius-md);
  color: var(--accent-primary-hover);
  background: var(--accent-muted);
}
.rule-content {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  padding-right: var(--space-4);
}
.rule-title {
  color: var(--text-primary);
  font-size: var(--text-md);
  font-weight: var(--font-semibold);
}
.rule-description {
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--font-normal);
  line-height: 1.7;
}
.custom-rule {
  grid-column: 1 / -1;
  flex-direction: row;
  align-items: center;
  min-height: 100px;
}
.policy-notes {
  display: grid;
  gap: var(--space-2);
  border-top: 1px solid var(--border-subtle);
  padding-top: var(--space-4);
  margin-top: var(--space-1);
}
.policy-notes p {
  margin: 0;
  color: var(--text-secondary);
  font-size: var(--text-xs);
  font-weight: var(--font-normal);
  line-height: 1.8;
}
.error-message {
  color: var(--color-error);
  white-space: pre-wrap;
}
.progress-panel {
  position: sticky;
  top: 0;
  z-index: 5;
  background: var(--material-floating);
  backdrop-filter: var(--surface-backdrop);
  -webkit-backdrop-filter: var(--surface-backdrop);
  box-shadow: var(--surface-shadow);
}
.progress-heading,
.progress-title {
  display: flex;
  align-items: center;
  gap: var(--space-3);
}
.progress-heading {
  justify-content: space-between;
}
.progress-title h3 {
  margin: 0;
}
.progress-percentage {
  color: var(--accent-primary-hover);
  font-size: var(--text-lg);
  font-weight: var(--font-semibold);
  font-variant-numeric: tabular-nums;
}
.progress-spinner {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
  border: 2px solid var(--bg-active);
  border-top-color: var(--accent-primary);
  border-radius: var(--radius-full);
  animation: progress-spin 0.8s linear infinite;
}
progress {
  display: block;
  width: 100%;
  height: 6px;
  margin: var(--space-3) 0;
  overflow: hidden;
  appearance: none;
  border: none;
  border-radius: var(--radius-full);
  background: var(--bg-elevated);
  accent-color: var(--accent-primary);
}
progress::-webkit-progress-bar {
  background: var(--bg-elevated);
  border-radius: var(--radius-full);
}
progress::-webkit-progress-value {
  background: var(--accent-primary);
  border-radius: var(--radius-full);
  transition: width var(--duration-base) var(--ease);
}
progress::-moz-progress-bar {
  background: var(--accent-primary);
  border-radius: var(--radius-full);
}
progress:indeterminate {
  background: var(--bg-elevated);
  background-size: 200% 100%;
  animation: progress-scan 1.4s linear infinite;
}
progress:indeterminate::-webkit-progress-bar {
  background: transparent;
}
.result-dialog {
  margin: auto;
  width: min(520px, calc(100vw - 48px));
  max-height: calc(100vh - 64px);
  overflow: auto;
  padding: var(--space-6);
  color: var(--text-primary);
  background: var(--bg-surface);
  border: none;
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-lg);
}
.result-dialog[open] {
  animation: result-enter var(--duration-base) var(--ease-out);
}
.result-dialog::backdrop {
  background: var(--bg-overlay);
}
.result-heading {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  margin-bottom: var(--space-3);
}
.result-heading h3 {
  margin: 0;
  font-size: var(--text-lg);
}
.result-icon {
  display: grid;
  place-items: center;
  width: 44px;
  height: 44px;
  border-radius: var(--radius-md);
  color: var(--color-success);
  background: var(--color-success-bg);
}
.result-icon.incomplete {
  color: var(--color-warning);
  background: var(--color-warning-bg);
}
.result-stats {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: var(--space-3);
  margin: var(--space-5) 0;
  padding: var(--space-4);
  background: var(--bg-subtle);
  border-radius: var(--radius-md);
}
.result-stats dt {
  font-size: var(--text-xs);
  color: var(--text-secondary);
}
.result-stats dd {
  margin: var(--space-2) 0 0;
  font-size: var(--text-2xl);
  font-weight: var(--font-semibold);
  font-variant-numeric: tabular-nums;
}
.failed-stat dd {
  color: var(--color-error);
}
.result-errors {
  max-height: 180px;
  overflow: auto;
  padding: var(--space-3);
  background: var(--color-error-bg);
  border-radius: var(--radius-sm);
  user-select: text;
}
.result-errors p + p {
  margin-top: var(--space-2);
}
.result-help {
  margin-top: var(--space-4);
  font-size: var(--text-xs);
}
.result-actions {
  display: flex;
  justify-content: flex-end;
  gap: var(--space-2);
  margin-top: var(--space-5);
}
.status-enter-active,
.status-leave-active {
  transition:
    opacity var(--duration-fast) var(--ease),
    transform var(--duration-fast) var(--ease);
}
.status-enter-from,
.status-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}
@keyframes progress-spin {
  to {
    transform: rotate(360deg);
  }
}
@keyframes progress-scan {
  to {
    background-position: -200% 0;
  }
}
@keyframes result-enter {
  from {
    opacity: 0;
    transform: translateY(8px);
  }
  to {
    opacity: 1;
    transform: translateY(0);
  }
}
@media (max-width: 800px) {
  .target-directory {
    grid-template-columns: 1fr;
    gap: var(--space-1);
  }
}
@media (max-width: 600px) {
  .rule-options {
    grid-template-columns: 1fr;
    gap: var(--space-3);
  }
  .rule-option {
    flex-direction: row;
    align-items: center;
    min-height: 112px;
    padding: var(--space-4);
  }
  .rule-content {
    padding-right: var(--space-5);
  }
  input[type='radio'] {
    top: var(--space-4);
    right: var(--space-4);
  }
  .result-actions {
    flex-wrap: wrap;
  }
}
@media (prefers-reduced-motion: reduce) {
  .rule-option,
  progress::-webkit-progress-value,
  .status-enter-active,
  .status-leave-active {
    transition: none;
  }
  .progress-spinner,
  progress:indeterminate,
  .result-dialog[open] {
    animation: none;
  }
}

</style>
