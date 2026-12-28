<script setup lang="ts">
import { useRouter } from 'vue-router'
import UiButton from '@/components/ui/UiButton.vue'
import Icon from '@/components/ui/Icon.vue'
import LibraryRepairModal from '@/components/LibraryRepairModal.vue'

import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { useNotification } from '@/composables/useNotification'

const props = defineProps<{
  missing: number
  corrupted: number
  duplicates: number
  missingList: Array<{ depends_on_id: string; package_id: string }>
  corruptedList: Array<{ package_id: string; file_path?: string; error: string }>
}>()

const { t } = useI18n()
const notify = useNotification()

const showMissing = ref(false)
const showCorrupted = ref(false)
const emit = defineEmits<{ repaired: [] }>()
const repairOpen = ref(false)
const repairFilePaths = ref<string[] | undefined>(undefined)

function openRepairAll() {
  const paths = props.corruptedList.map(item => item.file_path).filter((p): p is string => Boolean(p))
  repairFilePaths.value = paths.length ? paths : undefined
  repairOpen.value = true
}

function openRepairSingle(filePath?: string) {
  repairFilePaths.value = filePath ? [filePath] : undefined
  repairOpen.value = true
}

function handleRepaired() {
  emit('repaired')
}

const totalIssues = computed(() => props.missing + props.corrupted + props.duplicates)

async function copyId(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    notify.success(t('dashboard.idCopied'))
  } catch (e) {
    notify.error(String(e), t('common.error'))
  }
}

const router = useRouter()
const mostMissing = computed(() => { const counts = new Map<string, number>(); for (const dependency of props.missingList) counts.set(dependency.depends_on_id, (counts.get(dependency.depends_on_id) || 0) + 1); return [...counts].sort((a,b) => b[1] - a[1]).slice(0,5) })
</script><template>
  <div class="health-status">
    <p v-if="!totalIssues" class="health-ok">
      <Icon name="check" :size="16" />
      {{ t('dashboard.noIssuesFound') }}
    </p>
    <div class="health-row">
      <span class="health-dot warning" aria-hidden="true" />
      <button
        class="health-label"
        type="button"
        :aria-expanded="showMissing"
        @click="showMissing = !showMissing"
      >
        <strong>{{ t('ui.missingDependencies') }}</strong>
        <small>{{ t('dashboard.missingDependency', { count: missing }) }}</small>
      </button>
      <div class="health-actions">
        <UiButton
          variant="primary"
          size="sm"
          :disabled="!missing"
          @click="router.push('/dependency-completion')"
        >
          {{ t('ui.allDependencies') }}
        </UiButton>
      </div>
    </div>
    <div v-if="showMissing" class="health-detail">
      <div v-for="(dep, i) in missingList" :key="i" class="dep-row">
        <span :title="dep.depends_on_id">{{ dep.depends_on_id }}</span>
        <UiButton
          icon="copy"
          icon-only
          variant="ghost"
          size="sm"
          :aria-label="t('dashboard.copyId')"
          @click="copyId(dep.depends_on_id)"
        />
      </div>
    </div>
    <div class="health-row">
      <span class="health-dot error" aria-hidden="true" />
      <div class="health-label">
        <strong>{{ t('ui.corruption') }}</strong>
        <small>{{ t('dashboard.corruptedPackageCount', { count: corrupted }) }}</small>
      </div>
      <div class="health-actions">
        <UiButton
          variant="secondary"
          size="sm"
          :disabled="!corrupted"
          @click="openRepairAll"
        >
          {{ t('ingestionRepair.check') }}
        </UiButton>
        <UiButton
          variant="ghost"
          size="sm"
          :aria-expanded="showCorrupted"
          @click="showCorrupted = !showCorrupted"
        >
          {{ t('ui.inspect') }}
        </UiButton>
        <UiButton
          variant="ghost"
          size="sm"
          :disabled="!corrupted"
          @click="router.push({ path: '/cleanup', query: { issue: 'damaged' } })"
        >
          {{ t('cleanup.issues.cleanUp') }}
        </UiButton>
      </div>
    </div>
    <div v-if="showCorrupted" class="health-detail">
      <div v-for="pkg in corruptedList" :key="pkg.file_path || pkg.package_id" class="corrupted-row">
        <div class="corrupted-row-head">
          <strong>{{ pkg.package_id }}</strong>
          <UiButton
            v-if="pkg.file_path"
            variant="ghost"
            size="sm"
            @click="openRepairSingle(pkg.file_path)"
          >
            {{ t('ingestionRepair.check') }}
          </UiButton>
        </div>
        <p>{{ pkg.error }}</p>
      </div>
      <p v-if="!corruptedList.length">{{ t('ui.noData') }}</p>
    </div>
    <div class="health-row">
      <span class="health-dot info" aria-hidden="true" />
      <div class="health-label">
        <strong>{{ t('ui.duplicates') }}</strong>
        <small>{{ t('dashboard.duplicateResource', { count: duplicates }) }}</small>
      </div>
      <div class="health-actions">
        <UiButton variant="secondary" size="sm" @click="router.push('/deduplication')">
          {{ t('sidebar.deduplication') }}
        </UiButton>
      </div>
    </div>
    <section v-if="mostMissing.length" class="missing-list">
      <h3>{{ t('ui.missingMany') }}</h3>
      <div v-for="[id, count] in mostMissing" :key="id" class="dep-row">
        <span :title="id">{{ id }}</span>
        <small>{{ t('ui.usedByCount', { count }) }}</small>
        <UiButton
          icon="copy"
          icon-only
          variant="ghost"
          size="sm"
          :aria-label="t('dashboard.copyId')"
          @click="copyId(id)"
        />
      </div>
    </section>
    <LibraryRepairModal
      :open="repairOpen"
      :file-paths="repairFilePaths"
      @close="repairOpen = false"
      @repaired="handleRepaired"
    />
  </div>
