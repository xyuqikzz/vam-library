<template>
  <div class="cleanup-toolbar obsidian-surface" aria-live="polite">
    <div class="selection-actions">
      <UiButton
        :disabled="!pageIds.length || unavailable"
        @click="store.select(pageIds)"
        variant="secondary"
      >
        {{ t('cleanup.selectPage') }}
      </UiButton>
      <span>
        {{
          t(store.selected.size ? 'cleanup.selectionCount' : 'cleanup.selectHint', {
            count: store.selected.size,
          })
        }}
      </span>
      <span v-if="hidden" class="hidden-selection">
        {{ t('cleanup.hiddenSelection', { count: hidden }) }}
      </span>
      <UiButton
        v-if="store.selected.size"
        :disabled="busy"
        @click="store.clear"
        variant="ghost"
      >
        {{ t('cleanup.clear') }}
      </UiButton>
    </div>
    <div class="selection-actions main-actions">
      <UiButton
        ref="moreButton"
        icon="more"
        aria-haspopup="menu"
        :aria-expanded="moreOpen"
        @click="moreOpen = !moreOpen"
        variant="secondary"
      >
        {{ t('cleanup.more') }}
      </UiButton>
      <UiMenu
        v-model:open="moreOpen"
        :anchor="moreButton?.element"
        :items="moreItems"
        :label="t('cleanup.more')"
        placement="bottom-end"
        @select="runMore($event.value)"
      />
      <UiButton
        :disabled="unavailable || !store.selected.size"
        @click="store.openPreview([...store.selected])"
        variant="primary"
      >
        {{ t('cleanup.preview') }}
      </UiButton>
    </div>
    <CleanupPreviewDialog
      v-if="store.previewIds"
      :package-ids="store.previewIds"
      :packages="library.packages"
      :broken-info-ids="brokenInfo"
      @close="store.closePreview()"
      @completed="completed"
    />
    <UiModal
      v-if="batchTagOpen"
      :title="t('cleanup.batchTagTitle')"
      :description="t('cleanup.batchTagDescription', { count: store.selected.size })"
      :close-disabled="batchTagSaving"
      @close="closeBatchTagModal"
    >
      <div class="batch-tag-body">
        <div class="batch-tag-section">
          <label class="batch-tag-label" for="cleanup-batch-tag-input">{{ t('cleanup.batchTagAdd') }}</label>
          <UiInput
            id="cleanup-batch-tag-input"
            v-model="batchAddInput"
            size="md"
            maxlength="240"
            :placeholder="t('cleanup.batchTagAddPlaceholder')"
            :disabled="batchTagSaving"
          />
          <div v-if="allKnownTags.length" class="batch-tag-suggestions">
            <span class="batch-tag-sublabel">{{ t('cleanup.batchTagExisting') }}</span>
            <div class="chip-row">
              <UiChip
                v-for="tag in allKnownTags"
                :key="`add-${tag}`"
                :selected="batchQuickAddTags.has(tag)"
                :disabled="batchTagSaving"
                @click="toggleBatchQuickAdd(tag)"
              >
                + {{ tag }}
              </UiChip>
            </div>
          </div>
        </div>
        <div v-if="selectedPackagesExistingTags.length" class="batch-tag-section">
          <span class="batch-tag-label">{{ t('cleanup.batchTagRemove') }}</span>
          <div class="chip-row">
            <UiChip
              v-for="tag in selectedPackagesExistingTags"
              :key="`remove-${tag}`"
              :selected="batchRemoveTags.has(tag)"
              :disabled="batchTagSaving"
              @click="toggleBatchRemove(tag)"
            >
              − {{ tag }}
            </UiChip>
          </div>
        </div>
      </div>
      <template #footer>
        <UiButton variant="secondary" :disabled="batchTagSaving" @click="closeBatchTagModal">
          {{ t('common.cancel') }}
        </UiButton>
        <UiButton
          variant="primary"
          :loading="batchTagSaving"
          :disabled="batchTagSaving || (!plannedAddTags.length && !batchRemoveTags.size)"
          @click="submitBatchTags"
        >
          {{ t('cleanup.batchTagSubmit') }}
        </UiButton>
      </template>
    </UiModal>
    <ShareModal
      :visible="batchShareOpen"
      :package-ids="[...store.selected]"
      @close="batchShareOpen = false"
    />
  </div>
