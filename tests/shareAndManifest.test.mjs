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
    'IntersectionObserver',
    '__shareDialogOpenResult',
    '__shareDialogSaveResult',
    '__depAppStore',
    '__depLibraryStore',
    '__depDownloadStore',
  ]) {
    delete globalThis[key]
  }
})

const bytesUrl = await compileModule(new URL('../src/utils/bytes.ts', import.meta.url))
const hubFilesUrl = await compileModule(new URL('../src/utils/hubFiles.ts', import.meta.url), { './bytes': bytesUrl })

const replacements = {
  '@/utils/bytes': bytesUrl,
  '@/utils/hubFiles': hubFilesUrl,
  '@tauri-apps/plugin-dialog': moduleUrl(`
    export const open = async () => globalThis.__shareDialogOpenResult ?? null
    export const save = async () => globalThis.__shareDialogSaveResult ?? null
  `),
  '@tauri-apps/plugin-opener': moduleUrl('export const revealItemInDir = async () => {}'),
  '@tauri-apps/api/event': moduleUrl('export const listen = async () => () => {}'),
  '@/stores/app': moduleUrl('export const useAppStore = () => globalThis.__depAppStore'),
  '@/stores/localLibrary': moduleUrl('export const useLocalLibraryStore = () => globalThis.__depLibraryStore'),
  '@/stores/download': moduleUrl('export const useDownloadStore = () => globalThis.__depDownloadStore'),
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error() {}, success() {}, warning() {}, info() {} })'),
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, params) => key + (params ? JSON.stringify(params) : ""), locale: { value: "zh-CN" } })'),
  'vue-router': moduleUrl('export const useRouter = () => ({ push() {} }); export const useRoute = () => ({ path: "/dependency-completion", query: {} })'),
}

const loadComponent = componentLoader(replacements)
const { default: ShareModal } = await import(loadComponent('src/components/ShareModal.vue'))
const { default: DependencyCompletionView } = await import(loadComponent('src/views/DependencyCompletionView.vue'))