</template><style scoped>
.health-status {
  display: flex;
  flex-direction: column;
}
.health-ok {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  color: var(--color-success);
  font-size: var(--text-sm);
  margin-bottom: var(--space-2);
}
.health-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-2) var(--space-3);
  min-height: 48px;
  padding: var(--space-2) 0;
  box-sizing: border-box;
  border-top: 1px solid var(--border-subtle);
}
.health-row:first-of-type {
  border-top: none;
  padding-top: 0;
}
.health-dot {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
  border-radius: var(--radius-full);
}
.health-dot.warning {
  background: var(--color-warning);
}
.health-dot.error {
  background: var(--color-error);
}
.health-dot.info {
  background: var(--color-info);
}
.health-actions {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-1);
  margin-left: auto;
}
.health-label {
  display: flex;
  flex-direction: column;
  flex: 1 1 110px;
  min-width: 0;
  gap: 2px;
  text-align: left;
  border-radius: var(--radius-xs);
}
button.health-label:hover strong {
  color: var(--accent-primary-hover);
}
.health-label strong {
  font-size: var(--text-base);
  font-weight: var(--font-medium);
  color: var(--text-primary);
}
.health-label small {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
  font-variant-numeric: tabular-nums;
}
.health-detail {
  padding: var(--space-2) var(--space-3);
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  font-size: var(--text-sm);
}
.corrupted-row {
  margin-bottom: var(--space-2);
  overflow-wrap: anywhere;
}
.corrupted-row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-item);
}
.corrupted-row p {
  color: var(--color-error);
}
.missing-list {
  margin-top: var(--space-2);
  padding-top: var(--space-4);
  border-top: 1px solid var(--divider);
}
.missing-list h3 {
  font-size: var(--text-base);
  margin: 0 0 var(--space-2);
}
.dep-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
  min-height: 32px;
  font-size: var(--text-xs);
  color: var(--text-secondary);
}
.dep-row > span {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.dep-row small {
  flex-shrink: 0;
  color: var(--text-tertiary);
}
</style>