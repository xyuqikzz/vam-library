import { defineStore } from 'pinia'
import { onScopeDispose, ref, watch } from 'vue'
import i18n from '../i18n'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { invalidateResourceCache } from '@/utils/resourceCache'
import { createEventListeners } from '@/utils/eventListeners'

export interface ScanProgress {
  total_files: number
  processed_files: number
  current_file: string
  phase: string
}

export interface ScanResult {
  packages_found: number
  errors: string[]
  duration_ms: number
  total_files?: number
  skipped_files?: number
}

export type DownloadTargetPolicy = 'auto' | 'real_addon' | 'managed_library'
export type DownloadAfterAction = 'library_only' | 'add_to_active_plan' | 'add_and_apply'

export interface InstallContext {
  vamRoot: string
  realAddonDir: string
  managedLibraryDir: string
  downloadTempDir: string
  manifestPath: string
  managedStatePath: string
  isManaged: boolean
  activeOnDemandPlanId: string | null
  downloadTargetDir: string
  downloadTargetPolicy: DownloadTargetPolicy
  downloadAfterAction: DownloadAfterAction
  modeLabel: 'real_addon' | 'managed_library' | string
}

export interface VamInstance {
  id: string
  name: string
  rootPath: string
  managedEnabled?: boolean
  managedLibraryPath?: string | null
  downloadTargetPolicy?: DownloadTargetPolicy
  downloadAfterAction?: DownloadAfterAction
}

export interface HubLoginCheckResult {
  hasCookie: boolean
  loggedIn: boolean
  status: 'not_configured' | 'valid' | 'invalid' | string
  username: string | null
  detail: string | null
}

