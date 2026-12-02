<template>
  <UiModal
    v-if="open"
    size="large"
    class="library-repair-modal"
    :title="result ? t('ingestionRepair.library.doneTitle') : t('ingestionRepair.library.title')"
    :description="result ? undefined : t('ingestionRepair.library.description')"
    :close-disabled="loading || executing"
    @close="handleClose"
  >
    <div v-if="loading" class="repair-state" role="status">
      <span class="spinner-ring" aria-hidden="true" />
      <span>{{ t('ingestionRepair.library.checking') }}</span>
    </div>

    <div v-else-if="loadError" class="repair-error-box" role="alert">
      <p class="repair-error-title">{{ t('ingestionRepair.library.checkFailed') }}</p>
      <details class="repair-details">
        <summary>{{ t('ingestionRepair.details') }}</summary>
        <p class="repair-mono">{{ loadError }}</p>
      </details>
      <div class="repair-error-actions">
        <UiButton variant="secondary" size="sm" @click="loadPreview">{{ t('ui.retry') }}</UiButton>
      </div>
    </div>

    <div v-else-if="result" class="repair-result">
      <p class="repair-result-summary" role="status">{{ resultSummary }}</p>
      <ul v-if="result.failed.length" class="repair-failed-list">
        <li v-for="entry in result.failed" :key="entry.filePath" class="repair-failed-item">
          <strong>{{ entry.packageId }}</strong>
          <p class="repair-mono">{{ entry.error }}</p>
        </li>
      </ul>
    </div>

    <div v-else-if="preview" class="repair-preview-body">
      <p v-if="!preview.items.length" class="repair-empty">{{ t('ingestionRepair.library.empty') }}</p>
      <template v-else>
        <div class="repair-summary-bar">
          <span>{{ t('ingestionRepair.library.summary', { repairable: preview.repairableCount, blocked: preview.blockedCount }) }}</span>
        </div>

        <ul class="repair-list">
          <li v-for="item in preview.items" :key="item.filePath" class="repair-item">
            <div class="repair-item-head">
              <div class="repair-item-title">
                <strong>{{ item.packageId }}</strong>
                <span class="repair-path">{{ item.filePath }}</span>
              </div>
              <div class="repair-badges">
                <span v-if="item.status === 'repairable'" class="repair-badge is-success">
                  {{ t('ingestionRepair.library.repairableBadge') }}
                </span>
                <span v-else-if="item.status === 'not_needed'" class="repair-badge is-neutral">
                  {{ t('ingestionRepair.library.notNeededBadge') }}
                </span>
                <span v-else-if="item.status === 'missing'" class="repair-badge is-error">
                  {{ t('ingestionRepair.library.missingFileBadge') }}
                </span>
                <span v-else class="repair-badge is-error">
                  {{ t('ingestionRepair.library.blockedBadge') }}
                </span>
                <span v-if="item.repair?.structural" class="repair-badge is-warning">
                  {{ t('ingestionRepair.library.structuralBadge') }}
                </span>
              </div>
            </div>

            <template v-if="item.status === 'repairable' && item.repair">
              <p class="repair-meta-line">
                {{ t('ingestionRepair.verified', { files: item.repair.contentCount, dependencies: item.repair.dependencyCount }) }}
              </p>
              <p v-if="item.repair.structural" class="repair-warning-text">
                {{ t('ingestionRepair.structuralNote') }}
                {{ t('ingestionRepair.dependencyReview', { count: item.repair.preservedDependencyCount, merged: item.repair.mergedDependencyCount }) }}
              </p>

              <details class="repair-details">
                <summary>{{ t('ingestionRepair.changes', { count: item.repair.changes.length }) }}</summary>
                <ul class="repair-edit-list">
                  <li v-for="(edit, idx) in visibleChanges(item.filePath, item.repair.changes)" :key="idx">
                    {{ formatEdit(edit) }}
                  </li>
                </ul>
                <UiButton
                  v-if="remainingChanges(item.filePath, item.repair.changes.length) > 0"
                  size="sm"
                  variant="ghost"
                  @click="expandChanges(item.filePath)"
                >
                  {{ t('ingestionRepair.more', { count: remainingChanges(item.filePath, item.repair.changes.length) }) }}
                </UiButton>
              </details>

              <div v-if="item.repair.missingContent.length" class="repair-missing-box">
                <p class="repair-warning-text">
                  {{ t('ingestionRepair.missingContent', { count: item.repair.missingContent.length }) }}
                </p>
                <details class="repair-details">
                  <summary>{{ t('ingestionRepair.missingDetails') }}</summary>
                  <ul class="repair-missing-files">
                    <li v-for="missingFile in item.repair.missingContent" :key="missingFile">{{ missingFile }}</li>
                  </ul>
                </details>
                <UiCheckbox
                  :model-value="acceptedIncomplete.has(item.filePath)"
                  :disabled="executing"
                  @update:model-value="toggleAcceptMissing(item.filePath, $event)"
                >
                  {{ t('ingestionRepair.library.acceptMissing') }}
                </UiCheckbox>
              </div>
            </template>

            <template v-else-if="item.failure">
              <p class="repair-blocked-reason">{{ reasonText(item.failure.code) }}</p>
              <details v-if="item.failure.detail" class="repair-details">
                <summary>{{ t('ingestionRepair.details') }}</summary>
                <p class="repair-mono">{{ item.failure.detail }}</p>
              </details>
            </template>
          </li>
        </ul>

        <p v-if="pendingAcknowledgements > 0" class="repair-ack-hint" role="status">
          {{ t('ingestionRepair.library.missingAckHint') }}
        </p>
      </template>
    </div>

    <template #footer>
      <template v-if="result">
        <UiButton variant="primary" @click="handleClose">{{ t('ingestionRepair.library.close') }}</UiButton>
      </template>
      <template v-else>
        <UiButton variant="secondary" :disabled="loading || executing" @click="handleClose">
          {{ t('common.cancel') }}
        </UiButton>
        <UiButton
          variant="primary"
          :loading="executing"
          :loading-text="t('ingestionRepair.library.executing')"
          :disabled="!canExecute"
          @click="executeRepair"
        >
          {{ t('ingestionRepair.library.execute', { count: preview?.repairableCount || 0 }) }}
        </UiButton>
      </template>
    </template>
  </UiModal>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import UiModal from '@/components/ui/UiModal.vue'
