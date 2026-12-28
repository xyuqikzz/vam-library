import { componentLoader } from './helpers/vue.mjs'
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { JSDOM } from 'jsdom'
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { compileModule, moduleUrl } from './helpers/typescript.mjs'

const dom = new JSDOM('<div id="app"></div>', { url: 'http://localhost', pretendToBeVisual: true })
for (const key of ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node']) {
  globalThis[key] = key === 'window' ? dom.window : dom.window[key]
}
globalThis.localStorage = dom.window.localStorage
globalThis.requestAnimationFrame = dom.window.requestAnimationFrame.bind(dom.window)
const { createApp, h, nextTick } = await import('vue')
const { createPinia, disposePinia } = await import('pinia')
after(() => {
  dom.window.close()
  for (const key of ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node', 'localStorage', 'requestAnimationFrame']) {
    delete globalThis[key]
  }
})

const pushedRoutes = []
const emptyStub = moduleUrl('export default { render: () => null }')
const eventsUrl = await compileModule(new URL('../src/utils/eventListeners.ts', import.meta.url))
const cacheUrl = await compileModule(new URL('../src/utils/resourceCache.ts', import.meta.url))
const appStoreUrl = await compileModule(new URL('../src/stores/app.ts', import.meta.url), {
  '@/utils/eventListeners': eventsUrl,
  '@/utils/resourceCache': cacheUrl,
  '../i18n': moduleUrl('export default { global: { locale: { value: "zh-CN" }, t: key => key } }'),
})
const { useAppStore } = await import(appStoreUrl)
const loadComponent = componentLoader({
  '@/stores/app': appStoreUrl,
  '@/stores/localLibrary': moduleUrl('export const useLocalLibraryStore = () => ({ resetState() {}, refreshAll: async () => {} })'),
  '@/components/SceneBrowserModPanel.vue': emptyStub,
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error() {}, success() {}, warning() {}, info() {} })'),
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, params) => params ? `${key}:${JSON.stringify(params)}` : key })'),
  'vue-router': moduleUrl('export const useRouter = () => ({ push: path => globalThis.__settingsPushedRoutes.push(path) })'),
  '../../package.json': moduleUrl('export default { version: "0.1.4" }'),
})
const { default: SettingsView } = await import(loadComponent('src/views/SettingsView.vue'))

function mountSettings(t, setupStore, ipcHandler, View = SettingsView) {
  pushedRoutes.length = 0
  globalThis.__settingsPushedRoutes = pushedRoutes
  const pinia = createPinia()
  const appStore = useAppStore(pinia)
  setupStore(appStore)
  mockIPC((command, args) => {
    if (command === 'get_cleanup_policy') return { retention_days: 30, auto_purge: false, background_index: true }
    return ipcHandler(command, args)
  })
  const app = createApp({ render: () => h(View) })
  app.use(pinia)
  app.config.globalProperties.$t = (key, params) => (params ? `${key}:${JSON.stringify(params)}` : key)
  app.mount('#app')
  t.after(() => {
    app.unmount()
    disposePinia(pinia)
    clearMocks()
    delete globalThis.__settingsPushedRoutes
  })
  return { appStore }
}

const settle = async () => { await nextTick(); await setImmediate(); await nextTick() }

test('game preferences validate the current keystroke and save the last valid edit', async t => {
  const { default: View } = await import(loadComponent('src/views/VamPrefsView.vue'))
  let saved
  mountSettings(t, store => { store.vamRootPath = 'C:/VaM' }, (command, args) => {
    if (command === 'read_vam_prefs') return { content: '{}', path: 'C:/VaM/prefs.json', exists: true }
    if (command === 'save_vam_prefs') { saved = JSON.parse(args.content); return { path: 'C:/VaM/prefs.json', backupPath: null } }
    throw new Error('Unexpected preference command ' + command)
  }, View)
  await settle()
  document.querySelector('.mode-selector [role="radio"]:last-child').click()
  await nextTick()
  const input = document.querySelector('.prefs-editor textarea')
  const save = document.querySelector('.page-actions .primary')
  for (const [value, disabled] of [['{', true], ['{"sound":1}', false]]) {
    input.value = value
    input.dispatchEvent(new dom.window.Event('input', { bubbles: true }))
    await nextTick()
    assert.equal(save.disabled, disabled)
  }
  save.click()
  await settle()
  assert.deepEqual(saved, { sound: 1 })
})

test('SettingsView hides deprecated managed-mode controls when standard AddonPackages mode is active', async t => {
  mountSettings(t, store => {
    store.vamRootPath = 'C:/VaM'
    store.managedEnabled = false
    store.installContext = {
      vamRoot: 'C:/VaM',
      realAddonDir: 'C:/VaM/AddonPackages',
      managedLibraryDir: 'C:/VaM/VAMBoxLibrary/AddonPackages',
      downloadTempDir: 'C:/VaM/AddonPackages/.VAMBoxLibrary-downloads',
      manifestPath: '',
      managedStatePath: '',
      isManaged: false,
      activeOnDemandPlanId: null,
      downloadTargetDir: 'C:/VaM/AddonPackages',
      downloadTargetPolicy: 'auto',
      downloadAfterAction: 'library_only',
      modeLabel: 'real_addon',
    }
  }, command => { throw new Error(`Unexpected command: ${command}`) })
  await settle()

  const text = document.body.textContent
  assert.equal(text.includes('settings.resourceManagement'), false)
  assert.equal(text.includes('settings.downloadTargetPolicy'), false)
  assert.equal(text.includes('settings.downloadAfterAction'), false)
  assert.ok(text.includes('C:/VaM/AddonPackages'))
})

