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
    '__largeAppStore',
    '__largeLibStore',
  ]) {
    delete globalThis[key]
  }
})

const bytesUrl = await compileModule(new URL('../src/utils/bytes.ts', import.meta.url))
const emptyStub = moduleUrl('export default { render: () => null }')
const replacements = {
  '@/utils/bytes': bytesUrl,
  '@/utils/hubFiles': await compileModule(new URL('../src/utils/hubFiles.ts', import.meta.url), { './bytes': bytesUrl }),
  '@/stores/app': moduleUrl('export const useAppStore = () => globalThis.__largeAppStore'),
  '@/stores/localLibrary': moduleUrl('export const useLocalLibraryStore = () => globalThis.__largeLibStore'),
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
const { default: StatisticsView } = await import(loadComponent('src/views/StatisticsView.vue'))

test('PackagesView delegates filtering and server-side pagination to query_packages_page', async t => {
  const queries = []
  globalThis.__largeAppStore = reactive({
    vamRootPath: ref('E:/VaM'),
    isScanning: ref(false),
    searchQuery: ref(''),
    async startScan() {},
  })
  globalThis.__largeLibStore = reactive({
    packages: ref([]),
    packageFolders: ref([]),
    allTags: ref(['精选']),
    missingDependencies: ref([{ package_id: 'Author.SceneA.1' }]),
    corruptedPackages: ref([]),
    async ensureLoaded() {},
    async refreshAll() {},
    updatePackageTags() {},
  })

  mockIPC((command, args) => {
    if (command === 'query_packages_page') {
      queries.push(args.query)
      const isSecondPage = args.query.page === 2
      return {
        items: [
          {
            id: isSecondPage ? 'Author.PageTwo.1' : 'Author.SceneA.1',
            name: isSecondPage ? 'PageTwo' : 'SceneA',
            creator: 'Author',
            version: 1,
            file_path: 'E:/VaM/AddonPackages/Author.SceneA.1.var',
            size_bytes: 50 * 1024 * 1024,
            resource_types: ['scene'],
            dependency_count: 1,
            dependents_count: 0,
            content_count: 2,
            created_time: '2026-01-01T00:00:00Z',
            scan_time: '2026-01-01T00:00:00Z',
            tags: ['精选'],
            enabled: true,
          },
        ],
        total: 150,
        page: args.query.page,
        pageSize: args.query.pageSize,
        totalLibraryCount: 5000,
        totalSizeBytes: 5000 * 1024 * 1024,
        disabledCount: 12,
        typeCounts: { all: 5000, scene: 1200 },
        tagCounts: { 精选: 40 },
        usedFts: Boolean(args.query.search),
      }
    }
    if (command === 'get_package_thumbnails') return args.packageIds.map(packageId => ({ packageId, path: null, cached: true }))
    throw new Error(`Unexpected command: ${command}`)
  })

  const pinia = createPinia()
  const app = createApp({ render: () => h(PackagesView) })
  app.use(pinia)
  app.mount('#app')
  t.after(() => { app.unmount(); disposePinia(pinia); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  assert.ok(queries.length >= 1)
  assert.ok(document.body.textContent.includes('SceneA'))
  assert.ok(document.body.textContent.includes('1-1 / 150'))

  // 触发缺失依赖筛选与体积区间筛选
  document.querySelector('.missing-deps-filter-chip button').click()
  const trigger = document.querySelector('.size-range-select .ui-select-trigger')
  assert.ok(trigger)
  trigger.click()
  await nextTick(); await nextTick()
  const option = [...document.querySelectorAll('.ui-select-panel .ui-select-option')].find(el => el.textContent.trim() === 'packages.sizeFilter10To100')
  assert.ok(option)
  option.click()
  await nextTick(); await setImmediate(); await nextTick()

  const latest = queries.at(-1)
  assert.equal(latest.missingDepsOnly, true)
  assert.equal(latest.minSizeBytes, 10 * 1024 * 1024)
  assert.equal(latest.maxSizeBytes, 100 * 1024 * 1024 - 1)
})

test('StatisticsView renders SQL-aggregated metrics from get_library_statistics', async t => {
  globalThis.__largeAppStore = reactive({
    vamRootPath: ref('E:/VaM'),
  })
  mockIPC((command, args) => {
    if (command === 'get_library_statistics') {
      assert.equal(args.vamRoot, 'E:/VaM')
      return {
        totalPackages: 4200,
        totalSizeBytes: 42 * 1024 * 1024 * 1024,
        averageSizeBytes: 10 * 1024 * 1024,
        disabledPackages: 88,
        directoryRows: [{ name: 'Scenes', count: 1200, sizeBytes: 20 * 1024 * 1024 * 1024 }],
        categoryRows: [{ resourceType: 'scene', count: 1500 }],
        health: { fileNameIssues: 1, unknownTypeCount: 2, emptyContentCount: 3 },
        topCreators: [{ creator: 'TopCreator', count: 350 }],
        sizeDistribution: [{ label: '10-50MB', count: 1000 }],
      }
    }
    throw new Error(`Unexpected command: ${command}`)
  })

  const pinia = createPinia()
  const app = createApp({ render: () => h(StatisticsView) })
  app.config.globalProperties.$t = (key, params) => key + (params ? JSON.stringify(params) : '')
  app.use(pinia)
  app.mount('#app')
  t.after(() => { app.unmount(); disposePinia(pinia); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  assert.ok(document.body.textContent.includes('4,200') || document.body.textContent.includes('4200'))
  assert.ok(document.body.textContent.includes('Scenes'))
})
