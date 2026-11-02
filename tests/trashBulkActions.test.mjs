import assert from 'node:assert/strict'
import { test, after } from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { JSDOM } from 'jsdom'
import { mockIPC, clearMocks } from '@tauri-apps/api/mocks'
import { componentLoader } from './helpers/vue.mjs'
import { moduleUrl } from './helpers/typescript.mjs'

const dom = new JSDOM('<div id="app"></div>', { url: 'http://localhost' })
const globals = ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node']
for (const key of globals) globalThis[key] = dom.window[key]
globalThis.getComputedStyle = dom.window.getComputedStyle.bind(dom.window)
globalThis.requestAnimationFrame = cb => setTimeout(cb, 0)
const { createApp, nextTick, reactive } = await import('vue')
const state = globalThis.__bulkTrash = reactive({ root: '/fixture', confirmations: [], successes: [], answer: true })
const cleanup = globalThis.__bulkCleanup = reactive({ latestBatch: null, focusedBatchId: '', load: async () => {}, recordBatch(batch) { this.latestBatch = batch } })
const load = componentLoader({
  'vue-router': moduleUrl('export const useRouter = () => ({ push() {} }); export const useRoute = () => ({ path: "/trash" })'),
  '@/stores/app': moduleUrl('export const useAppStore = () => ({ get vamRootPath() { return globalThis.__bulkTrash.root } })'),
  '@/stores/cleanup': moduleUrl('export const useCleanupStore = () => globalThis.__bulkCleanup'),
  '@/stores/localLibrary': moduleUrl('export const useLocalLibraryStore = () => ({ refreshAll: async () => {} })'),
  '@/composables/useConfirm': moduleUrl('export const useConfirm = () => async options => { globalThis.__bulkTrash.confirmations.push(options); return await globalThis.__bulkTrash.answer }'),
  '@/composables/useNotification': moduleUrl('export const useNotification = () => ({ error() {}, success: message => globalThis.__bulkTrash.successes.push(message) })'),
  '@tauri-apps/api/event': moduleUrl('export const listen = async () => () => {}'),
  'vue-i18n': moduleUrl('export const useI18n = () => ({ t: (key, args) => key + (args ? JSON.stringify(args) : ""), locale: { value: "zh-CN" } })'),
})
const { default: View } = await import(load('src/views/TrashView.vue'))
const settle = async () => { await nextTick(); await setImmediate(); await nextTick() }
const button = key => [...document.querySelectorAll('.page-actions button')].find(b => b.textContent.trim() === key)
const batch = (id, date, status = 'completed') => ({ id, created_at: date, expires_at: '2027-01-01T00:00:00Z', status, errors: [], files: [{ package_id: id, original: { path: '/fixture/' + id + '.var', size: 1024 }, status: status === 'completed' ? 'trashed' : status }] })
const item = id => ({ id, package_id: 'A.Item' + id + '.1', original_path: '/fixture/' + id + '.var', size_bytes: 1024, created_at: '2026-09-01T00:00:00Z' })
function deferred() { let resolve; const promise = new Promise(done => { resolve = done }); return { resolve, promise } }

async function mount(t, options = {}) {
  state.root = '/fixture'; state.confirmations = []; state.successes = []; state.answer = true
  cleanup.latestBatch = null
  let batches = options.batches ?? [batch('new', '2026-11-01T00:00:00Z'), batch('old', '2026-08-01T00:00:00Z'), batch('done', '2026-07-01T00:00:00Z', 'restored')]
  let items = options.items ?? [item(1), item(2)]
  const writes = [], reads = []
  mockIPC(async (command, args) => {
    if (command === options.failList) throw new Error('Could not read recycle bin')
    if (command === 'list_resource_cleanup_batches') { reads.push(command); return options.listGate ? await options.listGate : batches }
    if (command === 'list_cleanup_trash') { reads.push(command); return items }
    writes.push({ command, ...args })
    await options.beforeWrite?.(command, args)
    if (args.batchId) {
      const status = command === 'restore_resource_cleanup_batch' ? 'restored' : 'purged'
      const result = options.result?.(args.batchId) ?? { ...batches.find(b => b.id === args.batchId), status }
      result.files = result.files.map(f => ({ ...f, status: result.status === 'needs_repair' ? 'trashed' : status }))
      batches = batches.map(b => b.id === args.batchId ? result : b)
      return result
    }
    items = items.filter(i => i.id !== args.trashId)
  })
  const app = createApp(View); app.config.globalProperties.$t = key => key; app.mount('#app')
  t.after(async () => { app.unmount(); await settle(); clearMocks() })
  await settle()
  return { writes, reads, addItem: value => { items = [...items, value] } }
}

