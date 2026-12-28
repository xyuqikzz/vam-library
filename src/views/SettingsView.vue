<template>
  <div class="settings-view animate-fadeIn b2-page">
    <PageHeader :title="$t('sidebar.settings')"></PageHeader>
    <div ref="scrollBodyRef" class="b2-page-body is-form">
      <div class="settings-layout">
        <aside class="settings-nav-rail" :aria-label="$t('sidebar.settings')">
          <nav class="settings-nav-card">
            <button
              v-for="item in settingsNavItems"
              :key="item.id"
              type="button"
              :class="['settings-nav-item', { active: activeSection === item.id }]"
              :aria-current="activeSection === item.id ? 'location' : undefined"
              @click="scrollToSection(item.id)"
            >
              <span class="settings-nav-badge" :class="`tone-${item.tone}`" aria-hidden="true">
                <Icon :name="item.icon" :size="14" />
              </span>
              <span class="truncate">{{ $t(item.labelKey) }}</span>
            </button>
          </nav>
        </aside>

        <!-- 右侧分组设置流 -->
        <div class="settings-sections">
          <section id="settings-general" v-scroll-reveal class="settings-section">
            <GlassPanel :title="$t('settings.general')">
        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.vamDirectory') }}</h4>
            <p class="setting-description">{{ $t('settings.vamDirectoryDesc') }}</p>
          </div>
          <div class="setting-control path-control">
            <div class="path-display">
              <Icon :size="14" name="outline-45" />
              <span class="path-text truncate">
                {{ vamRootPath || $t('settings.notConfigured') }}
              </span>
            </div>
            <UiButton @click="browseDirectory" variant="secondary">
              {{ $t('settings.browse') }}
            </UiButton>
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.autoScan') }}</h4>
            <p class="setting-description">{{ $t('settings.autoScanDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiSwitch
              :model-value="appStore.autoScan"
              :label="$t('settings.autoScan')"
              @update:model-value="toggleAutoScan"
            />
          </div>
        </div>
      </GlassPanel>

      <GlassPanel :title="$t('settings.vamInstances')">
        <div class="instance-list">
          <p v-if="vamInstances.length === 0" class="instance-empty">
            {{ $t('settings.noInstances') }}
          </p>
          <div
            v-for="instance in vamInstances"
            :key="instance.id"
            :class="['instance-row', { active: activeInstanceId === instance.id }]"
          >
            <button
              class="instance-main"
              type="button"
              :aria-pressed="activeInstanceId === instance.id"
              @click="switchInstance(instance.id)"
            >
              <span class="instance-indicator" aria-hidden="true" />
              <span class="instance-text">
                <span class="instance-name">{{ instance.name }}</span>
                <span class="instance-path truncate">{{ instance.rootPath }}</span>
              </span>
            </button>
            <UiButton
              class="instance-delete"
              type="button"
              size="sm"
              :title="$t('settings.deleteInstance')"
              @click="deleteInstance(instance.id)"
              variant="ghost"
              icon-only
              :aria-label="$t('settings.deleteInstance')"
            >
              <Icon :size="14" name="outline-46" />
            </UiButton>
          </div>
        </div>

        <div class="setting-divider" />

        <div class="instance-add-row">
          <UiInput
            v-model="newInstanceName"
            class="setting-input instance-name-input"
            size="md"
            :placeholder="$t('settings.instanceNamePlaceholder')"
          />
          <UiButton
            :disabled="!canAddCurrentInstance"
            @click="addCurrentInstance"
            variant="secondary"
          >
            {{ $t('settings.addCurrentInstance') }}
          </UiButton>
        </div>
        <p v-if="isCurrentPathDuplicated" class="instance-tip">
          {{ $t('settings.duplicateInstancePath') }}
        </p>
      </GlassPanel>
          </section>

          <section id="settings-download" v-scroll-reveal="{ delay: 30 }" class="settings-section">
      <SceneBrowserModPanel />

      <GlassPanel :title="$t('settings.downloadSettings')">
        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.maxConcurrentDownloads') }}</h4>
            <p class="setting-description">{{ $t('settings.maxConcurrentDownloadsDesc') }}</p>
          </div>
          <div class="setting-control">
            <div class="stepper-control">
              <UiButton
                type="button"
                class="stepper-btn"
                :disabled="maxConcurrentDownloads <= 1"
                @click="changeMaxConcurrentDownloads(-1)"
                variant="ghost"
              >
                -
              </UiButton>
              <UiInput
                type="number"
                size="md"
                class="setting-input stepper-input"
                v-model.number="maxConcurrentDownloads"
                min="1"
                max="5"
                @blur="saveDownloadSettings"
                @change="saveDownloadSettings"
              />
              <UiButton
                type="button"
                class="stepper-btn"
                :disabled="maxConcurrentDownloads >= 5"
                @click="changeMaxConcurrentDownloads(1)"
                variant="ghost"
              >
                +
              </UiButton>
            </div>
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.speedLimit') }}</h4>
            <p class="setting-description">{{ $t('settings.speedLimitDesc') }}</p>
          </div>
          <div class="setting-control speed-limit-control">
            <UiInput
              type="number"
              size="md"
              class="setting-input"
              v-model.number="speedLimitKb"
              min="0"
              step="100"
              @change="saveDownloadSettings"
            />
            <span class="unit-label">{{ $t('settings.speedLimitUnit') }}</span>
          </div>
        </div>

        <template v-if="showLegacyManagedSettings">
          <div class="setting-divider" />

          <div class="setting-row">
            <div class="setting-info">
              <h4 class="setting-label">{{ $t('settings.downloadTargetPolicy') }}</h4>
              <p class="setting-description">{{ $t('settings.downloadTargetPolicyDesc') }}</p>
            </div>
            <div class="setting-control">
              <UiSelect
                v-model="downloadTargetPolicy"
                class="setting-select"
                :aria-label="$t('settings.downloadTargetPolicy')"
                :options="[
                  { value: 'auto', label: $t('settings.policyAuto') },
                  { value: 'real_addon', label: $t('settings.policyRealAddon') },
                  { value: 'managed_library', label: $t('settings.policyManagedLibrary') },
                ]"
                @change="saveDownloadSettings"
              />
            </div>
          </div>

          <div class="setting-divider" />

          <div class="setting-row">
            <div class="setting-info">
              <h4 class="setting-label">{{ $t('settings.downloadAfterAction') }}</h4>
              <p class="setting-description">{{ $t('settings.downloadAfterActionDesc') }}</p>
            </div>
            <div class="setting-control">
              <UiSelect
                v-model="downloadAfterAction"
                class="setting-select"
                :aria-label="$t('settings.downloadAfterAction')"
                :options="[
                  { value: 'library_only', label: $t('settings.afterLibraryOnly') },
                  { value: 'add_to_active_plan', label: $t('settings.afterAddToActivePlan') },
                  { value: 'add_and_apply', label: $t('settings.afterAddAndApply') },
                ]"
                @change="saveDownloadSettings"
              />
            </div>
          </div>
        </template>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.currentDownloadTarget') }}</h4>
            <p class="setting-description">
              {{ installContext?.downloadTargetDir || $t('settings.notConfigured') }}
            </p>
          </div>
        </div>
      </GlassPanel>
          </section>

          <section id="settings-hub" v-scroll-reveal="{ delay: 60 }" class="settings-section">
      <GlassPanel :title="$t('settings.hubLogin')">
        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.hubCookie') }}</h4>
            <p class="setting-description" :class="hubStatusTone">
              {{ hubStatusText }}
            </p>
          </div>
        </div>
        <UiInput
          v-model="hubCookieDraft"
          class="cookie-input"
          :placeholder="$t('settings.hubCookiePlaceholder')"
          multiline
        />
        <div class="hub-actions">
          <UiButton :disabled="isVerifyingHub" @click="saveHubCookie" variant="secondary">
            {{ $t('settings.saveHubCookie') }}
          </UiButton>
          <UiButton
            :loading="isVerifyingHub"
            :loading-text="$t('settings.hubVerifying')"
            :disabled="!canVerifyHub"
            @click="verifyHubCookie"
            variant="secondary"
          >
            {{ $t('settings.hubVerifyBtn') }}
          </UiButton>
          <UiButton :disabled="isVerifyingHub" @click="clearHubCookie" variant="secondary">
            {{ $t('settings.clearHubCookie') }}
          </UiButton>
        </div>
      </GlassPanel>
          </section>

          <section id="settings-trash" v-scroll-reveal="{ delay: 80 }" class="settings-section">
      <GlassPanel :title="$t('settings.trashSection')">
        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.trashRetention') }}</h4>
            <p class="setting-description">{{ $t('settings.trashRetentionDesc') }}</p>
          </div>
          <div class="setting-control retention-control">
            <UiInput
              v-model.number="cleanupPolicy.retention_days"
              type="number"
              size="md"
              class="setting-input retention-input"
              min="1"
              max="365"
              :aria-label="$t('settings.trashRetention')"
              :disabled="isSavingPolicy"
              @change="saveCleanupPolicy"
            />
            <span class="unit-label">{{ $t('settings.daysUnit') }}</span>
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.trashAutoPurge') }}</h4>
            <p class="setting-description">{{ $t('settings.trashAutoPurgeDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiSwitch
              :model-value="cleanupPolicy.auto_purge"
              :label="$t('settings.trashAutoPurge')"
              :disabled="isSavingPolicy"
              @update:model-value="cleanupPolicy.auto_purge = $event; saveCleanupPolicy()"
            />
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.cleanupBackgroundCheck') }}</h4>
            <p class="setting-description">{{ $t('settings.cleanupBackgroundCheckDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiSwitch
              :model-value="cleanupPolicy.background_index"
              :label="$t('settings.cleanupBackgroundCheck')"
              :disabled="isSavingPolicy"
              @update:model-value="cleanupPolicy.background_index = $event; saveCleanupPolicy()"
            />
          </div>
        </div>
      </GlassPanel>

      <GlassPanel v-if="showLegacyManagedSettings" :title="$t('settings.resourceManagement')">
        <p class="legacy-managed-notice">{{ $t('settings.managedLegacyNotice') }}</p>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.managedMode') }}</h4>
            <p class="setting-description">{{ $t('settings.managedModeDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiSwitch
              :model-value="managedEnabled"
              :label="$t('settings.managedMode')"
              @update:model-value="toggleManagedMode"
            />
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.managedLibraryPath') }}</h4>
            <p class="setting-description">
              {{ installContext?.managedLibraryDir || $t('settings.notConfigured') }}
            </p>
          </div>
          <div class="setting-control">
            <UiButton variant="secondary" @click="goToMigration">
              {{ $t('settings.managedRestoreAction') }}
            </UiButton>
          </div>
        </div>
      </GlassPanel>
          </section>

          <section id="settings-display" v-scroll-reveal="{ delay: 100 }" class="settings-section">
      <GlassPanel :title="$t('settings.display')">
        <div class="setting-row">
          <div class="setting-info">
            <h4 id="blur-previews-label" class="setting-label">
              {{ $t('settings.blurPreviews') }}
            </h4>
            <p id="blur-previews-description" class="setting-description">
              {{ $t('settings.blurPreviewsDesc') }}
            </p>
          </div>
          <div class="setting-control">
            <UiSwitch
              type="button"
              role="switch"
              aria-labelledby="blur-previews-label"
              aria-describedby="blur-previews-description"
              :aria-checked="appStore.blurPreviews"
              :disabled="isSavingPreviewSettings"
              :model-value="appStore.blurPreviews"
              :label="$t('settings.blurPreviews')"
              @update:model-value="togglePreviewBlur"
            />
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.theme') }}</h4>
            <p class="setting-description">{{ $t('settings.themeDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiSegmented
              :model-value="appStore.theme"
              :label="$t('settings.theme')"
              :options="[
                { value: 'dark', label: $t('settings.dark') },
                { value: 'light', label: $t('settings.light') },
                { value: 'system', label: $t('obsidian.system') },
              ]"
              @update:model-value="changeTheme"
            />
          </div>
        </div>

        <template v-for="pref in ['material', 'motion'] as const" :key="pref">
          <div class="setting-divider" />

          <div class="setting-row">
            <div class="setting-info">
              <h4 class="setting-label">{{ $t('obsidian.' + pref) }}</h4>
              <p class="setting-description">{{ $t('obsidian.' + pref + 'Desc') }}</p>
            </div>
            <div class="setting-control">
              <UiSelect
                class="setting-select"
                :aria-label="$t('obsidian.' + pref)"
                :model-value="pref === 'material' ? materialLevel : motionLevel"
                :options="qualityLevels.map((level) => ({ value: level, label: $t('obsidian.' + level) }))"
                @update:model-value="updateQuality(pref, $event)"
              />
            </div>
          </div>
        </template>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.language') }}</h4>
            <p class="setting-description">{{ $t('settings.languageDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiSegmented
              :model-value="locale"
              :label="$t('settings.language')"
              :options="[
                { value: 'zh-CN', label: '中文' },
                { value: 'en-US', label: 'English' },
              ]"
              @update:model-value="setLocale"
            />
          </div>
        </div>
      </GlassPanel>
          </section>

          <section id="settings-data" v-scroll-reveal="{ delay: 120 }" class="settings-section">
      <GlassPanel :title="$t('settings.dataAndCache')">
        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.exportPackageList') }}</h4>
            <p class="setting-description">{{ $t('settings.exportPackageListDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiButton @click="handleExportPackages" variant="secondary">
              {{ $t('settings.exportPackageList') }}
            </UiButton>
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.clearThumbnails') }}</h4>
            <p class="setting-description">{{ $t('settings.clearThumbnailsDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiButton
              :disabled="isClearingThumbnails"
              @click="handleClearThumbnails"
              variant="secondary"
            >
              {{ isClearingThumbnails ? $t('common.loading') : $t('settings.clearBtn') }}
            </UiButton>
          </div>
        </div>

        <div class="setting-divider" />

        <div class="setting-row">
          <div class="setting-info">
            <h4 class="setting-label">{{ $t('settings.clearLocalData') }}</h4>
            <p class="setting-description">{{ $t('settings.clearLocalDataDesc') }}</p>
          </div>
          <div class="setting-control">
            <UiButton
              :disabled="isClearingLocalData"
              @click="confirmClearLocalData = true"
              variant="danger"
            >
              {{ isClearingLocalData ? $t('common.loading') : $t('settings.clearBtn') }}
            </UiButton>
          </div>
        </div>
      </GlassPanel>

      <GlassPanel :title="$t('settings.about')">
        <div class="about-content">
          <div class="about-row">
            <span class="about-label">{{ $t('settings.version') }}</span>
            <div class="about-version-actions">
              <span class="about-value">{{ appVersion }}</span>
              <UiButton
                type="button"
                size="sm"
                variant="secondary"
                icon="refresh"
                :loading="checkingAppUpdate"
                :loading-text="$t('settings.appUpdateChecking')"
                @click="handleCheckAppUpdate"
              >
                {{ $t('settings.appUpdateCheck') }}
              </UiButton>
            </div>
          </div>
          <div v-if="appUpdateError" class="app-update-box is-error" role="alert">
            <p class="app-update-title">{{ $t('settings.appUpdateFailed') }}</p>
            <details class="app-update-details">
              <summary>{{ $t('cleanup.errorDetails') }}</summary>
              <p class="app-update-mono">{{ appUpdateError }}</p>
            </details>
          </div>
          <div v-else-if="appUpdateInfo" class="app-update-box" :class="appUpdateInfo.hasUpdate ? 'is-available' : 'is-latest'" role="status">
            <div class="app-update-head">
              <strong class="app-update-title">
                {{
                  appUpdateInfo.hasUpdate
                    ? $t('settings.appUpdateAvailable', { current: appUpdateInfo.currentVersion, latest: appUpdateInfo.latestVersion })
                    : $t('settings.appUpdateLatest', { version: appUpdateInfo.currentVersion })
                }}
              </strong>
              <UiButton
                v-if="appUpdateInfo.hasUpdate"
                type="button"
                size="sm"
                variant="primary"
                @click="openUpdateRelease(appUpdateInfo.releaseUrl)"
              >
                {{ $t('settings.appUpdateDownload') }}
              </UiButton>
            </div>
            <p v-if="appUpdateInfo.pluginUpdateIncluded" class="app-update-plugin-warning">
              <Icon name="warning" :size="14" />
              <span>
                {{
                  appUpdateInfo.latestPluginVersion
                    ? $t('settings.appUpdatePluginSyncVersion', { version: appUpdateInfo.latestPluginVersion, current: appUpdateInfo.bundledPluginVersion })
                    : $t('settings.appUpdatePluginSync')
                }}
              </span>
            </p>
            <p v-if="appUpdateInfo.localPluginNeedsSync" class="app-update-plugin-warning">
              <Icon name="warning" :size="14" />
              <span>{{ $t('settings.appUpdateLocalPluginNeedsSync', { version: appUpdateInfo.bundledPluginVersion }) }}</span>
            </p>
            <details v-if="appUpdateInfo.releaseNotes" class="app-update-details" :open="appUpdateInfo.hasUpdate">
              <summary>{{ $t('settings.appUpdateNotes') }}</summary>
              <pre class="app-update-notes">{{ appUpdateInfo.releaseNotes }}</pre>
            </details>
          </div>
          <div class="about-row">
            <span class="about-label">{{ $t('settings.repository') }}</span>
            <UiButton class="about-link" type="button" size="sm" @click="openRepository" variant="ghost">
              github.com/xyuqikzz/vam-library
            </UiButton>
          </div>
        </div>
      </GlassPanel>
          </section>
        </div>
      </div>

      <UiModal
        v-if="confirmClearLocalData"
        :title="$t('settings.clearLocalDataConfirmTitle')"
        :description="$t('settings.clearLocalDataConfirmDesc')"
        :show-close="false"
        :close-disabled="isClearingLocalData"
        @close="closeClearLocalDataDialog"
      >
        <template #footer>
          <UiButton
            :disabled="isClearingLocalData"
            @click="closeClearLocalDataDialog"
            variant="secondary"
          >
            {{ $t('common.cancel') }}
          </UiButton>
          <UiButton :disabled="isClearingLocalData" @click="handleClearLocalData" variant="danger">
            {{ isClearingLocalData ? $t('common.loading') : $t('settings.clearLocalData') }}
          </UiButton>
        </template>
      </UiModal>
    </div>
  </div>
</template>

<script setup lang="ts">
import { materialLevel, motionLevel, qualityLevels } from '@/composables/useDisplayPreferences'
import UiSegmented from '@/components/ui/UiSegmented.vue'
import UiSelect from '@/components/ui/UiSelect.vue'
import UiModal from '@/components/ui/UiModal.vue'
import PageHeader from '@/components/layout/PageHeader.vue'
import UiInput from '@/components/ui/UiInput.vue'
import UiSwitch from '@/components/ui/UiSwitch.vue'
import UiButton from '@/components/ui/UiButton.vue'
import Icon from '@/components/ui/Icon.vue'
import { useI18n } from 'vue-i18n'
import { useRouter } from 'vue-router'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { storeToRefs } from 'pinia'
import { useAppStore } from '@/stores/app'
import { useLocalLibraryStore } from '@/stores/localLibrary'
import { useNotification } from '@/composables/useNotification'
import { invoke } from '@tauri-apps/api/core'
import GlassPanel from '@/components/common/GlassPanel.vue'
import SceneBrowserModPanel from '@/components/SceneBrowserModPanel.vue'
import { vScrollReveal } from '@/composables/useMotion'
import type { IconName } from '@/components/ui/icons'
import type { CleanupPolicy } from '@/types/cleanup'
import packageInfo from '../../package.json'

interface SettingsNavItem {
  id: string
  labelKey: string
  icon: IconName
  tone: 'blue' | 'cyan' | 'purple' | 'orange' | 'green' | 'neutral'
}

const settingsNavItems: SettingsNavItem[] = [
  { id: 'settings-general', labelKey: 'spatial.settingsNavGeneral', icon: 'folder', tone: 'blue' },
  { id: 'settings-download', labelKey: 'spatial.settingsNavDownload', icon: 'download', tone: 'green' },
  { id: 'settings-hub', labelKey: 'spatial.settingsNavHub', icon: 'globe', tone: 'cyan' },
  { id: 'settings-trash', labelKey: 'spatial.settingsNavTrash', icon: 'trash', tone: 'orange' },
  { id: 'settings-display', labelKey: 'spatial.settingsNavDisplay', icon: 'image', tone: 'purple' },
  { id: 'settings-data', labelKey: 'spatial.settingsNavData', icon: 'info', tone: 'neutral' },
]

const activeSection = ref('settings-general')
const scrollBodyRef = ref<HTMLElement | null>(null)
let sectionObserver: IntersectionObserver | null = null

function scrollToSection(sectionId: string) {
  activeSection.value = sectionId
  const el = document.getElementById(sectionId)
  el?.scrollIntoView?.({ behavior: 'smooth', block: 'start' })
}

onMounted(() => {
  if (typeof IntersectionObserver === 'undefined' || !scrollBodyRef.value) return
  sectionObserver = new IntersectionObserver(
    (entries) => {
      const visible = entries
        .filter((entry) => entry.isIntersecting)
        .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top)
      if (visible[0]?.target.id) {
        activeSection.value = visible[0].target.id
      }
    },
    { root: scrollBodyRef.value, rootMargin: '-12% 0px -65% 0px', threshold: 0.01 },
  )
  for (const item of settingsNavItems) {
    const el = document.getElementById(item.id)
    if (el) sectionObserver.observe(el)
  }
})

onBeforeUnmount(() => {
  sectionObserver?.disconnect()
  sectionObserver = null
})

const { t } = useI18n()
const router = useRouter()
const appStore = useAppStore()
const localLibraryStore = useLocalLibraryStore()
const {
  vamRootPath,
  locale,
  managedEnabled,
  downloadTargetPolicy,
  downloadAfterAction,
  installContext,
  maxConcurrentDownloads,
  speedLimitKb,
  vamInstances,
  activeInstanceId,
  hubAuthCookie,
  hubLoggedIn,
  hubLoginCheck,
} = storeToRefs(appStore)

const showLegacyManagedSettings = computed(() => Boolean(installContext.value?.isManaged || managedEnabled.value))
function goToMigration() {
  void router.push('/migration')
}

const notify = useNotification()
const appVersion = packageInfo.version

// 回收站策略：原本放在回收站页顶部，属于偏好设置，统一放到设置页。
const cleanupPolicy = ref<CleanupPolicy>({ retention_days: 30, auto_purge: false, background_index: true })
const isSavingPolicy = ref(false)
onMounted(async () => {
  try {
    cleanupPolicy.value = await invoke<CleanupPolicy>('get_cleanup_policy')
  } catch {
    /* keep defaults; saving will report errors */
  }
})
async function saveCleanupPolicy() {
  if (isSavingPolicy.value) return
  const days = Math.min(365, Math.max(1, Math.round(Number(cleanupPolicy.value.retention_days) || 30)))
  isSavingPolicy.value = true
  try {
    cleanupPolicy.value = await invoke<CleanupPolicy>('save_cleanup_policy', {
      retentionDays: days,
      autoPurge: cleanupPolicy.value.auto_purge,
      backgroundIndex: cleanupPolicy.value.background_index,
    })
  } catch (error) {
    notify.error(t('settings.policySaveFailed', { error: String(error) }))
  } finally {
    isSavingPolicy.value = false
  }
}
const isSavingPreviewSettings = ref(false)
async function togglePreviewBlur() {
  if (isSavingPreviewSettings.value) return
  isSavingPreviewSettings.value = true
  try {
    await appStore.setBlurPreviews(!appStore.blurPreviews)
  } catch (error) {
    notify.error(t('settings.previewSaveFailed', { error: String(error) }))
  } finally {
    isSavingPreviewSettings.value = false
  }
}

const isClearingThumbnails = ref(false)
const isClearingLocalData = ref(false)
const confirmClearLocalData = ref(false)
const repositoryUrl = 'https://github.com/xyuqikzz/vam-library'

async function handleClearThumbnails() {
  if (isClearingThumbnails.value) return
  isClearingThumbnails.value = true
  try {
    await appStore.clearThumbnailCache()
    notify.success(t('settings.clearThumbnailsSuccess'))
  } catch (e) {
    notify.error(t('settings.clearThumbnailsFailed') + ': ' + String(e))
  } finally {
    isClearingThumbnails.value = false
  }
}

function closeClearLocalDataDialog() {
  if (isClearingLocalData.value) return
  confirmClearLocalData.value = false
}

async function handleClearLocalData() {
  if (isClearingLocalData.value) return
  isClearingLocalData.value = true
  try {
    await invoke('clear_local_database')
    localLibraryStore.resetState('loading')
    await localLibraryStore.refreshAll('loading')
    notify.success(t('settings.clearLocalDataSuccess'))
    confirmClearLocalData.value = false
  } catch (e) {
    notify.error(t('settings.clearLocalDataFailed') + ': ' + String(e))
  } finally {
    isClearingLocalData.value = false
  }
}

const newInstanceName = ref('')
const hubCookieDraft = ref(hubAuthCookie.value || '')
const isVerifyingHub = ref(false)
const hubVerifyError = ref('')
const canVerifyHub = computed(() => !isVerifyingHub.value && Boolean(hubCookieDraft.value.trim() || hubAuthCookie.value))
const hubStatusText = computed(() => {
  if (hubVerifyError.value) return t('settings.hubVerifyFailed', { error: hubVerifyError.value })
  const check = hubLoginCheck.value
  if (check) {
    if (check.status === 'valid') {
      return check.username
        ? t('settings.hubVerifiedValidUser', { username: check.username })
        : t('settings.hubVerifiedValid')
    }
    if (check.status === 'invalid') return t('settings.hubVerifiedInvalid')
    return t('settings.hubNotLoggedIn')
  }
  if (!hubAuthCookie.value) return t('settings.hubNotLoggedIn')
  return hubLoggedIn.value ? t('settings.hubLoggedIn') : t('settings.hubVerifiedInvalid')
})
const hubStatusTone = computed(() => {
  if (hubVerifyError.value) return 'is-error'
  const check = hubLoginCheck.value
  if (check?.status === 'valid') return 'is-success'
  if (check?.status === 'invalid' || (hubAuthCookie.value && !hubLoggedIn.value)) return 'is-error'
  return ''
})

function normalizeInstancePath(path: string) {
  return path.trim().replace(/[\\/]+/g, '\\').replace(/\\+$/g, '').toLowerCase()
}

const currentInstancePathKey = computed(() => {
  if (!vamRootPath.value) return ''
  return normalizeInstancePath(vamRootPath.value)
})

const isCurrentPathDuplicated = computed(() => {
  if (!currentInstancePathKey.value) return false
  return vamInstances.value.some((instance) => {
    if (activeInstanceId.value && instance.id === activeInstanceId.value) return false
    return normalizeInstancePath(instance.rootPath) === currentInstancePathKey.value
  })
})

const canAddCurrentInstance = computed(() => Boolean(vamRootPath.value) && !isCurrentPathDuplicated.value)

function clampMaxConcurrentDownloads(value: number) {
  if (!Number.isFinite(value)) return 1
  return Math.min(5, Math.max(1, Math.trunc(value)))
}

watch(hubAuthCookie, (value) => {
  hubCookieDraft.value = value || ''
})

async function saveDownloadSettings() {
  maxConcurrentDownloads.value = clampMaxConcurrentDownloads(maxConcurrentDownloads.value)
  if (speedLimitKb.value === undefined || speedLimitKb.value === null || speedLimitKb.value < 0) {
    speedLimitKb.value = 0
  }
  await saveWithFeedback(async () => {
    await appStore.saveSettings()
    await appStore.refreshInstallContext()
  })
}

async function saveWithFeedback(action: () => Promise<unknown>): Promise<boolean> {
  try {
    await action()
    return true
  } catch (error) {
    notify.error(String(error))
    await appStore.loadSettings()
    return false
  }
}

async function changeMaxConcurrentDownloads(delta: number) {
  maxConcurrentDownloads.value = clampMaxConcurrentDownloads(maxConcurrentDownloads.value + delta)
  await saveDownloadSettings()
}

function toggleManagedMode() {
  void saveWithFeedback(() => appStore.setManagedSettings(!managedEnabled.value, appStore.managedLibraryPath))
}

function toggleAutoScan() {
  void saveWithFeedback(() => appStore.setAutoScan(!appStore.autoScan))
}

async function addCurrentInstance() {
  const rootPath = vamRootPath.value
  if (!canAddCurrentInstance.value || !rootPath) return
  const name = newInstanceName.value.trim() || t('settings.defaultInstanceName', { index: vamInstances.value.length + 1 })
  const id = `instance_${Date.now()}`
  const saved = await saveWithFeedback(() => appStore.saveInstances(
    [...vamInstances.value, {
      id,
      name,
      rootPath,
      managedEnabled: managedEnabled.value,
      managedLibraryPath: appStore.managedLibraryPath,
      downloadTargetPolicy: downloadTargetPolicy.value,
      downloadAfterAction: downloadAfterAction.value,
    }],
    id,
  ))
  if (saved) newInstanceName.value = ''
}

async function deleteInstance(id: string) {
  const nextInstances = vamInstances.value.filter((instance) => instance.id !== id)
  const nextActiveId = activeInstanceId.value === id ? nextInstances[0]?.id ?? null : activeInstanceId.value
  await saveWithFeedback(() => appStore.saveInstances(nextInstances, nextActiveId))
}

async function switchInstance(id: string) {
  await saveWithFeedback(() => appStore.saveInstances(vamInstances.value, id))
}

async function saveHubCookie() {
  hubVerifyError.value = ''
  const saved = await saveWithFeedback(() => appStore.saveHubCookie(hubCookieDraft.value))
  if (saved && hubCookieDraft.value.trim()) {
    await verifyHubCookie()
  }
}

async function verifyHubCookie() {
  if (isVerifyingHub.value) return
  const draft = hubCookieDraft.value.trim()
  const saved = (hubAuthCookie.value || '').trim()
  isVerifyingHub.value = true
  hubVerifyError.value = ''
  try {
    // Pass undefined when verifying the saved cookie so backend persists the verified status.
    await appStore.verifyHubLogin(draft && draft !== saved ? draft : undefined)
  } catch (error) {
    hubVerifyError.value = String(error)
  } finally {
    isVerifyingHub.value = false
  }
}

async function clearHubCookie() {
  hubVerifyError.value = ''
  if (await saveWithFeedback(() => appStore.saveHubCookie(null))) hubCookieDraft.value = ''
}

async function openRepository() {
  try {
    const { openUrl } = await import('@tauri-apps/plugin-opener')
    await openUrl(repositoryUrl)
  } catch (e) {
    notify.error(String(e))
  }
}

function setLocale(localeKey: string) {
  appStore.setLocale(localeKey)
}

function updateQuality(pref: 'material' | 'motion', value: string) {
  const level = qualityLevels.find((item) => item === value)
  if (level) (pref === 'material' ? materialLevel : motionLevel).value = level
}

function changeTheme(themeValue: string) {
  void saveWithFeedback(() => appStore.setTheme(themeValue))
}

async function browseDirectory() {
  try {
    const { open } = await import('@tauri-apps/plugin-dialog')
    const selected = await open({
      directory: true,
      title: t('settings.selectVamDirectory'),
    })
    if (selected && typeof selected === 'string') {
      await saveWithFeedback(() => appStore.setVamRoot(selected))
    }
  } catch (error) {
    notify.error(String(error))
  }
}

async function handleExportPackages() {
  try {
    const { save } = await import('@tauri-apps/plugin-dialog')
    const selectedPath = await save({
      title: t('settings.exportPackageList'),
      filters: [{
        name: 'Text File',
        extensions: ['txt']
      }],
      defaultPath: 'vam_packages_list.txt'
    })

    if (!selectedPath) return // User cancelled

    await invoke('export_installed_packages', { targetPath: selectedPath })
    notify.success(t('settings.exportSuccess'))
  } catch (e) {
    notify.error(t('settings.exportFailed') + ': ' + String(e))
  }
}

interface AppUpdateInfo {
  currentVersion: string
  latestVersion: string
  hasUpdate: boolean
  releaseName: string
  releaseNotes: string
  releaseUrl: string
  publishedAt?: string | null
  bundledPluginVersion: string
  latestPluginVersion?: string | null
  pluginUpdateIncluded: boolean
  localPluginNeedsSync: boolean
}

const checkingAppUpdate = ref(false)
const appUpdateInfo = ref<AppUpdateInfo | null>(null)
const appUpdateError = ref('')

async function handleCheckAppUpdate() {
  if (checkingAppUpdate.value) return
  checkingAppUpdate.value = true
  appUpdateError.value = ''
  try {
    appUpdateInfo.value = await invoke<AppUpdateInfo>('check_app_update')
  } catch (e) {
    appUpdateInfo.value = null
    appUpdateError.value = String(e)
  } finally {
    checkingAppUpdate.value = false
  }
}

async function openUpdateRelease(url: string) {
  try {
    const { openUrl } = await import('@tauri-apps/plugin-opener')
    await openUrl(url)
  } catch (e) {
    notify.error(String(e))
  }
}
</script>

<style scoped>
.settings-layout {
  display: grid;
  grid-template-columns: 236px minmax(0, 1fr);
  gap: var(--space-6);
  align-items: start;
}

.settings-nav-rail {
  position: sticky;
  top: 0;
}

.settings-nav-card {
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
  padding: var(--space-2);
  border-radius: var(--radius-panel);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-panel);
}

.settings-nav-item {
  position: relative;
  z-index: 3;
  display: flex;
  align-items: center;
  gap: var(--space-3);
  width: 100%;
  height: 40px;
  padding: 0 var(--space-3);
  border: none;
  border-radius: var(--radius-control);
  background: transparent;
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--font-medium);
  text-align: left;
  cursor: pointer;
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out),
    transform var(--duration-instant) var(--ease-spring-snappy);
}

.settings-nav-item:hover {
  background: var(--bg-ghost-hover);
  color: var(--text-primary);
}

.settings-nav-item:active {
  transform: scale(0.98);
}

.settings-nav-item.active {
  background: var(--obsidian-selected);
  color: var(--text-primary);
  font-weight: var(--font-semibold);
  box-shadow: var(--surface-outline);
}

.settings-nav-badge {
  display: inline-grid;
  place-items: center;
  width: 26px;
  height: 26px;
  border-radius: var(--radius-xs);
  flex-shrink: 0;
  background: var(--bg-control);
  color: var(--text-secondary);
}

.settings-nav-badge.tone-blue {
  background: var(--accent-muted);
  color: var(--accent-primary);
}

.settings-nav-badge.tone-green {
  background: var(--color-success-bg);
  color: var(--color-success);
}

.settings-nav-badge.tone-cyan {
  background: var(--color-info-bg);
  color: var(--color-info);
}

.settings-nav-badge.tone-orange {
  background: var(--color-warning-bg);
  color: var(--color-warning);
}

.settings-nav-badge.tone-purple {
  background: var(--color-morph-bg);
  color: var(--color-morph);
}

.settings-nav-badge.tone-neutral {
  background: var(--bg-control);
  color: var(--text-secondary);
}

.settings-nav-item:focus-visible {
  outline: none;
  box-shadow: var(--focus-ring);
}

.settings-sections {
  display: flex;
  flex-direction: column;
  gap: var(--space-section);
  min-width: 0;
}

.settings-section {
  display: flex;
  flex-direction: column;
  gap: var(--space-section);
  scroll-margin-top: var(--space-page-y);
}

.setting-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-6);
  min-height: var(--control-h-md);
}

.setting-info {
  flex: 1;
  min-width: 0;
}

.setting-label {
  font-size: var(--text-md);
  font-weight: var(--font-medium);
  color: var(--text-primary);
  margin: 0 0 2px;
}

.setting-description {
  margin: 0;
  font-size: var(--text-sm);
  color: var(--text-tertiary);
  line-height: var(--leading-normal);
}

.setting-control {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  flex-shrink: 0;
}

.setting-select {
  min-width: 148px;
}

.setting-divider {
  height: 1px;
  background: var(--border-subtle);
  margin: var(--space-4) 0;
}

.path-control {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.path-display {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  height: var(--control-h-md);
  box-sizing: border-box;
  padding: 0 var(--space-4);
  background: var(--bg-input);
  border: none;
  border-radius: var(--radius-control);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  max-width: min(440px, 42vw);
}

.path-text {
  min-width: 0;
  flex: 1;
}

.about-content {
  display: flex;
  flex-direction: column;
}

.about-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-6);
  min-height: var(--control-h-md);
  padding: var(--space-3) 0;
}

.about-row:first-child {
  padding-top: 0;
}

.about-row:last-child {
  padding-bottom: 0;
}

.about-row + .about-row {
  border-top: 1px solid var(--border-subtle);
}

.about-label {
  font-size: var(--text-sm);
  color: var(--text-secondary);
}

.about-value {
  font-size: var(--text-sm);
  color: var(--text-primary);
  font-weight: var(--font-medium);
}

.about-version-actions {
  display: flex;
  align-items: center;
  gap: var(--space-stack);
}

.app-update-box {
  display: flex;
  flex-direction: column;
  gap: var(--space-item);
  margin: var(--space-item) 0 var(--space-stack);
  padding: var(--space-4);
  border-radius: var(--radius-md);
  background: var(--bg-input);
}

.app-update-box.is-available {
  background: var(--color-info-bg);
}

.app-update-box.is-error {
  background: var(--color-error-bg);
  color: var(--color-error);
}

.app-update-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-stack);
  flex-wrap: wrap;
}

.app-update-title {
  margin: 0;
  font-size: var(--text-sm);
  font-weight: var(--font-bold);
  color: var(--text-primary);
}

.app-update-box.is-error .app-update-title {
  color: var(--color-error);
}

.app-update-plugin-warning {
  display: flex;
  align-items: flex-start;
  gap: var(--space-2);
  margin: 0;
  padding: var(--space-2) var(--space-3);
  border-radius: var(--radius-sm);
  background: var(--color-warning-bg);
  color: var(--color-warning);
  font-size: var(--text-xs);
  line-height: var(--leading-normal);
}

.app-update-details {
  font-size: var(--text-xs);
  color: var(--text-secondary);
}

.app-update-notes,
.app-update-mono {
  margin: var(--space-item) 0 0;
  white-space: pre-wrap;
  word-break: break-word;
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--text-secondary);
  max-height: 220px;
  overflow-y: auto;
}

/* 双类选择器保证覆盖 UiButton 幽灵按钮的文字色 */
.about-link.about-link {
  margin-right: calc(-1 * var(--space-3));
  color: var(--accent-primary);
}

.about-link.about-link:hover {
  color: var(--accent-primary-hover);
}

.setting-input {
  width: 120px;
}

/* 设置页右侧控件统一 40 高 */
.setting-control :deep(.ui-input-shell) {
  height: var(--control-h-md);
}

.stepper-control {
  display: grid;
  grid-template-columns: var(--control-h-md) 52px var(--control-h-md);
  align-items: center;
  overflow: hidden;
  height: var(--control-h-md);
  background: var(--bg-input);
  border: none;
  border-radius: var(--radius-control);
  box-shadow: inset 0 0 0 1px var(--border-subtle);
  transition: box-shadow var(--duration-fast) var(--ease);
}

/* 整个步进器共用单一外框与聚焦环，内部按钮与输入框取消嵌套描边和圆角 */
.stepper-control:focus-within {
  box-shadow: inset 0 0 0 2px var(--accent-primary);
}

.stepper-control :deep(.stepper-btn) {
  width: var(--control-h-md);
  height: var(--control-h-md);
  padding: 0;
  border-radius: 0;
  box-shadow: none;
  background: transparent;
  color: var(--text-primary);
}

.stepper-control :deep(.stepper-btn:hover:not(:disabled)) {
  background: var(--bg-control-hover);
}

.stepper-control :deep(.stepper-btn:active:not(:disabled)) {
  background: var(--bg-active);
  transform: none;
}

.stepper-control :deep(.stepper-btn:focus-visible) {
  box-shadow: inset 0 0 0 2px var(--accent-primary);
}

.stepper-control :deep(.stepper-btn:disabled) {
  background: transparent;
  box-shadow: none;
  color: var(--text-disabled);
}

.stepper-input {
  width: 52px;
}

.stepper-control :deep(.ui-input-shell),
.stepper-control :deep(.ui-input-shell:focus-within) {
  height: var(--control-h-md);
  padding: 0;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
}

.stepper-input :deep(input) {
  text-align: center;
  font-variant-numeric: tabular-nums;
  appearance: textfield;
  -moz-appearance: textfield;
}

.stepper-input :deep(input::-webkit-outer-spin-button),
.stepper-input :deep(input::-webkit-inner-spin-button) {
  margin: 0;
  appearance: none;
  -webkit-appearance: none;
}

.instance-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}

.instance-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  padding-right: var(--space-2);
  border-radius: var(--radius-md);
  background: var(--bg-hover);
}

.instance-row.active {
  background: var(--accent-subtle);
  box-shadow: inset 0 0 0 1px var(--border-accent);
}

.instance-main {
  display: flex;
  flex: 1;
  align-items: center;
  gap: var(--space-3);
  min-width: 0;
  min-height: 46px;
  padding: var(--space-2) var(--space-3);
  border: none;
  border-radius: var(--radius-md);
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.instance-main:focus-visible {
  outline: none;
  box-shadow: var(--focus-ring);
}

.instance-indicator {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
  box-sizing: border-box;
  border-radius: var(--radius-full);
  border: 2px solid var(--text-disabled);
}

.instance-row.active .instance-indicator {
  border: 5px solid var(--accent-primary);
}

.instance-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.instance-name {
  color: var(--text-primary);
  font-size: var(--text-sm);
  font-weight: var(--font-semibold);
}

.instance-path {
  color: var(--text-tertiary);
  font-size: var(--text-xs);
}

.instance-delete {
  flex-shrink: 0;
  color: var(--text-tertiary);
  transition:
    color var(--duration-fast) var(--ease),
    background var(--duration-fast) var(--ease),
    border-color var(--duration-fast) var(--ease);
}

.instance-delete:hover {
  color: var(--color-error);
  background: var(--color-error-bg);
}

.instance-add-row {
  display: flex;
  gap: var(--space-item);
}

.retention-control {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.retention-input {
  width: 96px;
}

.instance-name-input {
  flex: 0 1 280px;
}

.cookie-input {
  width: 100%;
  margin-top: var(--space-3);
}

/* 尺寸要落到 UiInput 内部的 textarea 上 */
.cookie-input :deep(textarea) {
  min-height: 88px;
  font-family: var(--font-mono);
  font-size: var(--text-sm);
}

.hub-actions {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-item);
  margin-top: var(--space-3);
}

.setting-description.is-success {
  color: var(--color-success);
}

.setting-description.is-error {
  color: var(--color-error);
}

.legacy-managed-notice {
  margin: 0;
  padding: var(--space-3) var(--space-4);
  border-radius: var(--radius-md);
  background: var(--color-warning-bg);
  color: var(--color-warning);
  font-size: var(--text-sm);
  line-height: var(--leading-normal);
}



.speed-limit-control {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.unit-label {
  font-size: var(--text-sm);
  color: var(--text-secondary);
}

.instance-empty,
.instance-tip {
  margin: var(--space-2) 0 0;
  font-size: var(--text-xs);
  color: var(--text-tertiary);
}

@media (max-width: 900px) {
  .settings-layout {
    grid-template-columns: 1fr;
  }

  .settings-nav-rail {
    position: static;
  }

  .settings-nav-card {
    flex-direction: row;
    flex-wrap: wrap;
  }

  .settings-nav-item {
    width: auto;
  }
}

</style>
