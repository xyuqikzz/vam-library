import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { JSDOM } from 'jsdom'
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { componentLoader } from './helpers/vue.mjs'
import { moduleUrl } from './helpers/typescript.mjs'

const dom = new JSDOM('<div id="app"></div>', { url: 'http://localhost', pretendToBeVisual: true })
for (const key of ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node']) globalThis[key] = dom.window[key]
globalThis.requestAnimationFrame = dom.window.requestAnimationFrame.bind(dom.window)
globalThis.getComputedStyle = dom.window.getComputedStyle.bind(dom.window)
globalThis.localStorage = dom.window.localStorage
dom.window.HTMLElement.prototype.scrollIntoView = function () {}
const { createApp, h, nextTick, ref } = await import('vue')
const { createPinia, disposePinia } = await import('pinia')
const load = componentLoader({ 'vue-i18n': moduleUrl('export const useI18n = () => ({ t: key => key })') })
const { default: PreviewDialog } = await import(load('src/components/IngestionPreviewDialog.vue'))
after(() => { dom.window.close(); for (const key of ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node', 'requestAnimationFrame', 'getComputedStyle', 'localStorage']) delete globalThis[key] })
const image = 'data:image/png;base64,iVBORw0KGgo='
const group = (name, incoming = true, retired = []) => ({ package_id: name, source: `/incoming/${name}.var`, destination: `/game/${name}.var`, incoming, retired })
const file = name => ({ path: `/game/${name}.var`, size: 1024, modified: '1' })
const metadata = path => ({ id: path.split('/').at(-1).slice(0, -4), name: 'Scene', creator: 'Author', version: 1, size_bytes: 1024, resource_types: [path.includes('Old') ? 'clothing' : 'scene'], description: 'Author description', dependencies: ['Dependency.Asset.1'], content_count: 3, thumbnail: image, thumbnail_error: null })
const preview = groups => ({ plan_id: 'preview-plan', source_dir: '/incoming', target_dir: '/game', total_files: groups.length, move_count: groups.filter(g => g.incoming).length, retire_count: groups.reduce((n, g) => n + g.retired.length, 0), skipped: 0, warnings: [], groups })
const settle = async () => { await nextTick(); await setImmediate(); await nextTick() }
async function mount(t, groups, handler, options = {}) {
  const requests = [], open = ref(true), executes = [], repairs = []
  mockIPC((command, args) => {
    assert.equal(command, 'get_ingestion_resource')
    requests.push(args)
    return handler ? handler(args) : metadata(args.path)
  })
  const app = createApp({ render: () => open.value ? h(PreviewDialog, { preview: preview(groups), ...options, onClose: () => open.value = false, onExecute: (...args) => executes.push(args), onRepair: () => repairs.push(true) }) : null })
  app.mount('#app')
  t.after(async () => { app.unmount(); await settle(); clearMocks() })
  await settle()
  return { requests, executes, repairs, open }
}

test('import and cleanup show the exact files with types and previews, including several old copies', async t => {
  const groups = [group('Author.Scene.2', true, [file('Author.Old.1'), file('Author.Old.1.copy')]), group('Author.Kept.3', false, [file('Author.Old.2')])]
  const { requests, executes } = await mount(t, groups)
  assert.equal(document.querySelectorAll('.ingestion-incoming .ingestion-resource-open').length, 1)
  assert.equal(document.querySelectorAll('.ingestion-cleanup .ingestion-resource-open').length, 3)
  assert.deepEqual([...document.querySelectorAll('.ingestion-section-count')].map(el => el.textContent), ['1', '3'])
  assert.ok(document.querySelector('.ingestion-incoming').textContent.includes('resourceType.scene'))
  assert.ok(document.querySelector('.ingestion-cleanup').textContent.includes('Author.Old.1.copy'))
  assert.ok(document.querySelector('.ingestion-cleanup').textContent.includes('resourceType.clothing'))
  assert.equal(document.querySelectorAll('.ingestion-resource-thumb img').length, 4)
  assert.equal(requests.some(r => r.path === groups[1].source), false, 'kept winners are not cleanup files')
  assert.ok(requests.every(r => r.planId === 'preview-plan'))
  assert.equal(executes.length, 0, 'reading preview information never starts a file operation')
  const footer = document.querySelector('.ingestion-preview-modal footer')
  assert.deepEqual([...footer.querySelectorAll('button')].map(el => el.textContent.trim()), ['common.cancel', 'ingestion.execute'])
  footer.querySelector('.primary').click(); await settle()
  assert.equal(executes.length, 1)
})

test('clicking an old resource opens the common detail modal and closing it keeps the preview', async t => {
  await mount(t, [group('Author.Scene.2', true, [file('Author.Old.1')])])
  document.querySelector('.ingestion-cleanup .ingestion-resource-open').click(); await settle()
  const detail = document.querySelector('.ingestion-resource-detail.ui-detail-dialog')
  assert.ok(detail)
  assert.match(detail.textContent, /Author.Old.1/)
  assert.match(detail.textContent, /Author description/)
  assert.match(detail.textContent, /Dependency.Asset.1/)
  assert.match(detail.textContent, /ingestion.retireAction/)
  assert.equal(detail.querySelector('.gallery-image img').getAttribute('src'), image)
  document.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  await settle()
  assert.equal(document.querySelector('.ingestion-resource-detail'), null)
  assert.ok(document.querySelector('.ingestion-preview-modal'))
})

test('archive reads are bounded and collapsing or changing pages skips queued hidden resources', async t => {
  const pending = []
  const groups = Array.from({ length: 120 }, (_, i) => group(`Author.Scene${i}.1`, true, [file(`Author.Old${i}.1`)]))
  const { requests } = await mount(t, groups, args => new Promise(resolve => pending.push(() => resolve(metadata(args.path)))))
  assert.equal(document.querySelectorAll('.ingestion-incoming li').length, 50)
  assert.equal(document.querySelectorAll('.ingestion-cleanup li').length, 50)
  assert.equal(requests.length, 4)
  const incoming = document.querySelector('.ingestion-incoming')
  incoming.open = false; incoming.dispatchEvent(new dom.window.Event('toggle')); await settle()
  pending.splice(0).forEach(resolve => resolve()); await settle()
  assert.equal(requests.length, 8)
  assert.ok(requests.slice(4).every(r => r.path.includes('/game/')))
  const next = document.querySelector('.ingestion-cleanup nav button:last-child')
  next.click(); await settle()
  assert.match(document.querySelector('.ingestion-cleanup li').textContent, /Old50/)
  pending.splice(0).forEach(resolve => resolve()); await settle()
  assert.ok(requests.slice(8).every(r => /Old5[0-3]/.test(r.path)))
  next.click(); await settle()
  assert.equal(document.querySelectorAll('.ingestion-cleanup li').length, 20)
  assert.equal(next.disabled, true)
  pending.splice(0).forEach(resolve => resolve()); await settle()
})

test('unreadable files retain their place and show a recoverable error in details', async t => {
  let fail = true
  await mount(t, [group('Author.Scene.1')], args => {
    if (fail) throw new Error('fixture: archive changed')
    return metadata(args.path)
  })
  assert.match(document.querySelector('.ingestion-resource-open').textContent, /ingestion.resourceReadFailed/)
  document.querySelector('.ingestion-resource-open').click(); await settle()
  const detail = document.querySelector('.ingestion-resource-detail')
  assert.match(detail.textContent, /ingestion.resourceReadFailed/)
  const diagnostics = detail.querySelector('.ingestion-detail-error details')
  assert.equal(diagnostics.open, false)
  assert.match(diagnostics.textContent, /fixture: archive changed/)
  fail = false
  detail.querySelector('.ingestion-detail-error button').click(); await settle()
  assert.equal(detail.querySelector('.ingestion-detail-error'), null)
  assert.match(detail.textContent, /Author description/)
})

test('empty and busy previews cannot execute', async t => {
  const { executes } = await mount(t, [], undefined, { busy: true })
  assert.match(document.querySelector('.ingestion-incoming').textContent, /ingestion.sectionEmpty.incoming/)
  assert.match(document.querySelector('.ingestion-cleanup').textContent, /ingestion.sectionEmpty.cleanup/)
  assert.equal(document.querySelector('.ingestion-preview-modal footer .primary').disabled, true)
  assert.equal(executes.length, 0)
})

test('closing a preview discards resource reads still in flight', async t => {
  let finish
  await mount(t, [group('Author.Scene.1')], args => new Promise(resolve => { finish = () => resolve(metadata(args.path)) }))
  document.querySelector('.ingestion-preview-modal footer button').click(); await settle()
  finish(); await settle()
  assert.equal(document.querySelector('.ingestion-preview-modal'), null)
  assert.equal(document.querySelector('.ingestion-resource-detail'), null)
})

test('the quick import page opens the grouped preview, releases it on cancel, and executes only its current plan', async t => {
  const viewLoader = componentLoader({
    'vue-i18n': moduleUrl(`import { ref } from ${JSON.stringify(import.meta.resolve('vue'))}; export const useI18n = () => ({ t: key => key, locale: ref('zh-CN') })`),
    'vue-router': moduleUrl('export const useRoute = () => ({ name: "ingestion" }); export const onBeforeRouteLeave = () => {}'),
    '@/stores/app': moduleUrl('export const useAppStore = () => ({ vamRootPath: "/game", installContext: null })'),
    '@tauri-apps/plugin-dialog': moduleUrl('export const open = async () => null'),
  })
  const { default: IngestionView } = await import(viewLoader('src/views/IngestionView.vue'))
  const { useIngestionStore } = await import(viewLoader('src/stores/ingestion.ts'))
  const requests = []
  mockIPC((command, args) => {
    requests.push({ command, args })
    if (command === 'preview_ingestion') return preview([group('Author.Scene.1')])
    if (command === 'get_ingestion_resource') return metadata(args.path)
    if (command === 'execute_ingestion') return { plan_id: args.planId, completed: 1, moved: 1, retired: 0, failed: 0, total: 1, errors: [] }
    throw new Error(`Unexpected command: ${command}`)
  }, { shouldMockEvents: true })
  const app = createApp(IngestionView), pinia = createPinia()
  app.config.globalProperties.$t = key => key
  app.component('RouterLink', { render: () => null })
  app.use(pinia).mount('#app')
  t.after(async () => { app.unmount(); disposePinia(pinia); await settle(); clearMocks(); localStorage.clear() })
  const input = document.querySelector('.source-input input') || document.querySelector('input[type="text"]')
  input.value = '/incoming'; input.dispatchEvent(new dom.window.Event('input', { bubbles: true })); await settle()
  const previewButton = () => [...document.querySelectorAll('.page-header button')].find(el => el.textContent.trim() === 'ingestion.preview')
  previewButton().click(); await settle()
  assert.ok(document.querySelector('.ingestion-preview-modal'))
  assert.equal(useIngestionStore(pinia).busy, true)
  document.querySelector('.ingestion-preview-modal footer button').click(); await settle()
  assert.equal(document.querySelector('.ingestion-preview-modal'), null)
  assert.equal(useIngestionStore(pinia).busy, false)
  assert.equal(requests.some(r => r.command === 'execute_ingestion'), false)
  previewButton().click(); await settle()
  document.querySelector('.ingestion-preview-modal footer .primary').click(); await settle()
  assert.equal(document.querySelector('.ingestion-preview-modal'), null)
  assert.equal(useIngestionStore(pinia).busy, false)
  assert.deepEqual(requests.filter(r => r.command === 'execute_ingestion').map(r => r.args), [{ planId: 'preview-plan' }])
  assert.match(document.querySelector('#ingestion-result-title').textContent, /ingestion.finished/)
})


test('repair checking is explicit and ambiguous files remain blocked', async t => {
  const state = preview([])
  state.repair_issues = [{ source: '/incoming/Author.Broken.1.var', problem: { code: 'unchecked', detail: 'trailing characters' } }]
  const { repairs, executes } = await mount(t, [], undefined, { preview: state })
  assert.match(document.querySelector('.ingestion-repairs').textContent, /Author.Broken.1.var/)
  assert.equal(document.querySelector('.ingestion-repairs details').open, false)
  assert.equal(executes.length, 0)
  document.querySelector('.ingestion-check-repair').click(); await settle()
  assert.equal(repairs.length, 1)
  assert.equal(executes.length, 0)
  assert.equal(document.querySelector('.ingestion-preview-modal footer .primary').disabled, true)
})

test('repair preview explains retained originals and changes, and only confirmation imports', async t => {
  const repaired = group('Author.Scene.1')
  repaired.repair = { changes: [{ line: 8, column: 12, kind: 'trailingComma' }], dependency_count: 2, content_count: 3 }
  const state = preview([repaired])
  state.repair_checked = true
  state.repair_issues = [{ source: '/incoming/Author.Broken.1.var', problem: { code: 'structure', detail: 'unmatched bracket' } }]
  const { repairs, executes } = await mount(t, [repaired], undefined, { preview: state })
  assert.equal(document.querySelector('.ingestion-check-repair'), null)
  const panel = document.querySelector('.ingestion-repairs')
  assert.match(panel.textContent, /ingestionRepair.readyHelp/)
  assert.match(panel.textContent, /ingestionRepair.reasons.structure/)
  assert.match(panel.textContent, /ingestionRepair.verified/)
  assert.equal(panel.querySelectorAll('.ingestion-repair-changes li').length, 1)
  assert.equal(executes.length, 0)
  const button = document.querySelector('.ingestion-preview-modal footer .primary')
  assert.equal(button.textContent, 'ingestionRepair.execute')
  button.click(); await settle()
  assert.equal(executes.length, 1)
  assert.equal(repairs.length, 0)
})

test('repair action regenerates the plan and cannot execute the superseded preview', async t => {
  const viewLoader = componentLoader({
    'vue-i18n': moduleUrl(`import { ref } from ${JSON.stringify(import.meta.resolve('vue'))}; export const useI18n = () => ({ t: key => key, locale: ref('zh-CN') })`),
    'vue-router': moduleUrl('export const useRoute = () => ({ name: "ingestion" }); export const onBeforeRouteLeave = () => {}'),
    '@/stores/app': moduleUrl('export const useAppStore = () => ({ vamRootPath: "/game", installContext: null })'),
    '@tauri-apps/plugin-dialog': moduleUrl('export const open = async () => null'),
  })
  const { default: IngestionView } = await import(viewLoader('src/views/IngestionView.vue'))
  const requests = []
  mockIPC((command, args) => {
    requests.push({ command, args })
    if (command === 'preview_ingestion') {
      if (!args.config.repair_metadata) return { ...preview([]), repair_issues: [{ source: '/incoming/Author.Scene.1.var', problem: { code: 'unchecked', detail: 'trailing comma' } }] }
      const repaired = group('Author.Scene.1')
      repaired.repair = { changes: [{ line: 1, column: 20, kind: 'trailingComma' }], dependency_count: 0, content_count: 1, missing_content: ['missing.vmi'] }
      return { ...preview([repaired]), plan_id: 'repaired-plan', repair_checked: true, repair_issues: [] }
    }
    if (command === 'get_ingestion_resource') return metadata(args.path)
    if (command === 'execute_ingestion') return { plan_id: args.planId, completed: 1, moved: 1, retired: 0, failed: 0, total: 1, errors: [] }
    throw new Error(`Unexpected command: ${command}`)
  }, { shouldMockEvents: true })
  const app = createApp(IngestionView), pinia = createPinia()
  app.config.globalProperties.$t = key => key
  app.component('RouterLink', { render: () => null })
  app.use(pinia).mount('#app')
  t.after(async () => { app.unmount(); disposePinia(pinia); await settle(); clearMocks(); localStorage.clear() })
  const input = document.querySelector('input[type="text"]')
  input.value = '/incoming'; input.dispatchEvent(new dom.window.Event('input', { bubbles: true })); await settle()
  ;[...document.querySelectorAll('.page-header button')].find(el => el.textContent.trim() === 'ingestion.preview').click(); await settle()
  document.querySelector('.ingestion-check-repair').click(); await settle()
  assert.deepEqual(requests.filter(r => r.command === 'preview_ingestion').map(r => r.args.config.repair_metadata), [false, true])
  assert.equal(requests.some(r => r.command === 'execute_ingestion'), false)
  assert.equal(document.querySelector('.ingestion-preview-modal footer .primary').disabled, true)
  document.querySelector('.ingestion-missing-content input').click(); await settle()
  document.querySelector('.ingestion-preview-modal footer .primary').click(); await settle()
  assert.deepEqual(requests.filter(r => r.command === 'execute_ingestion').map(r => r.args), [{ planId: 'repaired-plan', acceptedIncompleteRepairs: ['/incoming/Author.Scene.1.var'] }])
})


test('structural repair explains merging and requires each incomplete package to be acknowledged', async t => {
  const groups = ['Author.First.1', 'Author.Second.1'].map(name => ({ ...group(name), repair: {
    changes: [{ line: 909, column: 8, kind: 'extraClosingBrace' }, { line: 911, column: 20, kind: 'mergeDependency', name: 'Other.Dependency.latest' }],
    dependency_count: 34, content_count: 458, structural: true, preserved_dependency_count: 129, merged_dependency_count: 51, missing_content: ['missing.vmi', 'missing.vmb'],
  } }))
  const { executes } = await mount(t, groups)
  assert.equal(document.querySelectorAll('.ingestion-dependency-review').length, 2)
  assert.match(document.querySelector('.ingestion-repairs').textContent, /ingestionRepair.structuralNote/)
  const button = document.querySelector('.ingestion-preview-modal footer .primary')
  assert.equal(button.disabled, true)
  const checks = document.querySelectorAll('.ingestion-missing-content input')
  checks[0].click(); await settle(); assert.equal(button.disabled, true)
  checks[1].click(); await settle(); assert.equal(button.disabled, false)
  checks[0].click(); await settle(); assert.equal(button.disabled, true)
  assert.equal(executes.length, 0)
  checks[0].click(); await settle(); button.click(); await settle()
  assert.deepEqual(new Set(executes[0][0]), new Set(groups.map(g => g.source)))
})


test('all repair changes remain reviewable beyond the first fifty', async t => {
  const repaired = group('Author.Scene.1')
  repaired.repair = { changes: Array.from({ length: 53 }, (_, i) => ({ line: i + 1, column: 1, kind: 'mergeDependency', name: `Dependency.Asset${i}.1` })), dependency_count: 34, content_count: 458 }
  await mount(t, [repaired])
  assert.equal(document.querySelectorAll('.ingestion-repair-changes li').length, 50)
  document.querySelector('.ingestion-more-changes').click(); await settle()
  assert.equal(document.querySelectorAll('.ingestion-repair-changes li').length, 53)
  assert.equal(document.querySelector('.ingestion-more-changes'), null)
})
