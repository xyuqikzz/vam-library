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
  for (const key of [...globals, 'requestAnimationFrame', 'IntersectionObserver', '__pkgViewApp', '__pkgViewLibrary']) delete globalThis[key]
})

const bytesUrl = await compileModule(new URL('../src/utils/bytes.ts', import.meta.url))
const appUrl = moduleUrl('export const useAppStore = () => globalThis.__pkgViewApp')
const libraryUrl = moduleUrl('export const useLocalLibraryStore = () => globalThis.__pkgViewLibrary')
const emptyStub = moduleUrl('export default { render: () => null }')

const replacements = {
  '@/utils/bytes': bytesUrl,
  '@/utils/hubFiles': await compileModule(new URL('../src/utils/hubFiles.ts', import.meta.url), { './bytes': bytesUrl }),
  '@/stores/app': appUrl,
  '@/stores/localLibrary': libraryUrl,
  '@/stores/favorites': moduleUrl('export const useFavoritesStore = () => ({ countFor: () => 0, error: "", refresh: async () => {} })'),
  '@/stores/cleanup': moduleUrl('export const useCleanupStore = () => ({ selected: new Set(), protectedIds: new Set(), markMap: new Map() })'),
  '@/stores/download': moduleUrl('export const useDownloadStore = () => ({ addItems: async () => [] })'),
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error() {}, success() {}, warning() {}, info() {} })'),
  '@/components/ShareModal.vue': emptyStub,
  '@/components/PackageSceneExtractor.vue': emptyStub,
  '@/components/CleanupToolbar.vue': emptyStub,
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, params) => key + (params ? JSON.stringify(params) : "") })'),
  'vue-router': moduleUrl('export const useRouter = () => ({ push() {} }); export const useRoute = () => ({ path: "/packages", query: {} })'),
}

const loadComponent = componentLoader(replacements)
const { default: PackagesView } = await import(loadComponent('src/views/PackagesView.vue'))

test('packages view filters by tag via the tag menu and clears tag filters', async t => {
  const packages = [
    {
      id: 'Author.SceneA.1', name: 'SceneA', creator: 'Author', version: 1,
      file_path: 'E:/VaM/AddonPackages/Author.SceneA.1.var', size_bytes: 1000,
      resource_types: ['scene'], dependency_count: 0, dependents_count: 0, content_count: 1,
      created_time: '2026-01-01T00:00:00Z', scan_time: '2026-01-02T00:00:00Z', tags: ['精选', '夜场'],
    },
    {
      id: 'Author.DressB.1', name: 'DressB', creator: 'Author', version: 1,
      file_path: 'E:/VaM/AddonPackages/Author.DressB.1.var', size_bytes: 2000,
      resource_types: ['clothing'], dependency_count: 0, dependents_count: 0, content_count: 1,
      created_time: '2026-01-01T00:00:00Z', scan_time: '2026-01-01T00:00:00Z', tags: ['服装'],
    },
  ]
  globalThis.__pkgViewApp = reactive({
    vamRootPath: ref('E:/VaM'),
    isScanning: ref(false),
    searchQuery: ref(''),
    async startScan() {},
  })
  globalThis.__pkgViewLibrary = reactive({
    packages: ref(packages),
    packageFolders: ref([]),
    allTags: ref(['服装', '精选', '夜场']),
    missingDependencies: ref([]),
    corruptedPackages: ref([]),
    async ensureLoaded() {},
    async refreshAll() {},
    updatePackageTags(id, tags) {
      this.packages = this.packages.map(pkg => pkg.id === id ? { ...pkg, tags } : pkg)
    },
  })
  mockIPC((command, args) => {
    if (command === 'get_package_thumbnails') return args.packageIds.map(packageId => ({ packageId, path: null, cached: true }))
    if (command === 'get_package_thumbnail') return null
    throw new Error(`Unexpected command: ${command}`)
  })

  const pinia = createPinia()
  const app = createApp({ render: () => h(PackagesView) })
  app.use(pinia)
  app.mount('#app')
  t.after(() => { app.unmount(); disposePinia(pinia); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  const cardNames = () => [...document.querySelectorAll('.card-hit-target')].map(el => el.getAttribute('aria-label'))
  assert.deepEqual(cardNames(), ['SceneA', 'DressB'])

  document.querySelector('.tag-filter-trigger').click()
  await nextTick(); await nextTick()
  const menuItems = [...document.querySelectorAll('[role="menuitemradio"]')]
  const target = menuItems.find(el => el.textContent.includes('精选'))
  assert.ok(target, 'tag menu should list available tags')
  target.click()
  await nextTick(); await nextTick()
  assert.deepEqual(cardNames(), ['SceneA'])

  // 切回全部标签
  document.querySelector('.tag-filter-trigger').click()
  await nextTick(); await nextTick()
  const allOption = [...document.querySelectorAll('[role="menuitemradio"]')].find(el => el.textContent.includes('packages.tagFilterAll'))
  allOption.click()
  await nextTick(); await nextTick()
  assert.deepEqual(cardNames(), ['SceneA', 'DressB'])
})
