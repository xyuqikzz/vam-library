import { componentLoader } from './helpers/vue.mjs'
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { JSDOM } from 'jsdom'
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { compileModule, moduleUrl } from './helpers/typescript.mjs'

const dom = new JSDOM('<div id="app"></div>', { url: 'http://localhost', pretendToBeVisual: true })
const globals = ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node']
for (const key of globals) globalThis[key] = dom.window[key]
globalThis.requestAnimationFrame = dom.window.requestAnimationFrame.bind(dom.window)
globalThis.getComputedStyle = dom.window.getComputedStyle.bind(dom.window)
globalThis.IntersectionObserver = class { observe() {} disconnect() {} }

const { createApp, h, nextTick, reactive, ref } = await import('vue')
const { createPinia, disposePinia } = await import('pinia')

after(() => {
  dom.window.close()
  for (const key of [
    ...globals,
    'requestAnimationFrame',
    'getComputedStyle',
    'IntersectionObserver',
    '__profAppStore',
    '__profLibraryStore',
    '__profConfirmResult',
  ]) {
    delete globalThis[key]
  }
})

const bytesUrl = await compileModule(new URL('../src/utils/bytes.ts', import.meta.url))
const replacements = {
  '@/utils/bytes': bytesUrl,
  '@/stores/app': moduleUrl('export const useAppStore = () => globalThis.__profAppStore'),
  '@/stores/localLibrary': moduleUrl('export const useLocalLibraryStore = () => globalThis.__profLibraryStore'),
  '@/composables/useConfirm': moduleUrl('export const useConfirm = () => async () => globalThis.__profConfirmResult ?? true'),
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error() {}, success() {}, warning() {}, info() {} })'),
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, params) => key + (params ? JSON.stringify(params) : "") })'),
  'vue-router': moduleUrl('export const useRouter = () => ({ push() {} }); export const useRoute = () => ({ path: "/profiles", query: {} })'),
}

const loadComponent = componentLoader(replacements)
const { default: PackageCard } = await import(loadComponent('src/components/packages/PackageCard.vue'))
const { default: ProfilesView } = await import(loadComponent('src/views/ProfilesView.vue'))

test('PackageCard shows disabled badge and muted state when enabled is false', async t => {
  const app = createApp({
    render: () => h('div', [
      h(PackageCard, {
        item: {
          id: 'Author.DisabledPkg.1',
          name: 'DisabledPkg',
          creator: 'Author',
          version: 1,
          size_bytes: 2048,
          resource_types: ['scene'],
          enabled: false,
        },
      }),
      h(PackageCard, {
        item: {
          id: 'Author.EnabledPkg.1',
          name: 'EnabledPkg',
          creator: 'Author',
          version: 1,
          size_bytes: 2048,
          resource_types: ['scene'],
          enabled: true,
        },
      }),
    ]),
  })
  app.mount('#app')
  t.after(() => app.unmount())
  await nextTick()

  const cards = [...document.querySelectorAll('.package-card')]
  assert.equal(cards.length, 2)
  assert.ok(cards[0].classList.contains('is-disabled'))
  assert.ok(cards[0].querySelector('.package-disabled'))
  assert.ok(!cards[1].classList.contains('is-disabled'))
  assert.equal(cards[1].querySelector('.package-disabled'), null)
})