export const useAppStore = defineStore('app', () => {
  // ── State ──────────────────────────────────────────────────
  const vamRootPath = ref<string | null>(null)
  const isScanning = ref(false)
  const scanProgress = ref<ScanProgress | null>(null)
  const lastScanResult = ref<ScanResult | null>(null)
  const sidebarCollapsed = ref(false)
  const currentView = ref('dashboard')
  const searchQuery = ref('')
  const locale = ref<string>(localStorage.getItem('vamlibrary-locale') || 'zh-CN')
  const autoScan = ref(false)
  const theme = ref('dark')
  const blurPreviews = ref(true)
  // The CSS defaults to blurred even before settings finish loading. Use the
  // document root so teleported dialogs and image lightboxes inherit the setting.
  watch(blurPreviews, enabled => {
    document.documentElement.dataset.previewBlur = enabled ? 'on' : 'off'
  }, { immediate: true, flush: 'sync' })
  const managedEnabled = ref(false)
  const managedLibraryPath = ref<string | null>(null)
  const downloadTargetPolicy = ref<DownloadTargetPolicy>('auto')
  const downloadAfterAction = ref<DownloadAfterAction>('library_only')
  const installContext = ref<InstallContext | null>(null)
  const maxConcurrentDownloads = ref(1)
  const speedLimitKb = ref(0)
  const vamInstances = ref<VamInstance[]>([])
  const activeInstanceId = ref<string | null>(null)
  const hubAuthCookie = ref<string | null>(null)
  const hubLoggedIn = ref(false)
  const hubLoginCheck = ref<HubLoginCheckResult | null>(null)


  // ── Scan Event Listener ────────────────────────────────────
  let progressClearTimer: ReturnType<typeof setTimeout> | null = null

  function scheduleProgressClear() {
    if (progressClearTimer) clearTimeout(progressClearTimer)
    progressClearTimer = setTimeout(() => {
      // 扫描命令未彻底返回前绝不清空进度，避免界面退化为 0/0 无限加载态
      if (!isScanning.value) {
        scanProgress.value = null
      }
      progressClearTimer = null
    }, 2000)
  }

  function clampMaxConcurrentDownloads(value: number | undefined | null) {
    if (value === undefined || value === null || !Number.isFinite(value)) return 1
    return Math.min(5, Math.max(1, Math.trunc(value)))
  }

  const scanListeners = createEventListeners([() => listen<ScanProgress>('scan-progress', (event) => {
    if (progressClearTimer) {
      clearTimeout(progressClearTimer)
      progressClearTimer = null
    }
    const progress = event.payload
    scanProgress.value = progress
    if (progress.phase === 'done' && !isScanning.value) {
      scheduleProgressClear()
    }
  })])

  function setupScanListener() { return scanListeners.start() }

  onScopeDispose(() => {
    scanListeners.stop()
    if (progressClearTimer) clearTimeout(progressClearTimer)
  })

  // ── Actions ────────────────────────────────────────────────
  async function startScan(path: string) {
    if (isScanning.value) return

    isScanning.value = true
    scanProgress.value = null

    if (progressClearTimer) {
      clearTimeout(progressClearTimer)
      progressClearTimer = null
    }
    try {
      await setupScanListener()
      const result: ScanResult = await invoke('scan_vam_directory', { path })
      lastScanResult.value = result
      return result
    } catch (error) {
      scanProgress.value = null
      throw error
    } finally {
      isScanning.value = false
      const latestProgress = scanProgress.value as ScanProgress | null
      if (latestProgress?.phase === 'done') {
        scheduleProgressClear()
      }
    }
  }

  async function persistSettings() {
    maxConcurrentDownloads.value = clampMaxConcurrentDownloads(maxConcurrentDownloads.value)
    await invoke('save_settings', {
      settings: {
        vam_root_path: vamRootPath.value,
        auto_scan: autoScan.value,
        theme: theme.value,
        language: locale.value,
        blur_previews: blurPreviews.value,
        managed_enabled: managedEnabled.value,
        managed_library_path: managedLibraryPath.value,
        download_target_policy: downloadTargetPolicy.value,
        download_after_action: downloadAfterAction.value,
        max_concurrent_downloads: maxConcurrentDownloads.value,
        speed_limit_kb: speedLimitKb.value,
        vam_instances: withCurrentInstanceSettings(vamInstances.value),
        active_instance_id: activeInstanceId.value,
        hub_auth_cookie: hubAuthCookie.value,
        hub_logged_in: hubLoggedIn.value,
      },
    })
  }

  async function setBlurPreviews(enabled: boolean) {
    const previous = blurPreviews.value
    blurPreviews.value = enabled
    try {
      await persistSettings()
    } catch (error) {
      blurPreviews.value = previous
      throw error
    }
  }

  async function saveSettings() {
    await persistSettings()
    await invoke('set_download_settings', {
      maxConcurrent: maxConcurrentDownloads.value,
      speedLimitKb: speedLimitKb.value
    })
  }

  async function loadSettings() {
    try {
      const settings = await invoke<{
        vam_root_path: string | null
        auto_scan: boolean
        theme: string
        blur_previews?: boolean
        managed_enabled?: boolean
        managed_library_path?: string | null
        download_target_policy?: DownloadTargetPolicy
        download_after_action?: DownloadAfterAction
        max_concurrent_downloads?: number
        speed_limit_kb?: number
        vam_instances?: VamInstance[]
        active_instance_id?: string | null
        hub_auth_cookie?: string | null
        hub_logged_in?: boolean
      }>('get_settings')
      
      vamRootPath.value = settings.vam_root_path
      autoScan.value = settings.auto_scan
      theme.value = settings.theme || 'dark'
      blurPreviews.value = settings.blur_previews ?? true
      managedEnabled.value = settings.managed_enabled || false
      managedLibraryPath.value = settings.managed_library_path || null
      downloadTargetPolicy.value = settings.download_target_policy || 'auto'
      downloadAfterAction.value = settings.download_after_action || 'library_only'
      maxConcurrentDownloads.value = clampMaxConcurrentDownloads(settings.max_concurrent_downloads)
      speedLimitKb.value = settings.speed_limit_kb || 0
      vamInstances.value = settings.vam_instances || []
      activeInstanceId.value = settings.active_instance_id || null
      hubAuthCookie.value = settings.hub_auth_cookie || null
      hubLoggedIn.value = settings.hub_logged_in || false
      await refreshInstallContext()
      
      // Apply theme to document element
      applyTheme(theme.value)
      await invoke('set_app_language', { language: locale.value })
    } catch (e) {
      console.error('Failed to load settings:', e)
    }
  }

  const systemTheme = typeof window !== 'undefined' ? window.matchMedia?.('(prefers-color-scheme: light)') : null
  const lightTheme = ref(false)
  function applyTheme(themeValue: string) {
    lightTheme.value = themeValue === 'light' || (themeValue === 'system' && Boolean(systemTheme?.matches))
    if (lightTheme.value) document.documentElement.classList.add('light-theme')
    else document.documentElement.classList.remove('light-theme')
  }
  const syncSystemTheme = () => applyTheme(theme.value)
  systemTheme?.addEventListener?.('change', syncSystemTheme)
  onScopeDispose(() => systemTheme?.removeEventListener?.('change', syncSystemTheme))

  async function setVamRoot(path: string | null) {
    vamRootPath.value = path
    if (path && vamInstances.value.length === 0) {
      const id = `instance_${Date.now()}`
      const defaultName = typeof (i18n.global as any).t === 'function'
        ? (i18n.global as any).t('settings.defaultInstanceName', { index: 1 })
        : 'Game folder 1'
      vamInstances.value = [withInstanceSettings({ id, name: defaultName, rootPath: path })]
      activeInstanceId.value = id
    }
    await saveSettings()
    await refreshInstallContext()
  }

  async function saveInstances(instances: VamInstance[], activeId: string | null) {
    const nextInstances = withCurrentInstanceSettings(instances)
    const settings = await invoke<{
      vam_root_path: string | null
      vam_instances: VamInstance[]
      active_instance_id: string | null
    }>('save_vam_instances', {
      instances: nextInstances,
      activeInstanceId: activeId,
    })
    vamInstances.value = settings.vam_instances || []
    activeInstanceId.value = settings.active_instance_id || null
    vamRootPath.value = settings.vam_root_path
    await refreshInstallContext()
  }

  function withInstanceSettings(instance: VamInstance): VamInstance {
    return {
      ...instance,
      managedEnabled: managedEnabled.value,
      managedLibraryPath: managedLibraryPath.value,
      downloadTargetPolicy: downloadTargetPolicy.value,
      downloadAfterAction: downloadAfterAction.value,
    }
  }

  function withCurrentInstanceSettings(instances: VamInstance[]): VamInstance[] {
    return instances.map(instance => (
      instance.id === activeInstanceId.value ? withInstanceSettings(instance) : instance
    ))
  }

  async function saveHubCookie(cookie: string | null) {
    const settings = await invoke<{
      hub_auth_cookie?: string | null
      hub_logged_in?: boolean
    }>('save_hub_auth_cookie', { cookie })
    hubAuthCookie.value = settings.hub_auth_cookie || null
    hubLoggedIn.value = settings.hub_logged_in || false
    hubLoginCheck.value = null
  }

  async function verifyHubLogin(cookie?: string | null): Promise<HubLoginCheckResult> {
    const args = cookie === undefined ? {} : { cookie }
    const result = await invoke<HubLoginCheckResult>('verify_hub_login_status', args)
    hubLoginCheck.value = result
    if (cookie === undefined) {
      hubLoggedIn.value = result.loggedIn
    }
    return result
  }

  async function setAutoScan(enabled: boolean) {
    autoScan.value = enabled
    await saveSettings()
  }

  async function setTheme(themeValue: string) {
    theme.value = themeValue
    applyTheme(themeValue)
    await saveSettings()
  }

  function setLocale(localeKey: string) {
    locale.value = localeKey
    localStorage.setItem('vamlibrary-locale', localeKey)
    void invoke('set_app_language', { language: localeKey }).catch(error => console.warn('Could not sync game plugin language:', error))
    try {
      const globalLocale = i18n.global.locale
      if (typeof globalLocale === 'object' && globalLocale && 'value' in globalLocale) {
        (globalLocale as any).value = localeKey
      } else {
        (i18n.global as any).locale = localeKey
      }
    } catch (e) {
      console.warn('Failed to set locale on global i18n:', e)
    }
  }

  async function setDownloadSettings(concurrent: number, limitKb: number) {
    maxConcurrentDownloads.value = clampMaxConcurrentDownloads(concurrent)
    speedLimitKb.value = limitKb
    await saveSettings()
  }

  async function setManagedSettings(enabled: boolean, libraryPath: string | null) {
    managedEnabled.value = enabled
    managedLibraryPath.value = libraryPath
    await saveSettings()
    await refreshInstallContext()
  }

  async function setDownloadPolicy(policy: DownloadTargetPolicy) {
    downloadTargetPolicy.value = policy
    await saveSettings()
    await refreshInstallContext()
  }

  async function setDownloadAfterAction(action: DownloadAfterAction) {
    downloadAfterAction.value = action
    await saveSettings()
  }

  async function refreshInstallContext() {
    if (!vamRootPath.value) {
      installContext.value = null
      return
    }
    try {
      installContext.value = await invoke<InstallContext>('get_install_context')
      managedEnabled.value = installContext.value.isManaged
      managedLibraryPath.value = installContext.value.managedLibraryDir
    } catch (e) {
      console.error('Failed to load install context:', e)
      installContext.value = null
    }
  }

  async function clearThumbnailCache() {
    await invoke('clear_thumbnail_cache')
    invalidateResourceCache()
  }

  return {
    vamRootPath,
    isScanning,
    scanProgress,
    lastScanResult,
    sidebarCollapsed,
    currentView,
    searchQuery,
    locale,
    autoScan,
    theme,
    lightTheme,
    blurPreviews,
    managedEnabled,
    managedLibraryPath,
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
    setDownloadSettings,
    setManagedSettings,
    setDownloadPolicy,
    setDownloadAfterAction,
    saveInstances,
    saveHubCookie,
    verifyHubLogin,
    refreshInstallContext,
    setLocale,
    setVamRoot,
    setAutoScan,
    setTheme,
    setBlurPreviews,
    startScan,
    setupScanListener,
    loadSettings,
    saveSettings,
    clearThumbnailCache,
  }
})
