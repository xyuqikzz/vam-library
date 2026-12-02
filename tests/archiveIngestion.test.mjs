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
globalThis.localStorage = dom.window.localStorage
dom.window.HTMLElement.prototype.scrollIntoView = function () {}
dom.window.HTMLDialogElement.prototype.showModal = function () { this.open = true }
dom.window.HTMLDialogElement.prototype.close = function () { this.open = false }

const { createApp, h, nextTick, reactive, ref } = await import('vue')
const { createPinia, disposePinia } = await import('pinia')

after(() => {
  dom.window.close()
  for (const key of [
    ...globals,
    'requestAnimationFrame',
    'getComputedStyle',
    'localStorage',
    '__ingDialogOpenResult',
    '__ingAppStore',
    '__ingStore',
    '__ingRouterPushes',
  ]) {
    delete globalThis[key]
  }
})

const bytesUrl = await compileModule(new URL('../src/utils/bytes.ts', import.meta.url))
const replacements = {
  '@/utils/bytes': bytesUrl,
  '@tauri-apps/plugin-dialog': moduleUrl('export const open = async () => globalThis.__ingDialogOpenResult ?? null'),
  '@tauri-apps/api/event': moduleUrl('export const listen = async () => () => {}'),
  '@/stores/app': moduleUrl('export const useAppStore = () => globalThis.__ingAppStore'),
  '@/stores/ingestion': moduleUrl('export const useIngestionStore = () => globalThis.__ingStore'),
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error() {}, success() {}, warning() {}, info() {} })'),
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, params) => key + (params ? JSON.stringify(params) : ""), locale: { value: "zh-CN" } })'),
  'vue-router': moduleUrl(`
    export const onBeforeRouteLeave = () => {}
    export const useRoute = () => ({ name: 'ingestion', path: '/ingestion' })
    export const useRouter = () => ({
      currentRoute: { value: { name: 'ingestion' } },
      async push(to) { globalThis.__ingRouterPushes.push(to); return undefined },
    })
  `),
}

const loadComponent = componentLoader(replacements)
const { default: IngestionView } = await import(loadComponent('src/views/IngestionView.vue'))
const { default: ExternalImportPrompt } = await import(loadComponent('src/components/ExternalImportPrompt.vue'))