import UiButton from '@/components/ui/UiButton.vue'
import UiCheckbox from '@/components/ui/UiCheckbox.vue'
import { useNotification } from '@/composables/useNotification'

export interface MetadataEditDto {
  line: number
  column: number
  kind: string
  name?: string
}

export interface MetadataRepairPreviewDto {
  changes: MetadataEditDto[]
  dependencyCount: number
  contentCount: number
  structural: boolean
  missingContent: string[]
  preservedDependencyCount: number
  mergedDependencyCount: number
}

export interface RepairFailureDto {
  code: string
  detail: string
}

export interface LibraryRepairCandidate {
  filePath: string
  packageId: string
  sizeBytes: number
  status: 'repairable' | 'blocked' | 'not_needed' | 'missing'
  repair?: MetadataRepairPreviewDto
  failure?: RepairFailureDto
}

export interface LibraryRepairPreview {
  planId: string
  vamRoot: string
  items: LibraryRepairCandidate[]
  repairableCount: number
  blockedCount: number
  requiresAcknowledgementPaths: string[]
}

export interface LibraryRepairExecuteResult {
  repairedPaths: string[]
  repairedPackageIds: string[]
  skippedPaths: string[]
  failed: Array<{ filePath: string; packageId: string; error: string }>
  trashPaths: string[]
}

const props = defineProps<{
  open: boolean
  filePaths?: string[]
}>()

const emit = defineEmits<{
  close: []
  repaired: [result: LibraryRepairExecuteResult]
}>()

const { t } = useI18n()
const notify = useNotification()

