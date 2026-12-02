import { componentLoader } from './helpers/vue.mjs'
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { JSDOM } from 'jsdom'
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { moduleUrl } from './helpers/typescript.mjs'

const dom = new JSDOM('<div id="app"></div>', { url: 'http://localhost', pretendToBeVisual: true })
const globals = ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node']
for (const key of globals) globalThis[key] = dom.window[key]
globalThis.requestAnimationFrame = dom.window.requestAnimationFrame.bind(dom.window)
globalThis.getComputedStyle = dom.window.getComputedStyle.bind(dom.window)
const { createApp, h, nextTick, ref } = await import('vue')

after(() => {
  dom.window.close()
  for (const key of [...globals, 'requestAnimationFrame', '__repairToasts']) delete globalThis[key]
})

const replacements = {
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error(m) { globalThis.__repairToasts.push(["error", m]) }, success(m) { globalThis.__repairToasts.push(["success", m]) }, warning() {}, info() {} })'),
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, params) => key + (params ? JSON.stringify(params) : "") })'),
  'vue-router': moduleUrl('export const useRouter = () => ({ push() {} })'),
}

const loadComponent = componentLoader(replacements)
const { default: LibraryRepairModal } = await import(loadComponent('src/components/LibraryRepairModal.vue'))
const { default: HealthStatus } = await import(loadComponent('src/components/dashboard/HealthStatus.vue'))

test('library repair modal previews changes, requires per-package missing-content acknowledgement and executes repair', async t => {
  globalThis.__repairToasts = []
  const calls = []
  const repairedEvents = []
  mockIPC((command, args) => {
    calls.push({ command, args })
    if (command === 'preview_library_repair') {
      return {
        planId: 'plan-1',
        vamRoot: 'E:/VaM',
        repairableCount: 1,
        blockedCount: 1,
        requiresAcknowledgementPaths: ['E:/VaM/AddonPackages/Author.Missing.1.var'],
        items: [
          {
            filePath: 'E:/VaM/AddonPackages/Author.Missing.1.var',
            packageId: 'Author.Missing.1',
            sizeBytes: 2048,
            status: 'repairable',
            repair: {
              changes: [{ line: 2, column: 10, kind: 'trailingComma' }],
              dependencyCount: 1,
              contentCount: 2,
              structural: false,
              missingContent: ['Saves/scene/absent.json'],
              preservedDependencyCount: 1,
              mergedDependencyCount: 0,
            },
          },
          {
            filePath: 'E:/VaM/AddonPackages/Author.Conflict.1.var',
            packageId: 'Author.Conflict.1',
            sizeBytes: 1024,
            status: 'blocked',
            failure: { code: 'dependencyConflict', detail: 'licenseType differs' },
          },
        ],
      }
    }
    if (command === 'execute_library_repair') {
      return {
        repairedPaths: ['E:/VaM/AddonPackages/Author.Missing.1.var'],
        repairedPackageIds: ['Author.Missing.1'],
        skippedPaths: ['E:/VaM/AddonPackages/Author.Conflict.1.var'],
        failed: [],
        trashPaths: ['E:/VaM/VAMBoxLibrary/.trash/plan-1_0_Author.Missing.1.var'],
      }
    }
    throw new Error(`Unexpected command: ${command}`)
  })

  const open = ref(true)
  const app = createApp({
    render: () => h(LibraryRepairModal, {
      open: open.value,
      filePaths: ['E:/VaM/AddonPackages/Author.Missing.1.var'],
      onClose: () => { open.value = false },
      onRepaired: res => repairedEvents.push(res),
    }),
  })
  app.mount('#app')
  t.after(() => { app.unmount(); clearMocks() })
  await nextTick(); await setImmediate(); await nextTick()

  assert.equal(calls[0].command, 'preview_library_repair')
  const execButton = [...document.querySelectorAll('button')].find(el => el.textContent.includes('ingestionRepair.library.execute'))
  assert.ok(execButton, 'execute button should exist')
  assert.equal(execButton.disabled, true, 'must stay disabled until missing-content package is acknowledged')

  const checkbox = document.querySelector('.repair-missing-box input[type="checkbox"]')
  assert.ok(checkbox, 'missing-content acknowledgement checkbox must render')
  checkbox.click()
  await nextTick()
  assert.equal(execButton.disabled, false, 'acknowledging missing content enables execute button')

  execButton.click()
  await nextTick(); await setImmediate(); await nextTick()
  const execCall = calls.find(c => c.command === 'execute_library_repair')
  assert.deepEqual(execCall.args, {
    planId: 'plan-1',
    acceptedIncompletePaths: ['E:/VaM/AddonPackages/Author.Missing.1.var'],
  })
  assert.equal(repairedEvents.length, 1)
  assert.match(document.querySelector('.repair-result-summary').textContent, /ingestionRepair\.library\.doneSummary/)
})

test('health status opens library repair modal for corrupted packages and emits repaired', async t => {
  globalThis.__repairToasts = []
  const previewArgs = []
  mockIPC((command, args) => {
    if (command === 'preview_library_repair') {
      previewArgs.push(args)
      return {
        planId: 'plan-2',
        vamRoot: 'E:/VaM',
        repairableCount: 0,
        blockedCount: 0,
        requiresAcknowledgementPaths: [],
        items: [],
      }
    }
    throw new Error(`Unexpected command: ${command}`)
  })

  const app = createApp({
    render: () => h(HealthStatus, {
      missing: 0,
      corrupted: 1,
      duplicates: 0,
      missingList: [],
      corruptedList: [{ package_id: 'A.Broken.1', file_path: 'E:/VaM/AddonPackages/A.Broken.1.var', error: 'meta.json error' }],
    }),
  })
  app.mount('#app')
  t.after(() => { app.unmount(); clearMocks() })
  await nextTick()

  const repairBtn = [...document.querySelectorAll('button')].find(el => el.textContent.includes('ingestionRepair.check'))
  assert.ok(repairBtn, 'health status should expose check-and-repair button')
  repairBtn.click()
  await nextTick(); await setImmediate(); await nextTick()
  assert.deepEqual(previewArgs, [{ filePaths: ['E:/VaM/AddonPackages/A.Broken.1.var'] }])
})