test('SettingsView preserves legacy managed-mode recovery guidance when an existing folder is managed', async t => {
  mountSettings(t, store => {
    store.vamRootPath = 'C:/VaM'
    store.managedEnabled = true
    store.installContext = {
      vamRoot: 'C:/VaM',
      realAddonDir: 'C:/VaM/AddonPackages',
      managedLibraryDir: 'C:/VaM/VAMBoxLibrary/AddonPackages',
      downloadTempDir: 'C:/VaM/VAMBoxLibrary/.downloads',
      manifestPath: '',
      managedStatePath: '',
      isManaged: true,
      activeOnDemandPlanId: null,
      downloadTargetDir: 'C:/VaM/VAMBoxLibrary/AddonPackages',
      downloadTargetPolicy: 'managed_library',
      downloadAfterAction: 'library_only',
      modeLabel: 'managed_library',
    }
  }, command => { throw new Error(`Unexpected command: ${command}`) })
  await settle()

  const text = document.body.textContent
  assert.ok(text.includes('settings.resourceManagement'))
  assert.ok(text.includes('settings.managedLegacyNotice'))
  const restoreBtn = [...document.querySelectorAll('button')].find(btn => btn.textContent.includes('settings.managedRestoreAction'))
  assert.ok(restoreBtn)
  restoreBtn.click()
  await settle()
  assert.deepEqual(pushedRoutes, ['/migration'])
})

test('SettingsView verifies saved Hub cookies online and shows valid, expired and error outcomes', async t => {
  let mode = 'valid'
  mountSettings(t, store => {
    store.hubAuthCookie = 'xf_user=saved'
    store.hubLoggedIn = true
  }, (command, args) => {
    if (command === 'verify_hub_login_status') {
      assert.equal(args?.cookie, undefined)
      if (mode === 'valid') return { hasCookie: true, loggedIn: true, status: 'valid', username: 'CreatorOne', detail: null }
      if (mode === 'invalid') return { hasCookie: true, loggedIn: false, status: 'invalid', username: null, detail: 'HTTP 403' }
      throw new Error('offline')
    }
    throw new Error(`Unexpected command: ${command}`)
  })
  await settle()

  const verifyBtn = () => [...document.querySelectorAll('button')].find(btn => btn.textContent.includes('settings.hubVerifyBtn'))
  verifyBtn().click()
  await settle()
  assert.ok(document.body.textContent.includes('settings.hubVerifiedValidUser:{"username":"CreatorOne"}'))

  mode = 'invalid'
  verifyBtn().click()
  await settle()
  assert.ok(document.body.textContent.includes('settings.hubVerifiedInvalid'))

  mode = 'error'
  verifyBtn().click()
  await settle()
  assert.ok(document.body.textContent.includes('settings.hubVerifyFailed:{"error":"Error: offline"}'))
})

test('SettingsView checks GitHub releases and displays version diff, plugin sync warning and network errors', async t => {
  let mode = 'update'
  mountSettings(t, () => {}, (command) => {
    if (command === 'check_app_update') {
      if (mode === 'update') {
        return {
          currentVersion: '0.1.4',
          latestVersion: '0.2.0',
          hasUpdate: true,
          releaseName: 'VAM Library v0.2.0',
          releaseNotes: '修复损坏包并升级 SceneBrowser 1.3.0',
          releaseUrl: 'https://github.com/xyuqikzz/vam-library/releases/tag/v0.2.0',
          publishedAt: '2026-12-01T00:00:00Z',
          bundledPluginVersion: '1.2.0',
          latestPluginVersion: '1.3.0',
          pluginUpdateIncluded: true,
          localPluginNeedsSync: false,
        }
      }
      if (mode === 'latest') {
        return {
          currentVersion: '0.2.0',
          latestVersion: '0.2.0',
          hasUpdate: false,
          releaseName: 'v0.2.0',
          releaseNotes: '',
          releaseUrl: 'https://github.com/xyuqikzz/vam-library/releases',
          publishedAt: null,
          bundledPluginVersion: '1.3.0',
          latestPluginVersion: null,
          pluginUpdateIncluded: false,
          localPluginNeedsSync: true,
        }
      }
      throw new Error('rate limited')
    }
    throw new Error(`Unexpected command: ${command}`)
  })
  await settle()

  const checkBtn = () => [...document.querySelectorAll('button')].find(btn => btn.textContent.includes('settings.appUpdateCheck'))
  checkBtn().click()
  await settle()
  assert.ok(document.body.textContent.includes('settings.appUpdateAvailable:{"current":"0.1.4","latest":"0.2.0"}'))
  assert.ok(document.body.textContent.includes('settings.appUpdatePluginSyncVersion:{"version":"1.3.0","current":"1.2.0"}'))
  assert.ok(document.body.textContent.includes('settings.appUpdateDownload'))

  mode = 'latest'
  checkBtn().click()
  await settle()
  assert.ok(document.body.textContent.includes('settings.appUpdateLatest:{"version":"0.2.0"}'))
  assert.ok(document.body.textContent.includes('settings.appUpdateLocalPluginNeedsSync:{"version":"1.3.0"}'))

  mode = 'error'
  checkBtn().click()
  await settle()
  assert.ok(document.body.textContent.includes('settings.appUpdateFailed'))
  assert.ok(document.body.textContent.includes('rate limited'))
})