test('IngestionView selects archives, shows extraction summary, cancels temp dir and explains missing 7z', async t => {
  const calls = []
  globalThis.__ingRouterPushes = []
  globalThis.__ingDialogOpenResult = ['E:/Downloads/bundle.zip']
  globalThis.__ingAppStore = reactive({
    vamRootPath: 'E:/VaM',
    installContext: { realAddonDir: 'E:/VaM/AddonPackages' },
  })
  globalThis.__ingStore = reactive({
    commonPaths: [],
    selection: null,
    busy: false,
    addCommonPath() {},
  })

  let failMissingExtractor = false
  mockIPC((command, args) => {
    calls.push({ command, args })
    if (command === 'preview_ingestion') {
      if (failMissingExtractor) {
        throw new Error('INGESTION_MISSING_EXTRACTOR: 7z 不可用')
      }
      return {
        plan_id: 'ing_archive_1',
        source_dir: '',
        target_dir: 'E:/VaM/AddonPackages',
        total_files: 1,
        move_count: 1,
        retire_count: 0,
        skipped: 0,
        warnings: [],
        repair_checked: false,
        repair_issues: [],
        extracted_archive_count: 1,
        extracted_var_count: 1,
        nested_archive_count: 1,
        groups: [
          {
            package_id: 'Author.Pack.1',
            source: 'C:/Temp/vam_box_ingestion/Author.Pack.1.var',
            destination: 'E:/VaM/AddonPackages/Author.Pack.1.var',
            incoming: true,
            repair: null,
            retired: [],
          },
        ],
      }
    }
    if (command === 'get_ingestion_resource') {
      return {
        id: 'Author.Pack.1',
        creator: 'Author',
        name: 'Pack',
        version: 1,
        size_bytes: 1024,
        resource_types: ['scene'],
        description: null,
        dependencies: [],
        content_count: 1,
        thumbnail: null,
        thumbnail_error: null,
      }
    }
    if (command === 'cancel_ingestion_preview') return null
    throw new Error(`Unexpected command: ${command}`)
  })

  const pinia = createPinia()
  const app = createApp({ render: () => h(IngestionView) })
  app.config.globalProperties.$t = key => key
  app.use(pinia)
  app.mount('#app')
  t.after(() => { app.unmount(); disposePinia(pinia); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  // 选择压缩包文件
  const pickFilesBtn = document.querySelector('.choose-files-btn')
  assert.ok(pickFilesBtn, 'choose files/archives button should render')
  pickFilesBtn.click()
  await nextTick(); await setImmediate(); await nextTick()
  assert.ok(document.body.textContent.includes('E:/Downloads/bundle.zip'))

  // 点击预览并验证压缩包摘要提示条
  const previewBtn = [...document.querySelectorAll('button')].find(btn => btn.textContent?.includes('ingestion.preview'))
  assert.ok(previewBtn && !previewBtn.disabled)
  previewBtn.click()
  await nextTick(); await setImmediate(); await nextTick()

  const archiveNote = document.querySelector('.ingestion-archive-note')
  assert.ok(archiveNote, 'preview modal should display archive extraction summary')
  assert.ok(archiveNote.textContent.includes('ingestion.archiveExtractedNestedSummary'))

  // 关闭预览时应通知后端清理临时解压目录
  const cancelBtn = [...document.querySelectorAll('.ingestion-preview-modal footer button')].find(btn => btn.textContent?.includes('common.cancel'))
  assert.ok(cancelBtn)
  cancelBtn.click()
  await nextTick(); await setImmediate(); await nextTick()
  assert.ok(calls.some(c => c.command === 'cancel_ingestion_preview'), 'closing preview should clean up staging temp dir')

  // 当缺少 7z 解压工具时展示明确指引卡片
  failMissingExtractor = true
  previewBtn.click()
  await nextTick(); await setImmediate(); await nextTick()
  const alertEl = document.querySelector('.missing-extractor-alert')
  assert.ok(alertEl, 'should render missing extractor alert')
  assert.ok(alertEl.textContent.includes('ingestion.missingExtractorTitle'))
})

test('ExternalImportPrompt recognizes dropped archives and forwards them to ingestion', async t => {
  globalThis.__ingRouterPushes = []
  globalThis.__ingAppStore = reactive({
    vamRootPath: 'E:/VaM',
    installContext: { realAddonDir: 'E:/VaM/AddonPackages' },
  })
  globalThis.__ingStore = reactive({
    selection: null,
    busy: false,
  })
  mockIPC((command) => {
    if (command === 'take_external_import_requests') {
      return [['E:/Downloads/scene_pack.7z', 'E:/Downloads/Author.Extra.1.var']]
    }
    throw new Error(`Unexpected command: ${command}`)
  })

  const pinia = createPinia()
  const app = createApp({ render: () => h(ExternalImportPrompt, { ready: true }) })
  app.use(pinia)
  app.mount('#app')
  t.after(() => { app.unmount(); disposePinia(pinia); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  assert.ok(document.body.textContent.includes('ingestion.externalArchiveTitle'))
  assert.ok(document.body.textContent.includes('ingestion.externalArchiveHelp'))

  const previewBtn = [...document.querySelectorAll('button')].find(btn => btn.textContent?.includes('ingestion.preview'))
  assert.ok(previewBtn)
  previewBtn.click()
  await nextTick(); await setImmediate(); await nextTick()

  assert.deepEqual(globalThis.__ingRouterPushes, ['/ingestion'])
  assert.deepEqual(globalThis.__ingStore.selection?.files, ['E:/Downloads/scene_pack.7z', 'E:/Downloads/Author.Extra.1.var'])
})