const loading = ref(false)
const executing = ref(false)
const loadError = ref('')
const preview = ref<LibraryRepairPreview | null>(null)
const result = ref<LibraryRepairExecuteResult | null>(null)
const acceptedIncomplete = ref(new Set<string>())
const expandedEditLimits = ref<Record<string, number>>({})
const DEFAULT_EDIT_LIMIT = 8
let requestToken = 0

watch(
  () => [props.open, props.filePaths?.join('|') || ''] as const,
  ([isOpen]) => {
    if (isOpen) {
      void loadPreview()
    } else {
      requestToken += 1
      loading.value = false
      executing.value = false
      loadError.value = ''
      preview.value = null
      result.value = null
      acceptedIncomplete.value = new Set()
      expandedEditLimits.value = {}
    }
  },
  { immediate: true },
)

const pendingAcknowledgements = computed(() => {
  if (!preview.value) return 0
  return preview.value.requiresAcknowledgementPaths.filter(path => !acceptedIncomplete.value.has(path)).length
})

const canExecute = computed(() => (
  !loading.value
  && !executing.value
  && Boolean(preview.value)
  && (preview.value?.repairableCount || 0) > 0
  && pendingAcknowledgements.value === 0
))

const resultSummary = computed(() => {
  if (!result.value) return ''
  const repaired = result.value.repairedPaths.length
  const failed = result.value.failed.length
  if (repaired > 0 && failed > 0) {
    return t('ingestionRepair.library.donePartial', { repaired, failed })
  }
  if (repaired > 0) {
    return t('ingestionRepair.library.doneSummary', { count: repaired })
  }
  return t('ingestionRepair.library.doneFailedOnly', { failed })
})

async function loadPreview() {
  const token = ++requestToken
  loading.value = true
  loadError.value = ''
  preview.value = null
  result.value = null
  acceptedIncomplete.value = new Set()
  expandedEditLimits.value = {}
  try {
    const filePaths = props.filePaths?.length ? props.filePaths : undefined
    const response = await invoke<LibraryRepairPreview>('preview_library_repair', { filePaths })
    if (token !== requestToken) return
    preview.value = response
  } catch (err) {
    if (token !== requestToken) return
    loadError.value = String(err)
  } finally {
    if (token === requestToken) loading.value = false
  }
}

function toggleAcceptMissing(filePath: string, checked: boolean) {
  const next = new Set(acceptedIncomplete.value)
  if (checked) next.add(filePath)
  else next.delete(filePath)
  acceptedIncomplete.value = next
}

function visibleChanges(filePath: string, changes: MetadataEditDto[]) {
  const limit = expandedEditLimits.value[filePath] || DEFAULT_EDIT_LIMIT
  return changes.slice(0, limit)
}

function remainingChanges(filePath: string, total: number) {
  const limit = expandedEditLimits.value[filePath] || DEFAULT_EDIT_LIMIT
  return Math.max(0, total - limit)
}

function expandChanges(filePath: string) {
  expandedEditLimits.value = {
    ...expandedEditLimits.value,
    [filePath]: (expandedEditLimits.value[filePath] || DEFAULT_EDIT_LIMIT) + 30,
  }
}

function formatEdit(edit: MetadataEditDto): string {
  const actionKey = `ingestionRepair.actions.${edit.kind}`
  const action = t(actionKey, { name: edit.name || '' })
  return t('ingestionRepair.edit', { line: edit.line, column: edit.column, action })
}

function reasonText(code: string): string {
  const known = ['unchecked', 'installed', 'structure', 'dependencyConflict', 'duplicateKey', 'archive', 'metadata', 'noSafeChanges']
  return known.includes(code) ? t(`ingestionRepair.reasons.${code}`) : t('ingestionRepair.reasons.structure')
}