test('ShareModal supports batch tag sharing and invokes batch preview and export commands', async t => {
  const calls = []
  globalThis.__shareDialogSaveResult = 'E:/Exports/tag_featured_shared.zip'
  mockIPC((command, args) => {
    calls.push({ command, args })
    if (command === 'get_batch_share_preview') {
      return {
        package_id: 'Author.SceneA.1',
        root_package_ids: ['Author.SceneA.1', 'Author.SceneB.1'],
        dependencies: [
          { id: 'Author.SceneA.1', creator: 'Author', name: 'SceneA', version: 1, size_bytes: 1024, file_path: 'E:/VaM/Author.SceneA.1.var' },
          { id: 'Author.SceneB.1', creator: 'Author', name: 'SceneB', version: 1, size_bytes: 2048, file_path: 'E:/VaM/Author.SceneB.1.var' },
          { id: 'Lib.SharedDep.2', creator: 'Lib', name: 'SharedDep', version: 2, size_bytes: 512, file_path: 'E:/VaM/Lib.SharedDep.2.var' },
        ],
        missing_dependencies: [],
        total_size_bytes: 3584,
        total_files: 3,
        excluded_count: 0,
      }
    }
    if (command === 'export_batch_share_zip') return null
    throw new Error(`Unexpected command: ${command}`)
  })

  const app = createApp({
    render: () => h(ShareModal, { visible: true, tags: ['精选'] }),
  })
  app.config.globalProperties.$t = (key, params) => key + (params ? JSON.stringify(params) : '')
  app.mount('#app')
  t.after(() => { app.unmount(); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  assert.equal(calls[0]?.command, 'get_batch_share_preview')
  assert.deepEqual(calls[0]?.args?.tags, ['精选'])
  const scopeText = document.querySelector('.share-scope-note')?.textContent || ''
  assert.ok(scopeText.includes('share.selectedTagSummary'), 'should render tag share scope note')
  const manifestHint = document.querySelector('.share-manifest-hint')?.textContent || ''
  assert.ok(manifestHint.includes('share.manifestIncludedHint'), 'should explain embedded manifest file')
  assert.equal(document.querySelectorAll('.item-tag').length, 2, 'should mark both root packages')

  const confirmBtn = [...document.querySelectorAll('button')].find(btn => btn.textContent?.includes('share.confirmBtn'))
  assert.ok(confirmBtn, 'confirm share button should exist')
  confirmBtn.click()
  await nextTick(); await setImmediate(); await nextTick()

  const exportCall = calls.find(c => c.command === 'export_batch_share_zip')
  assert.ok(exportCall, 'should invoke export_batch_share_zip')
  assert.deepEqual(exportCall.args.tags, ['精选'])
  assert.equal(exportCall.args.targetZipPath, 'E:/Exports/tag_featured_shared.zip')
})

test('DependencyCompletionView imports external manifest/scene and feeds gaps into Hub completion', async t => {
  const addedDownloads = []
  globalThis.__shareDialogOpenResult = 'E:/Downloads/friend_scene.json'
  globalThis.__depAppStore = reactive({ vamRootPath: ref('E:/VaM') })
  globalThis.__depLibraryStore = reactive({
    loading: ref(false),
    missingDependencies: ref([]),
    async ensureLoaded() {},
    async refreshAll() {},
  })
  globalThis.__depDownloadStore = {
    async addItems(items) {
      addedDownloads.push(...items)
      return items.map(item => ({ Added: item.id }))
    },
  }

  mockIPC((command, args) => {
    if (command === 'analyze_external_dependency_source') {
      assert.equal(args.filePath, 'E:/Downloads/friend_scene.json')
      return {
        sourcePath: 'E:/Downloads/friend_scene.json',
        sourceName: 'friend_scene.json',
        sourceKind: 'json_scene',
        totalReferenced: 2,
        satisfiedCount: 1,
        missingItems: [
          {
            package_id: 'friend_scene.json',
            depends_on_id: 'HubAuthor.HairPack.3',
            required_version: '3',
            dependent_package: 'friend_scene.json',
            status: 'missing',
            installed_version: null,
          },
        ],
      }
    }
    if (command === 'fetch_hub_package_info') {
      return {
        title: 'HairPack',
        username: 'HubAuthor',
        hubFiles: [
          {
            filename: 'HubAuthor.HairPack.3.var',
            urlHosted: 'https://hub.virtamate.com/download/hairpack-3',
            file_size: '20480',
          },
        ],
      }
    }
    throw new Error(`Unexpected command: ${command}`)
  })

  const pinia = createPinia()
  const app = createApp({ render: () => h(DependencyCompletionView) })
  app.use(pinia)
  app.mount('#app')
  t.after(() => { app.unmount(); disposePinia(pinia); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  // 导入外部场景文件
  const importBtn = document.querySelector('.import-source-btn')
  assert.ok(importBtn, 'import button should exist')
  importBtn.click()
  await nextTick(); await setImmediate(); await nextTick()

  assert.ok(document.querySelector('.imported-banner'), 'imported banner should render')
  assert.ok(document.body.textContent.includes('friend_scene.json'))
  assert.ok(document.body.textContent.includes('HubAuthor.HairPack'))

  // 点击「查找下载」并将匹配结果推送至下载队列
  const findBtn = [...document.querySelectorAll('button')].find(btn => btn.textContent?.includes('depCompletion.findDownloads'))
  assert.ok(findBtn && !findBtn.disabled, 'findDownloads should be enabled for imported gaps')
  findBtn.click()
  await nextTick(); await setImmediate(); await nextTick()

  const downloadBtn = [...document.querySelectorAll('button')].find(btn => btn.textContent?.includes('depCompletion.modal.downloadRequired'))
  assert.ok(downloadBtn && !downloadBtn.disabled, 'download button in modal should be enabled')
  downloadBtn.click()
  await nextTick(); await setImmediate(); await nextTick()

  assert.equal(addedDownloads.length, 1)
  assert.equal(addedDownloads[0].id, 'HubAuthor.HairPack.3')

  // 点击返回全库检查后横幅消失
  const clearBtn = [...document.querySelectorAll('button')].find(btn => btn.textContent?.includes('depCompletion.importBannerClear'))
  assert.ok(clearBtn)
  clearBtn.click()
  await nextTick()
  assert.equal(document.querySelector('.imported-banner'), null)
})