for (const action of ['restore', 'delete']) {
  test(`${action} all covers collapsed records from every date and individual items`, async t => {
    const { writes, reads } = await mount(t)
    assert.equal(document.querySelector('.batch[open]'), null)
    button(`trash.${action}All`).click(); await settle()
    assert.deepEqual(writes.map(w => w.batchId ?? w.trashId), ['new', 'old', 1, 2])
    assert.deepEqual(writes.map(w => w.command), [
      `${action === 'restore' ? 'restore' : 'delete'}_resource_cleanup_batch`,
      `${action === 'restore' ? 'restore' : 'delete'}_resource_cleanup_batch`,
      `${action}_cleanup_trash_item`, `${action}_cleanup_trash_item`,
    ])
    assert.ok(writes.filter(w => w.batchId).every(w => w.vamRoot === '/fixture'))
    assert.equal(state.confirmations.length, 1)
    assert.equal(state.confirmations[0].message, `trash.${action}AllConfirm{"count":4}`)
    assert.equal(state.confirmations[0].danger, action === 'delete')
    assert.equal(state.confirmations[0].confirmText, action === 'delete' ? 'trash.deleteForever' : 'trash.restoreAll')
    assert.deepEqual(state.successes, [`trash.${action}AllSuccess`])
    assert.equal(reads.length, 4)
    assert.equal(button('trash.restoreAll').disabled, true)
    assert.equal(button('trash.deleteAll').disabled, true)
  })
}

test('cancelling either global confirmation leaves all files untouched', async t => {
  const { writes, reads } = await mount(t)
  state.answer = false
  for (const action of ['restore', 'delete']) { button(`trash.${action}All`).click(); await settle() }
  assert.equal(writes.length, 0); assert.equal(reads.length, 2)
  assert.equal(button('trash.restoreAll').disabled, false)
})

test('global operations are sequential, lock every file action and use the confirmed snapshot', async t => {
  const pending = deferred(), confirmation = deferred()
  const { writes, addItem } = await mount(t, { beforeWrite: (_, args) => args.batchId === 'new' ? pending.promise : undefined })
  state.answer = confirmation.promise
  button('trash.deleteAll').click(); await settle()
  assert.ok([...document.querySelectorAll('button')].every(b => b.disabled))
  addItem(item(3)); cleanup.latestBatch = batch('arrived-later', '2026-11-02T00:00:00Z')
  confirmation.resolve(true); await settle()
  assert.equal(writes.length, 1)
  assert.match(document.querySelector('.page-actions [aria-busy="true"]').textContent, /trash.deletingAll/)
  pending.resolve(); await settle()
  assert.deepEqual(writes.map(w => w.batchId ?? w.trashId), ['new', 'old', 1, 2])
  assert.equal(document.querySelectorAll('.trash-row').length, 1)
  assert.equal(button('trash.deleteAll').disabled, false)
})

test('batch failures, restoration conflicts and individual failures are reported while other dates continue', async t => {
  const { writes } = await mount(t, {
    beforeWrite: (_, args) => { if (args.batchId === 'new' || args.trashId === 1) throw new Error('File is locked') },
    result: id => id === 'old' ? { ...batch('old', '2026-08-01T00:00:00Z'), status: 'needs_repair', errors: ['Destination conflict'] } : undefined,
  })
  button('trash.restoreAll').click(); await settle()
  assert.deepEqual(writes.map(w => w.batchId ?? w.trashId), ['new', 'old', 1, 2])
  assert.equal(state.successes.length, 0)
  assert.match(document.querySelector('.bulk-error').textContent, /trash.bulkIncomplete.*File is locked.*Destination conflict/s)
  assert.equal(document.querySelectorAll('.bulk-error li').length, 3)
  assert.equal(document.querySelectorAll('.trash-row').length, 1)
  assert.equal(button('trash.restoreAll').disabled, false)
})

test('a game folder change during confirmation cannot apply old batch IDs to the new folder', async t => {
  const pending = deferred()
  const { writes } = await mount(t, { items: [] })
  state.answer = pending.promise
  button('trash.deleteAll').click(); await settle()
  state.root = '/other-game'; await settle()
  pending.resolve(true); await settle()
  assert.equal(writes.length, 0)
  assert.match(document.querySelector('.bulk-error').textContent, /trash.directoryChanged/)
})

test('empty and loading recycle bins disable both global actions', async t => {
  const pending = deferred()
  await mount(t, { items: [], batches: [], listGate: pending.promise })
  assert.equal(button('trash.restoreAll').disabled, true)
  assert.equal(button('trash.deleteAll').disabled, true)
  pending.resolve([]); await settle()
  assert.equal(button('trash.restoreAll').disabled, true)
  assert.equal(button('trash.deleteAll').disabled, true)
  assert.match(document.body.textContent, /trash.emptyTitle/)
})

test('interrupted deletions remain available to the global delete action', async t => {
  const { writes } = await mount(t, { items: [], batches: [batch('interrupted', '2026-08-01T00:00:00Z', 'purging')] })
  assert.equal(button('trash.deleteAll').disabled, false)
  button('trash.deleteAll').click(); await settle()
  assert.deepEqual(writes.map(w => w.batchId), ['interrupted'])
})

for (const command of ['list_resource_cleanup_batches', 'list_cleanup_trash']) {
  test(`global actions stay disabled when ${command} fails, until a successful refresh`, async t => {
    const options = { failList: command }
    const { writes } = await mount(t, options)
    assert.equal(button('trash.deleteAll').disabled, true)
    assert.equal(button('trash.restoreAll').disabled, true)
    options.failList = null
    button('common.refresh').click(); await settle()
    assert.equal(button('trash.deleteAll').disabled, false)
    assert.equal(button('trash.restoreAll').disabled, false)
    assert.equal(writes.length, 0)
  })
}

after(() => {
  dom.window.close()
  for (const key of [...globals, 'getComputedStyle', 'requestAnimationFrame', '__bulkTrash', '__bulkCleanup']) delete globalThis[key]
})
