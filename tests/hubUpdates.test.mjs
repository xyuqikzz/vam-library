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
const { createApp, h, nextTick, reactive } = await import('vue')

after(() => {
  dom.window.close()
  for (const key of [...globals, 'requestAnimationFrame', '__hubUpdApp', '__hubUpdQueued', '__hubUpdToasts']) delete globalThis[key]
})

const bytesUrl = await compileModule(new URL('../src/utils/bytes.ts', import.meta.url))
const replacements = {
  '@/utils/bytes': bytesUrl,
  '@/stores/app': moduleUrl('export const useAppStore = () => globalThis.__hubUpdApp'),
  '@/stores/download': moduleUrl('export const useDownloadStore = () => ({ addItems: async items => { globalThis.__hubUpdQueued.push(...items); return [] } })'),
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error(m) { globalThis.__hubUpdToasts.push(["error", m]) }, success(m) { globalThis.__hubUpdToasts.push(["success", m]) }, warning() {}, info() {} })'),
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, params) => key + (params ? JSON.stringify(params) : "") })'),
  'vue-router': moduleUrl('export const useRouter = () => ({ push() {} }); export const useRoute = () => ({ path: "/online", query: {} })'),
}

const loadComponent = componentLoader(replacements)
const { default: HubUpdatesPanel } = await import(loadComponent('src/components/HubUpdatesPanel.vue'))

test('hub updates panel checks updates, filters by type/creator, ignores and queues with trash_old_versions', async t => {
  globalThis.__hubUpdApp = reactive({ vamRootPath: 'E:/VaM' })
  globalThis.__hubUpdQueued = []
  globalThis.__hubUpdToasts = []
  const calls = []
  let ignores = []

  mockIPC((command, args) => {
    calls.push({ command, args })
    if (command === 'list_hub_update_ignores') return ignores
    if (command === 'check_hub_updates') {
      return {
        checkedCount: 3,
        totalCandidates: 3,
        notFoundCount: 1,
        errorCount: 0,
        ignoredCount: 0,
        cancelled: false,
        updates: [
          {
            packageKey: 'alice.look',
            creator: 'Alice',
            name: 'Look',
            resourceTypes: ['appearance'],
            installedVersion: 1,
            installedPackageId: 'Alice.Look.1',
            installedSizeBytes: 1024,
            latestVersion: 3,
            latestFilename: 'Alice.Look.3.var',
            latestSizeBytes: 3072,
            sizeDeltaBytes: 2048,
            downloadUrl: 'https://hub.virtamate.com/dl/alice-3',
            resourceId: '101',
            title: 'Alice Look',
            ignoredMode: null,
            pinnedBy: ['User.Scene.1'],
          },
          {
            packageKey: 'bob.dress',
            creator: 'Bob',
            name: 'Dress',
            resourceTypes: ['clothing'],
            installedVersion: 2,
            installedPackageId: 'Bob.Dress.2',
            installedSizeBytes: 4096,
            latestVersion: 4,
            latestFilename: 'Bob.Dress.4.var',
            latestSizeBytes: 2048,
            sizeDeltaBytes: -2048,
            downloadUrl: 'https://hub.virtamate.com/dl/bob-4',
            resourceId: '202',
            title: 'Bob Dress',
            ignoredMode: null,
            pinnedBy: [],
          },
        ],
      }
    }
    if (command === 'set_hub_update_ignore') {
      ignores = [...ignores, { packageKey: args.packageKey, ignoredVersion: args.ignoredVersion, createdAt: '2026-01-01' }]
      return ignores
    }
    if (command === 'remove_hub_update_ignore') {
      ignores = ignores.filter(e => e.packageKey !== args.packageKey)
      return ignores
    }
    throw new Error(`Unexpected command: ${command}`)
  })

  const app = createApp({ render: () => h(HubUpdatesPanel) })
  app.mount('#app')
  t.after(() => { app.unmount(); clearMocks() })
  const settle = async () => { await nextTick(); await setImmediate(); await nextTick() }
  await settle()

  const findBtn = text => [...document.querySelectorAll('button')].find(el => el.textContent.includes(text))
  findBtn('online.updates.check').click()
  await settle()

  const rowNames = () => [...document.querySelectorAll('.update-name')].map(el => el.textContent)
  assert.deepEqual(rowNames(), ['Look', 'Dress'])
  assert.match(document.querySelector('.update-pinned-note').textContent, /User\.Scene\.1/)
  // 确认更新检测面板使用自定义 UiSelect，不再使用原生 <select>
  assert.equal(document.querySelectorAll('select').length, 0)
  const typeTrigger = document.querySelectorAll('.updates-select .ui-select-trigger')[0]
  typeTrigger.click()
  await nextTick(); await nextTick()
  const appearanceOpt = [...document.querySelectorAll('.ui-select-panel .ui-select-option')].find(el => el.textContent.includes('resourceType.appearance'))
  assert.ok(appearanceOpt)
  appearanceOpt.click()
  await nextTick()
  assert.deepEqual(rowNames(), ['Look'])
  typeTrigger.click()
  await nextTick(); await nextTick()
  const allTypesOpt = [...document.querySelectorAll('.ui-select-panel .ui-select-option')].find(el => el.textContent.includes('online.updates.allTypes'))
  allTypesOpt.click()
  await nextTick()
  assert.deepEqual(rowNames(), ['Look', 'Dress'])

  // 忽略 Bob.Dress v4
  findBtn('online.updates.ignoreVersion{"version":4}').click()
  await settle()
  assert.deepEqual(rowNames(), ['Look'])

  // 勾选「下载完成后将旧版移入回收站」并加入下载队列
  document.querySelector('.updates-options-row input[type="checkbox"]').click()
  await nextTick()
  findBtn('online.updates.queueOne').click()
  await settle()
  assert.equal(globalThis.__hubUpdQueued.length, 1)
  assert.equal(globalThis.__hubUpdQueued[0].filename, 'Alice.Look.3.var')
  assert.equal(globalThis.__hubUpdQueued[0].trash_old_versions, true)

  // 从已忽略列表中恢复 Bob.Dress
  findBtn('online.updates.unignore').click()
  await settle()
  assert.deepEqual(rowNames(), ['Look', 'Dress'])
})