</template>
<script setup lang="ts">
import UiButton from '@/components/ui/UiButton.vue'
import UiMenu, { type MenuItem } from '@/components/ui/UiMenu.vue'
import UiModal from '@/components/ui/UiModal.vue'
import UiInput from '@/components/ui/UiInput.vue'
import UiChip from '@/components/ui/UiChip.vue'
import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import { useCleanupStore } from '@/stores/cleanup'
import { useLocalLibraryStore } from '@/stores/localLibrary'
import { useAppStore } from '@/stores/app'
import { useNotification } from '@/composables/useNotification'
import { hiddenSelectionCount } from '@/utils/cleanupSelection'
import { brokenInfoIds } from '@/utils/cleanupIssues'
import CleanupPreviewDialog from './CleanupPreviewDialog.vue'
import ShareModal from '@/components/ShareModal.vue'
import type { PackageDisplayItem } from '@/types/package'
import type { CleanupBatch } from '@/types/cleanup'

interface BatchTagUpdateResult {
  updatedPackageIds: string[]
  skippedPackageIds: string[]
  allTags: string[]
}

const props = withDefaults(
  defineProps<{ packages: PackageDisplayItem[]; pageIds: string[]; availableTags?: string[] }>(),
  { availableTags: () => [] },
)
const store = useCleanupStore()
const library = useLocalLibraryStore()
const app = useAppStore()
const notify = useNotification()
const { t } = useI18n()
const busy = ref(false)
const moreOpen = ref(false)
const batchTagOpen = ref(false)
const batchShareOpen = ref(false)
const batchTagSaving = ref(false)
const batchAddInput = ref('')
const batchQuickAddTags = ref(new Set<string>())
const batchRemoveTags = ref(new Set<string>())
// Packages whose info could not be read, labelled in the preview as well.
const brokenInfo = computed(() => [...brokenInfoIds(library.corruptedPackages ?? [], store.health)])
const moreButton = ref<InstanceType<typeof UiButton> | null>(null)
const unavailable = computed(
  () => busy.value || store.loading || app.isScanning || !app.vamRootPath,
)
const hidden = computed(() =>
  hiddenSelectionCount(
    store.selected,
    props.packages.map((p) => p.id),
  ),
)
const allKnownTags = computed(() => {
  const tagSet = new Set<string>(props.availableTags || [])
  for (const pkg of library.packages) {
    for (const tag of pkg.tags || []) {
      if (tag) tagSet.add(tag)
    }
  }
  return [...tagSet].sort((a, b) => a.localeCompare(b))
})
const selectedPackagesExistingTags = computed(() => {
  const tagSet = new Set<string>()
  for (const pkg of library.packages) {
    if (!store.selected.has(pkg.id.toLowerCase())) continue
    for (const tag of pkg.tags || []) {
      if (tag) tagSet.add(tag)
    }
  }
  return [...tagSet].sort((a, b) => a.localeCompare(b))
})
const plannedAddTags = computed(() => {
  const parsed = batchAddInput.value
    .split(/[,，\n]+/)
    .map(item => item.trim())
    .filter(Boolean)
  return [...new Set([...parsed, ...batchQuickAddTags.value])]
})
const moreItems = computed<MenuItem[]>(() => {
  const noSelection = unavailable.value || !store.selected.size
  return [
    { value: 'selectAll', label: t('cleanup.selectAll'), disabled: !props.packages.length || unavailable.value },
    { value: 'sep', label: '', separator: true },
    { value: 'pending', label: t('cleanup.mark'), disabled: noSelection },
    { value: 'protect', label: t('cleanup.protect'), disabled: noSelection },
    { value: 'unmark', label: t('cleanup.unmark'), disabled: noSelection },
    { value: 'sep-tag', label: '', separator: true },
    { value: 'batchTag', label: t('cleanup.batchTag'), disabled: noSelection },
    { value: 'shareSelected', label: t('cleanup.shareSelected'), disabled: noSelection },
  ]
})
function runMore(action: string) {
  if (action === 'selectAll') selectAll()
  else if (action === 'pending' || action === 'protect' || action === 'unmark') void update(action)
  else if (action === 'batchTag') openBatchTagModal()
  else if (action === 'shareSelected') batchShareOpen.value = true
}
function openBatchTagModal() {
  if (unavailable.value || !store.selected.size) return
  batchAddInput.value = ''
  batchQuickAddTags.value = new Set()
  batchRemoveTags.value = new Set()
  batchTagOpen.value = true
}
function closeBatchTagModal() {
  if (batchTagSaving.value) return
  batchTagOpen.value = false
}
function toggleBatchQuickAdd(tag: string) {
  const next = new Set(batchQuickAddTags.value)
  if (next.has(tag)) next.delete(tag)
  else next.add(tag)
  batchQuickAddTags.value = next
}
function toggleBatchRemove(tag: string) {
  const next = new Set(batchRemoveTags.value)
  if (next.has(tag)) next.delete(tag)
  else next.add(tag)
  batchRemoveTags.value = next
}
async function submitBatchTags() {
  const addTags = plannedAddTags.value
  const removeTags = [...batchRemoveTags.value]
  if (!addTags.length && !removeTags.length) {
    notify.warning(t('cleanup.batchTagEmpty'))
    return
  }
  batchTagSaving.value = true
  try {
    const result = await invoke<BatchTagUpdateResult>('batch_update_package_tags', {
      packageIds: [...store.selected],
      addTags,
      removeTags,
    })
    batchTagOpen.value = false
    const skippedSuffix = result.skippedPackageIds.length
      ? t('cleanup.batchTagSkipped', { count: result.skippedPackageIds.length })
      : ''
    notify.success(`${t('cleanup.batchTagSuccess', { count: result.updatedPackageIds.length })}${skippedSuffix}`)
    await library.refreshAll('refreshing')
  } catch (e) {
    notify.error(t('cleanup.batchTagFailed', { error: String(e) }))
  } finally {
    batchTagSaving.value = false
  }
}
function selectAll() {
  store.select(props.packages.map((p) => p.id))
}
async function update(action: 'pending' | 'protect' | 'unmark') {
  if (unavailable.value) return
  busy.value = true
  try {
    await store.update(action)
    notify.success(t('cleanup.updated'))
  } catch (e) {
    notify.error(String(e))
  } finally {
    busy.value = false
  }
}
async function completed(batch: CleanupBatch) {
  if (batch.status === 'completed') store.clear()
  try {
    await Promise.all([store.load(), library.refreshAll('refreshing'), store.loadHealth()])
  } catch (e) {
    notify.error(String(e))
  }
}
</script>
<style scoped>
.cleanup-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--space-item);
  padding: var(--space-stack) var(--space-4);
  border-radius: var(--radius-panel);
  flex-shrink: 0;
}
.selection-actions {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex-wrap: wrap;
  min-width: 0;
}
.selection-actions span {
  font-size: var(--text-sm);
  color: var(--text-secondary);
}
.selection-actions .hidden-selection {
  color: var(--text-tertiary);
}
.main-actions {
  margin-left: auto;
}
.batch-tag-body {
  display: flex;
  flex-direction: column;
  gap: var(--space-section);
}
.batch-tag-section {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
}
.batch-tag-label {
  color: var(--text-primary);
  font-size: var(--text-sm);
  font-weight: var(--font-semibold);
}
.batch-tag-suggestions {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  margin-top: var(--space-1);
}
.batch-tag-sublabel {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}
</style>