test('ProfilesView previews dependency closure, applies profile and rolls back snapshot', async t => {
  const calls = []
  globalThis.__profConfirmResult = true
  globalThis.__profAppStore = reactive({
    vamRootPath: ref('E:/VaM'),
  })
  globalThis.__profLibraryStore = reactive({
    packages: ref([
      {
        id: 'Author.SceneA.1',
        name: 'SceneA',
        creator: 'Author',
        version: 1,
        file_path: 'E:/VaM/AddonPackages/Author.SceneA.1.var',
        size_bytes: 1024,
        resource_types: ['scene'],
        dependency_count: 1,
        dependents_count: 0,
        content_count: 2,
        created_time: '2026-01-01T00:00:00Z',
        scan_time: '2026-01-01T00:00:00Z',
        tags: [],
        enabled: true,
      },
      {
        id: 'Lib.Base.1',
        name: 'Base',
        creator: 'Lib',
        version: 1,
        file_path: 'E:/VaM/AddonPackages/Lib.Base.1.var.disabled',
        size_bytes: 512,
        resource_types: ['asset'],
        dependency_count: 0,
        dependents_count: 1,
        content_count: 1,
        created_time: '2026-01-01T00:00:00Z',
        scan_time: '2026-01-01T00:00:00Z',
        tags: [],
        enabled: false,
      },
      {
        id: 'Other.Unused.1',
        name: 'Unused',
        creator: 'Other',
        version: 1,
        file_path: 'E:/VaM/AddonPackages/Other.Unused.1.var',
        size_bytes: 512,
        resource_types: ['clothing'],
        dependency_count: 0,
        dependents_count: 0,
        content_count: 1,
        created_time: '2026-01-01T00:00:00Z',
        scan_time: '2026-01-01T00:00:00Z',
        tags: [],
        enabled: true,
      },
    ]),
    async ensureLoaded() {},
    async refreshAll() {},
  })

  let snapshot = null
  mockIPC((command, args) => {
    calls.push({ command, args })
    if (command === 'list_scene_profiles') {
      return [
        {
          id: 'prof_1',
          name: 'Night Set',
          description: 'Light profile',
          packageIds: ['Author.SceneA.1'],
          createdAt: '2026-01-01T00:00:00Z',
          updatedAt: '2026-01-01T00:00:00Z',
        },
      ]
    }
    if (command === 'get_last_profile_snapshot') return snapshot
    if (command === 'preview_scene_profile') {
      return {
        rootPackageIds: ['Author.SceneA.1'],
        dependencyPackageIds: ['Lib.Base.1'],
        requiredPackageIds: ['Author.SceneA.1', 'Lib.Base.1'],
        toEnableIds: ['Lib.Base.1'],
        toDisableIds: ['Other.Unused.1'],
        alreadyEnabledCount: 1,
        alreadyDisabledCount: 0,
        totalPackageCount: 3,
        missingDependencies: [],
      }
    }
    if (command === 'apply_scene_profile') {
      snapshot = {
        appliedAt: '2026-01-02T00:00:00Z',
        profileId: 'prof_1',
        profileName: 'Night Set',
        enabledCount: 1,
        disabledCount: 1,
        changes: [
          { packageId: 'Lib.Base.1', fromPath: 'a.var.disabled', toPath: 'a.var', wasEnabled: false },
          { packageId: 'Other.Unused.1', fromPath: 'b.var', toPath: 'b.var.disabled', wasEnabled: true },
        ],
      }
      return {
        profileName: 'Night Set',
        enabledCount: 1,
        disabledCount: 1,
        changedFileCount: 2,
        hasRollbackSnapshot: true,
      }
    }
    if (command === 'rollback_last_scene_profile') {
      snapshot = null
      return {
        profileName: 'Night Set',
        enabledCount: 1,
        disabledCount: 1,
        changedFileCount: 2,
        hasRollbackSnapshot: false,
      }
    }
    throw new Error(`Unexpected command: ${command}`)
  })

  const pinia = createPinia()
  const app = createApp({ render: () => h(ProfilesView) })
  app.use(pinia)
  app.mount('#app')
  t.after(() => { app.unmount(); disposePinia(pinia); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick(); await setImmediate(); await nextTick()

  assert.ok(calls.some(c => c.command === 'preview_scene_profile'), 'should compute dependency closure preview')
  assert.ok(document.body.textContent.includes('Night Set'))

  // 打开应用确认弹窗并确认应用
  const applyBtn = document.querySelector('.apply-profile-btn')
  assert.ok(applyBtn && !applyBtn.disabled)
  applyBtn.click()
  await nextTick()

  const confirmApplyBtn = document.querySelector('.confirm-apply-profile-btn')
  assert.ok(confirmApplyBtn)
  confirmApplyBtn.click()
  await nextTick(); await setImmediate(); await nextTick(); await setImmediate(); await nextTick()

  assert.ok(calls.some(c => c.command === 'apply_scene_profile'))
  assert.ok(document.querySelector('.rollback-banner'), 'rollback banner should appear after applying profile')

  // 点击一键回滚
  const rollbackBtn = document.querySelector('.rollback-profile-btn')
  assert.ok(rollbackBtn)
  rollbackBtn.click()
  await nextTick(); await setImmediate(); await nextTick(); await setImmediate(); await nextTick()

  assert.ok(calls.some(c => c.command === 'rollback_last_scene_profile'))
  assert.equal(document.querySelector('.rollback-banner'), null)
})
