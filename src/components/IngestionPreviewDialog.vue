<script setup lang="ts">
import { computed, onUnmounted, reactive, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import UiModal from '@/components/ui/UiModal.vue'
import UiDetailModal from '@/components/ui/UiDetailModal.vue'
import UiButton from '@/components/ui/UiButton.vue'
import UiCheckbox from '@/components/ui/UiCheckbox.vue'
import Icon from '@/components/ui/Icon.vue'
import { formatSize } from '@/utils/bytes'
import { previewUrl } from '@/utils/resourceCache'
import { resourceColor, resourceThumbnail, resourceVersion } from '@/utils/resourcePresentation'
import type { IngestionPreview, IngestionResource } from '@/types/ingestion'

const props = defineProps<{ preview: IngestionPreview; busy?: boolean; consumed?: boolean }>()
const emit = defineEmits<{ close: []; execute: [acceptedIncompleteRepairs?: string[]]; repair: [] }>()
const { t } = useI18n()
const acceptedIncomplete = ref<string[]>([])
const changeLimits = reactive<Record<string, number>>({})
const missingAcknowledgements = computed(() => repairs.value.some(group => group.repair?.missing_content?.length && !acceptedIncomplete.value.includes(group.source)))
function acceptIncomplete(source: string, accepted: boolean) {
  acceptedIncomplete.value = accepted ? [...new Set([...acceptedIncomplete.value, source])] : acceptedIncomplete.value.filter(path => path !== source)
}
function execute() {
  if (props.busy || props.consumed || !props.preview.groups.length || missingAcknowledgements.value) return
  if (acceptedIncomplete.value.length) emit('execute', [...acceptedIncomplete.value])
  else emit('execute')
}
const repairs = computed(() => props.preview.groups.filter(group => group.repair))
const repairIssues = computed(() => props.preview.repair_issues ?? [])
const canCheckRepair = computed(() => !props.preview.repair_checked && repairIssues.value.some(issue => issue.problem.code === 'unchecked'))
function filename(path: string) { return path.split(/[\\/]/).pop() || path }
type SectionKey = 'incoming' | 'cleanup'
interface PreviewRow { path: string; destination?: string; size?: number }
interface ResourceState { loading: boolean; data?: IngestionResource; error?: string; imageFailed?: boolean }
const expanded = reactive({ incoming: true, cleanup: true })
const pages = reactive({ incoming: 1, cleanup: 1 })
const resources = ref<Record<string, ResourceState>>({})
const detailRow = ref<PreviewRow | null>(null)
const pageSize = 50
const sections = computed(() => [
  { key: 'incoming' as const, rows: props.preview.groups.filter(group => group.incoming).map(group => ({ path: group.source, destination: group.destination })) as PreviewRow[] },
  { key: 'cleanup' as const, rows: props.preview.groups.flatMap(group => group.retired.map(file => ({ path: file.path, size: file.size }))) as PreviewRow[] },
])
function pageCount(rows: PreviewRow[]) { return Math.max(1, Math.ceil(rows.length / pageSize)) }
function visible(section: { key: SectionKey; rows: PreviewRow[] }) {
  return section.rows.slice((pages[section.key] - 1) * pageSize, pages[section.key] * pageSize)
}
const visibleRows = computed(() => sections.value.flatMap(section => expanded[section.key] ? visible(section) : []))
const detail = computed(() => detailRow.value ? resources.value[detailRow.value.path] : undefined)
function name(row: PreviewRow) { return resources.value[row.path]?.data?.id || row.path.split(/[\\/]/).pop()?.replace(/\.var$/i, '') || row.path }
function types(row: PreviewRow) { return resources.value[row.path]?.data?.resource_types ?? [] }
function thumbnail(row: PreviewRow) {
  const state = resources.value[row.path]
  return state?.imageFailed ? null : previewUrl(state?.data?.thumbnail ?? null)
}
function size(row: PreviewRow) { return resources.value[row.path]?.data?.size_bytes ?? row.size }
function toggle(key: SectionKey, event: Event) { expanded[key] = (event.target as HTMLDetailsElement).open }
function openDetails(row: PreviewRow) { detailRow.value = row; schedule([row]) }
function close() { detailRow.value = null; emit('close') }

// Bound archive reads across both sections; queued rows on hidden pages do no work.
let alive = true
let active = 0
const queue: PreviewRow[] = []
function schedule(rows: PreviewRow[]) {
  for (const row of rows) {
    if (resources.value[row.path]) continue
    resources.value[row.path] = { loading: true }
    queue.push(row)
  }
  pump()
}
function pump() {
  while (alive && active < 4 && queue.length) {
    const row = queue.shift()!
    if (!visibleRows.value.some(visible => visible.path === row.path) && detailRow.value?.path !== row.path) {
      delete resources.value[row.path]
      continue
    }
    active++
    void invoke<IngestionResource>('get_ingestion_resource', { planId: props.preview.plan_id, path: row.path })
      .then(data => { if (alive) resources.value[row.path] = { loading: false, data } })
      .catch(error => { if (alive) resources.value[row.path] = { loading: false, error: String(error) } })
      .finally(() => { active--; pump() })
  }
}
function retry() {
  if (!detailRow.value) return
  delete resources.value[detailRow.value.path]
  schedule([detailRow.value])
}
watch(visibleRows, schedule, { immediate: true })
onUnmounted(() => { alive = false; queue.length = 0 })
</script>

<template>
  <UiModal
    class="ingestion-preview-modal"
    large
    :title="t('ingestion.previewTitle')"
    :description="t('ingestion.summary', { total: preview.total_files, moved: preview.move_count, retired: preview.retire_count, skipped: preview.skipped })"
    @close="close"
  >
    <div class="ingestion-preview-body">
      <div v-if="(preview.extracted_archive_count || 0) > 0" class="ingestion-archive-note" role="status">
        <Icon name="info" :size="16" />
        <span>
          {{
            (preview.nested_archive_count || 0) > 0
              ? t('ingestion.archiveExtractedNestedSummary', {
                  archives: preview.extracted_archive_count,
                  nested: preview.nested_archive_count,
                  vars: preview.extracted_var_count || 0,
                })
              : t('ingestion.archiveExtractedSummary', {
                  archives: preview.extracted_archive_count,
                  vars: preview.extracted_var_count || 0,
                })
          }}
        </span>
      </div>
      <section v-if="repairIssues.length || repairs.length" class="ingestion-repairs" :aria-label="t('ingestionRepair.title')">
        <h3 class="ingestion-section-title">{{ t('ingestionRepair.title') }}</h3>
        <p class="ingestion-muted">{{ t(repairs.length ? 'ingestionRepair.readyHelp' : 'ingestionRepair.help') }}</p>
        <UiButton v-if="canCheckRepair" class="ingestion-check-repair" variant="secondary" :disabled="busy || consumed" @click="emit('repair')">{{ t('ingestionRepair.check') }}</UiButton>
        <div v-for="issue in repairIssues" :key="issue.source" class="ingestion-repair-item">
          <strong class="ingestion-resource-name">{{ filename(issue.source) }}</strong>
          <p class="ingestion-muted">{{ t(`ingestionRepair.reasons.${issue.problem.code}`) }}</p>
          <details><summary>{{ t('ingestionRepair.details') }}</summary><p class="ingestion-diagnostic">{{ issue.problem.detail }}</p></details>
        </div>
        <div v-for="group in repairs" :key="group.source" class="ingestion-repair-item">
          <strong class="ingestion-resource-name">{{ filename(group.source) }}</strong>
          <p class="ingestion-repair-ready">{{ t('ingestionRepair.ready') }}</p>
          <p class="ingestion-muted">{{ t('ingestionRepair.verified', { files: group.repair!.content_count, dependencies: group.repair!.dependency_count }) }}</p>
          <div v-if="group.repair!.missing_content?.length" class="ingestion-missing-content">
            <p>{{ t('ingestionRepair.missingContent', { count: group.repair!.missing_content!.length }) }}</p>
            <details><summary>{{ t('ingestionRepair.missingDetails') }}</summary><p v-for="(path, index) in group.repair!.missing_content" :key="index" class="ingestion-diagnostic">{{ path }}</p></details>
            <UiCheckbox :model-value="acceptedIncomplete.includes(group.source)" :disabled="busy || consumed" @update:model-value="acceptIncomplete(group.source, $event)">{{ t('ingestionRepair.acceptMissing') }}</UiCheckbox>
          </div>
          <p v-if="group.repair!.structural" class="ingestion-muted">{{ t('ingestionRepair.structuralNote') }}</p>
          <p v-if="group.repair!.structural || group.repair!.merged_dependency_count" class="ingestion-muted ingestion-dependency-review">{{ t('ingestionRepair.dependencyReview', { count: group.repair!.preserved_dependency_count, merged: group.repair!.merged_dependency_count }) }}</p>
          <details>
            <summary>{{ t('ingestionRepair.changes', { count: group.repair!.changes.length }) }}</summary>
            <ul class="ingestion-repair-changes">
              <li v-for="(change, index) in group.repair!.changes.slice(0, changeLimits[group.source] || 50)" :key="index">{{ t('ingestionRepair.edit', { line: change.line, column: change.column, action: t(`ingestionRepair.actions.${change.kind}`, { name: change.name }) }) }}</li>
            </ul>
            <UiButton v-if="group.repair!.changes.length > (changeLimits[group.source] || 50)" class="ingestion-more-changes" size="sm" variant="ghost" @click="changeLimits[group.source] = (changeLimits[group.source] || 50) + 50">{{ t('ingestionRepair.more', { count: group.repair!.changes.length - (changeLimits[group.source] || 50) }) }}</UiButton>
          </details>
        </div>
      </section>
      <details v-for="section in sections" :key="section.key" class="ingestion-section" :class="`ingestion-${section.key}`" :open="expanded[section.key]" @toggle="toggle(section.key, $event)">
        <summary class="ingestion-section-title">{{ t(`ingestion.sections.${section.key}`) }} <span class="ingestion-section-count">{{ section.rows.length }}</span></summary>
        <div v-if="expanded[section.key]" class="ingestion-section-body">
          <p v-if="!section.rows.length" class="ingestion-muted">{{ t(`ingestion.sectionEmpty.${section.key}`) }}</p>
          <template v-else>
            <p class="ingestion-muted">{{ t(`ingestion.sectionHelp.${section.key}`) }}</p>
            <ul class="ingestion-resource-list">
              <li v-for="row in visible(section)" :key="row.path">
                <button class="ingestion-resource-open" type="button" :aria-label="t('ingestion.viewDetails', { name: name(row) })" @click="openDetails(row)">
                  <span class="ingestion-resource-thumb" :style="{ background: thumbnail(row) ? 'var(--bg-base)' : resourceThumbnail(types(row)[0]) }">
                    <img v-if="thumbnail(row)" data-resource-preview :src="thumbnail(row)!" :alt="name(row)" @error="resources[row.path].imageFailed = true" />
                    <span v-else-if="resources[row.path]?.loading" class="spinner-ring sm" aria-hidden="true" />
                    <Icon v-else name="package" :size="24" />
                  </span>
                  <span class="ingestion-resource-copy">
                    <strong class="ingestion-resource-name">{{ name(row) }}</strong>
                    <span class="ingestion-resource-meta">
                      <span v-for="type in types(row)" :key="type" class="ingestion-type" :style="{ color: resourceColor(type) }">{{ t(`resourceType.${type}`) }}</span>
                      <span v-if="resources[row.path]?.error" class="ingestion-read-error">{{ t('ingestion.resourceReadFailed') }}</span>
                      <span v-else-if="!resources[row.path]?.loading && !types(row).length">{{ t('ui.unknown') }}</span>
                      <span v-if="size(row) !== undefined">{{ formatSize(size(row)!) }}</span>
                    </span>
                    <span class="ingestion-resource-path" :title="row.destination || row.path">{{ row.destination || row.path }}</span>
                  </span>
                  <Icon name="chevron-right" class="ingestion-resource-chevron" :size="16" />
                </button>
              </li>
            </ul>
            <nav v-if="pageCount(section.rows) > 1" class="ingestion-pagination" :aria-label="t(`ingestion.sections.${section.key}`)">
              <span class="ingestion-pagination-total">{{ t('ingestion.sectionTotal', { count: section.rows.length }) }}</span>
              <UiButton size="sm" variant="ghost" icon="chevron-left" icon-only :aria-label="t('common.back')" :disabled="pages[section.key] === 1" @click="pages[section.key]--" />
              <span>{{ pages[section.key] }} / {{ pageCount(section.rows) }}</span>
              <UiButton size="sm" variant="ghost" icon="chevron-right" icon-only :aria-label="t('common.next')" :disabled="pages[section.key] === pageCount(section.rows)" @click="pages[section.key]++" />
            </nav>
          </template>
        </div>
      </details>
      <details v-if="preview.warnings.length" class="ingestion-warnings">
        <summary>{{ t('ingestion.warnings', { count: preview.warnings.length }) }}</summary>
        <p v-for="(warning, index) in preview.warnings" :key="index" class="ingestion-diagnostic">{{ warning }}</p>
      </details>
    </div>
    <template #footer>
      <UiButton autofocus @click="close" variant="secondary">{{ t('common.cancel') }}</UiButton>
      <UiButton :disabled="busy || consumed || !preview.groups.length || missingAcknowledgements" @click="execute" variant="primary">{{ t(repairs.length ? 'ingestionRepair.execute' : 'ingestion.execute') }}</UiButton>
    </template>
  </UiModal>

  <UiDetailModal v-if="detailRow" class="ingestion-resource-detail" :label="name(detailRow)" :content-key="detailRow.path" :fallback-image="thumbnail(detailRow)" @close="detailRow = null">
    <div class="ingestion-detail-copy">
      <h2 class="ingestion-detail-title">{{ detail?.data?.name || name(detailRow) }}</h2>
      <p class="ingestion-muted">{{ name(detailRow) }}</p>
      <div v-if="types(detailRow).length" class="ingestion-resource-meta">
        <span v-for="type in types(detailRow)" :key="type" class="ingestion-type" :style="{ color: resourceColor(type) }">{{ t(`resourceType.${type}`) }}</span>
      </div>
      <p v-if="detail?.loading" class="ingestion-detail-loading" role="status"><span class="spinner-ring sm" aria-hidden="true" />{{ t('ingestion.resourceLoading') }}</p>
      <template v-if="detail?.data">
        <dl class="ingestion-detail-metadata">
          <div><dt>{{ t('ingestion.detailCreator') }}</dt><dd>{{ detail.data.creator }}</dd></div>
          <div><dt>{{ t('ingestion.detailVersion') }}</dt><dd>{{ resourceVersion(detail.data) }}</dd></div>
          <div><dt>{{ t('ingestion.detailSize') }}</dt><dd>{{ formatSize(detail.data.size_bytes) }}</dd></div>
          <div><dt>{{ t('ingestion.detailContents') }}</dt><dd>{{ detail.data.content_count }}</dd></div>
        </dl>
        <p v-if="detail.data.description" class="ingestion-detail-description">{{ detail.data.description }}</p>
        <details v-if="detail.data.dependencies.length">
          <summary>{{ t('ingestion.detailDependencies', { count: detail.data.dependencies.length }) }}</summary>
          <p v-for="dependency in detail.data.dependencies" :key="dependency" class="ingestion-diagnostic">{{ dependency }}</p>
        </details>
      </template>
      <dl class="ingestion-detail-paths">
        <div><dt>{{ t('ingestion.detailSource') }}</dt><dd>{{ detailRow.path }}</dd></div>
        <div v-if="detailRow.destination"><dt>{{ t('ingestion.detailDestination') }}</dt><dd>{{ detailRow.destination }}</dd></div>
        <div v-else><dt>{{ t('ingestion.action') }}</dt><dd>{{ t('ingestion.retireAction') }}</dd></div>
      </dl>
      <div v-if="detail?.error || detail?.data?.thumbnail_error" class="ingestion-detail-error">
        <p>{{ t(detail.error ? 'ingestion.resourceReadFailed' : 'ingestion.thumbnailFailed') }}</p>
        <details><summary>{{ t('cleanup.errorDetails') }}</summary><p class="ingestion-diagnostic">{{ detail.error || detail.data?.thumbnail_error }}</p></details>
        <UiButton size="sm" variant="secondary" @click="retry">{{ t('cleanup.checkAgain') }}</UiButton>
      </div>
    </div>
  </UiDetailModal>
</template>

<style scoped>
.ingestion-more-changes { margin-top: var(--space-item); }
.ingestion-missing-content { display: flex; flex-direction: column; gap: var(--space-item); padding: var(--space-stack); background: var(--color-warning-bg); color: var(--color-warning); border-radius: var(--radius-control); font-size: var(--text-sm); }
.ingestion-repairs { display: flex; flex-direction: column; align-items: flex-start; gap: var(--space-stack); padding: var(--space-panel); border-radius: var(--radius-lg); background: var(--bg-elevated); }
.ingestion-repair-item { display: flex; flex-direction: column; gap: var(--space-item); width: 100%; min-width: 0; }
.ingestion-repair-ready { color: var(--color-success); font-size: var(--text-sm); }
.ingestion-repair-changes { padding-left: var(--space-panel); font-size: var(--text-sm); color: var(--text-secondary); }
:global(.ingestion-preview-modal.ui-modal) { display: flex; flex-direction: column; height: 640px; overflow: hidden; }
:global(.ingestion-preview-modal .ui-modal-header),
:global(.ingestion-preview-modal .ui-modal-description),
:global(.ingestion-preview-modal .ui-modal-footer) { flex-shrink: 0; }
:global(.ingestion-preview-modal .ui-modal-body) { flex: 1; min-height: 0; overflow: auto; scrollbar-gutter: stable; }
.ingestion-preview-body { display: flex; flex-direction: column; gap: var(--space-stack); }
.ingestion-archive-note { display: flex; align-items: center; gap: var(--space-item); padding: var(--space-stack) var(--space-4); border-radius: var(--radius-control); background: var(--color-info-bg); color: var(--color-info); font-size: var(--text-sm); line-height: var(--leading-relaxed); }
.ingestion-section-title { font-size: var(--text-md); font-weight: var(--font-semibold); }
.ingestion-section-count { margin-left: var(--space-item); color: var(--text-tertiary); font-weight: var(--font-normal); }
.ingestion-section-body { display: flex; flex-direction: column; gap: var(--space-item); padding-top: var(--space-item); }
.ingestion-muted { color: var(--text-secondary); font-size: var(--text-sm); line-height: var(--leading-relaxed); }
.ingestion-resource-list { list-style: none; margin: 0; padding: 0; }
.ingestion-resource-open { display: flex; align-items: center; gap: var(--space-stack); width: 100%; padding: var(--space-stack) var(--space-item); border: none; border-radius: var(--radius-control); background: transparent; color: var(--text-primary); text-align: left; cursor: pointer; }
.ingestion-resource-open:hover { background: var(--bg-ghost-hover); }
.ingestion-resource-thumb { position: relative; display: grid; place-items: center; flex-shrink: 0; width: calc(var(--control-h-md) * 2); aspect-ratio: var(--resource-card-ratio); border-radius: var(--radius-xs); overflow: hidden; color: var(--text-tertiary); }
.ingestion-resource-thumb img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: contain; }
.ingestion-resource-copy { display: flex; flex: 1; flex-direction: column; gap: var(--space-1); min-width: 0; }
.ingestion-resource-name { font-size: var(--text-base); font-weight: var(--font-semibold); overflow-wrap: anywhere; }
.ingestion-resource-meta { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-item); font-size: var(--text-sm); color: var(--text-secondary); }
.ingestion-type { display: inline-flex; align-items: center; min-height: 22px; padding: 0 var(--space-item); border-radius: var(--radius-full); background: var(--bg-input); font-size: var(--text-xs); }
.ingestion-resource-path { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--text-tertiary); font-size: var(--text-xs); font-family: var(--font-mono); }
.ingestion-resource-chevron { flex-shrink: 0; color: var(--text-tertiary); }
.ingestion-read-error, .ingestion-detail-error { color: var(--color-warning); }
.ingestion-pagination { display: flex; align-items: center; gap: var(--space-item); font-size: var(--text-sm); }
.ingestion-pagination-total { margin-right: auto; color: var(--text-secondary); }
.ingestion-diagnostic { margin-top: var(--space-item); font-family: var(--font-mono); font-size: var(--text-sm); overflow-wrap: anywhere; white-space: pre-wrap; }
.ingestion-detail-copy { display: flex; flex-direction: column; gap: var(--space-stack); }
.ingestion-detail-title { font-size: var(--text-2xl); font-weight: var(--font-heavy); overflow-wrap: anywhere; }
.ingestion-detail-loading { display: flex; align-items: center; gap: var(--space-item); font-size: var(--text-sm); color: var(--text-secondary); }
.ingestion-detail-metadata { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--space-stack); font-size: var(--text-sm); }
.ingestion-detail-metadata dt, .ingestion-detail-paths dt { color: var(--text-tertiary); margin-bottom: var(--space-1); }
.ingestion-detail-paths { display: flex; flex-direction: column; gap: var(--space-stack); font-size: var(--text-sm); }
.ingestion-detail-paths dd { font-family: var(--font-mono); overflow-wrap: anywhere; }
.ingestion-detail-description { font-size: var(--text-base); line-height: var(--leading-relaxed); white-space: pre-wrap; }
.ingestion-detail-error { display: flex; flex-direction: column; align-items: flex-start; gap: var(--space-item); font-size: var(--text-sm); }
</style>