async function executeRepair() {
  if (!preview.value || !canExecute.value) return
  executing.value = true
  try {
    const execResult = await invoke<LibraryRepairExecuteResult>('execute_library_repair', {
      planId: preview.value.planId,
      acceptedIncompletePaths: [...acceptedIncomplete.value],
    })
    result.value = execResult
    if (execResult.repairedPaths.length > 0) {
      notify.success(t('ingestionRepair.library.doneSummary', { count: execResult.repairedPaths.length }))
      emit('repaired', execResult)
    } else if (execResult.failed.length > 0) {
      notify.error(t('ingestionRepair.library.doneFailedOnly', { failed: execResult.failed.length }))
    }
  } catch (err) {
    const msg = String(err)
    notify.error(msg === 'REPAIR_MISSING_ACKNOWLEDGEMENT' ? t('ingestionRepair.missingAcknowledgement') : msg)
  } finally {
    executing.value = false
  }
}

function handleClose() {
  if (loading.value || executing.value) return
  emit('close')
}
</script>

<style scoped>
.repair-state {
  display: flex;
  align-items: center;
  gap: var(--space-stack);
  padding: var(--space-panel) 0;
  color: var(--text-secondary);
  font-size: var(--text-base);
}

.repair-error-box {
  display: flex;
  flex-direction: column;
  gap: var(--space-stack);
  padding: var(--space-panel);
  border-radius: var(--radius-md);
  background: var(--color-error-bg);
  color: var(--color-error);
}

.repair-error-title {
  margin: 0;
  font-size: var(--text-base);
  font-weight: var(--font-semibold);
}

.repair-error-actions {
  display: flex;
  justify-content: flex-start;
}

.repair-preview-body,
.repair-result {
  display: flex;
  flex-direction: column;
  gap: var(--space-stack);
}

.repair-summary-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--space-3) var(--space-4);
  border-radius: var(--radius-md);
  background: var(--bg-input);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--font-semibold);
}

.repair-empty,
.repair-result-summary {
  margin: 0;
  color: var(--text-secondary);
  font-size: var(--text-base);
}

.repair-list,
.repair-failed-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  margin: 0;
  padding: 0;
  list-style: none;
  max-height: 440px;
  overflow-y: auto;
}

.repair-item,
.repair-failed-item {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  padding: var(--space-4);
  border-radius: var(--radius-md);
  background: var(--bg-input);
}

.repair-item-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: var(--space-stack);
}

.repair-item-title {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  min-width: 0;
  flex: 1;
}

.repair-item-title strong {
  font-size: var(--text-base);
  color: var(--text-primary);
  overflow-wrap: anywhere;
}

.repair-path {
  color: var(--text-tertiary);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  overflow-wrap: anywhere;
}

.repair-badges {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-1);
  flex-shrink: 0;
}

.repair-badge {
  display: inline-flex;
  align-items: center;
  min-height: 22px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  font-size: var(--text-xs);
  font-weight: var(--font-bold);
}

.repair-badge.is-success {
  background: var(--color-success-bg);
  color: var(--color-success);
}

.repair-badge.is-warning {
  background: var(--color-warning-bg);
  color: var(--color-warning);
}

.repair-badge.is-error {
  background: var(--color-error-bg);
  color: var(--color-error);
}

.repair-badge.is-neutral {
  background: var(--bg-control);
  color: var(--text-secondary);
}

.repair-meta-line,
.repair-blocked-reason,
.repair-warning-text,
.repair-ack-hint {
  margin: 0;
  font-size: var(--text-sm);
  line-height: var(--leading-normal);
}

.repair-meta-line {
  color: var(--text-secondary);
}

.repair-blocked-reason {
  color: var(--color-error);
}

.repair-warning-text,
.repair-ack-hint {
  color: var(--color-warning);
}

.repair-missing-box {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  padding: var(--space-3);
  border-radius: var(--radius-sm);
  background: var(--color-warning-bg);
}

.repair-details {
  font-size: var(--text-xs);
  color: var(--text-secondary);
}

.repair-edit-list,
.repair-missing-files {
  margin: var(--space-item) 0 0;
  padding-left: var(--space-4);
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-secondary);
}

.repair-mono {
  margin: var(--space-1) 0 0;
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-tertiary);
  overflow-wrap: anywhere;
}
</style>
