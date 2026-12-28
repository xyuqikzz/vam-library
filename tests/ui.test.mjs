import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { setTimeout as delay } from 'node:timers/promises'
import { JSDOM } from 'jsdom'
import { componentLoader } from './helpers/vue.mjs'
import { moduleUrl } from './helpers/typescript.mjs'

const dom = new JSDOM('<button id="opener">Open</button><div id="app"></div>', { url: 'http://localhost', pretendToBeVisual: true })
for (const key of ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node', 'getComputedStyle']) globalThis[key] = key === 'window' ? dom.window : key === 'getComputedStyle' ? dom.window.getComputedStyle.bind(dom.window) : dom.window[key]
globalThis.requestAnimationFrame = callback => setTimeout(callback, 0)
globalThis.cancelAnimationFrame = clearTimeout
const { createApp, h, nextTick, ref } = await import('vue')
const load = componentLoader({ 'vue-i18n': moduleUrl('export const useI18n = () => ({ t: key => key })') })
const { default: UiModal } = await import(load('src/components/ui/UiModal.vue'))
const { default: UiMenu } = await import(load('src/components/ui/UiMenu.vue'))
const { default: UiSelect } = await import(load('src/components/ui/UiSelect.vue'))
const { default: UiInspector } = await import(load('src/components/ui/UiInspector.vue'))
const { default: Toast } = await import(load('src/components/common/Toast.vue'))
const { default: PackageCard } = await import(load('src/components/packages/PackageCard.vue'))
const { useConfirm, resolveConfirmation, confirmation } = await import(load('src/composables/useConfirm.ts'))
after(async () => { await delay(100); dom.window.close(); for (const key of ['window', 'document', 'Element', 'HTMLElement', 'SVGElement', 'Node', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame']) delete globalThis[key] })
const key = (target, value, shiftKey = false) => target.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: value, shiftKey, bubbles: true, cancelable: true }))

test('modal traps keyboard focus, closes on Escape and restores its opener', async () => {
  const open = ref(false)
  const app = createApp({ render: () => h(UiModal, { open: open.value, title: 'Confirm', showClose: false, onClose: () => { open.value = false } }, () => [h('button', { id: 'first' }, 'Cancel'), h('button', { id: 'last' }, 'Accept')]) })
  app.mount('#app')
  const opener = document.querySelector('#opener'); opener.focus(); open.value = true
  await nextTick(); await nextTick()
  assert.equal(document.activeElement.id, 'first')
  document.querySelector('#last').focus(); key(document.activeElement, 'Tab')
  assert.equal(document.activeElement.id, 'first')
  key(document.activeElement, 'Tab', true); assert.equal(document.activeElement.id, 'last')
  key(document.activeElement, 'Escape'); await nextTick()
  assert.equal(open.value, false); assert.equal(document.activeElement, opener)
  app.unmount()
})

test('menu skips disabled items, selects with Enter and restores focus on Escape', async () => {
  const open = ref(true), selected = []
  const opener = document.querySelector('#opener'); opener.focus()
  const app = createApp({ render: () => h(UiMenu, { open: open.value, label: 'Actions', anchor: opener, items: [{ value: 'a', label: 'A' }, { value: 'b', label: 'B', disabled: true }, { value: 'c', label: 'C' }], 'onUpdate:open': value => { open.value = value }, onSelect: item => selected.push(item.value) }) })
  app.mount('#app'); await nextTick(); await nextTick()
  assert.equal(document.activeElement.textContent, 'A')
  key(document.activeElement, 'ArrowDown'); assert.equal(document.activeElement.textContent, 'C')
  // Native buttons activate on Enter in browsers; jsdom requires the click explicitly.
  document.activeElement.click(); await nextTick(); assert.deepEqual(selected, ['c'])
  open.value = true; await nextTick(); await nextTick(); key(document.activeElement, 'Escape'); await nextTick()
  assert.equal(open.value, false); assert.equal(document.activeElement, opener)
  app.unmount()
})

test('floating inspectors keep the browser interactive, reset item scroll and restore their opener', async t => {
  const open = ref(false), item = ref('first')
  const opener = document.querySelector('#opener')
  const app = createApp({ render: () => h('div', [
    h('button', { id: 'browser-action' }, 'Browser action'),
    open.value ? h(UiInspector, { label: 'Resource details', contentKey: item.value, onClose: () => { open.value = false } }, () => h('button', { id: 'inspector-action' }, 'Panel action')) : null,
  ]) })
  app.mount('#app'); t.after(() => app.unmount())
  opener.focus(); open.value = true
  await nextTick(); await nextTick()
  assert.equal(document.activeElement.classList.contains('ui-inspector-close'), true)
  assert.equal(document.querySelector('.ui-inspector').getAttribute('aria-modal'), null)
  document.querySelector('#browser-action').focus()
  assert.equal(document.activeElement.id, 'browser-action', 'inspector must not trap focus away from the browser')
  const body = document.querySelector('.ui-inspector-body')
  body.scrollTop = 300; item.value = 'second'; await nextTick()
  assert.equal(body.scrollTop, 0)
  document.querySelector('#inspector-action').focus()
  key(document.activeElement, 'Escape'); await nextTick()
  assert.equal(open.value, false)
  assert.equal(document.activeElement.id, 'browser-action', 'closing returns to the latest browser control')
  assert.ok(document.querySelector('#browser-action'))
})

test('floating inspectors respect busy state and leave Escape to a menu or nested modal', async t => {
  const busy = ref(true), modal = ref(false), closeEvents = []
  const app = createApp({ render: () => h(UiInspector, { label: 'Details', closeDisabled: busy.value, onClose: () => closeEvents.push('close') }, () => [
    h('div', { class: 'ui-menu' }, [h('button', { id: 'menu-action' }, 'Menu action')]),
    modal.value ? h(UiModal, { title: 'Nested modal', onClose: () => { modal.value = false } }, () => h('button', { id: 'modal-action' }, 'Modal action')) : null,
  ]) })
  app.mount('#app'); t.after(() => app.unmount())
  await nextTick(); await nextTick()
  key(document.activeElement, 'Escape')
  assert.deepEqual(closeEvents, [])
  assert.equal(document.querySelector('.ui-inspector-close').disabled, true)
  busy.value = false; await nextTick()
  key(document.querySelector('#menu-action'), 'Escape')
  assert.deepEqual(closeEvents, [])
  modal.value = true; await nextTick(); await nextTick()
  key(document.querySelector('#modal-action'), 'Escape'); await nextTick()
  assert.equal(modal.value, false)
  assert.deepEqual(closeEvents, [])
  key(document.querySelector('.ui-inspector-close'), 'Escape')
  assert.deepEqual(closeEvents, ['close'])
})

test('an inspector hidden by a resource-view switch does not handle Escape', async t => {
  const hidden = ref(false), closeEvents = []
  const app = createApp({ render: () => h('div', { style: { display: hidden.value ? 'none' : '' } }, [
    h(UiInspector, { label: 'Preset details', onClose: () => closeEvents.push('close') }),
  ]) })
  app.mount('#app'); t.after(() => app.unmount())
  await nextTick(); await nextTick()
  hidden.value = true; await nextTick()
  key(document.body, 'Escape')
  assert.deepEqual(closeEvents, [])
  hidden.value = false; await nextTick()
  key(document.querySelector('.ui-inspector-close'), 'Escape')
  assert.deepEqual(closeEvents, ['close'])
})

test('error toasts stay until dismissed even when a duration is provided', async t => {
  const instance = ref(null)
  const app = createApp({ render: () => h(Toast, { ref: instance }) }); app.mount('#app'); t.after(() => app.unmount())
  instance.value.showToast({ type: 'error', message: 'Keep this error', duration: 1 })
  instance.value.showToast({ type: 'success', message: 'Short success', duration: 1 })
  await delay(100); await nextTick()
  assert.equal(document.querySelector('[role="alert"]').textContent.includes('Keep this error'), true)
  assert.equal(document.querySelector('[role="status"]'), null)
  document.querySelector('[role="alert"] button').click(); await nextTick(); await delay(100)
})

test('queued confirmation requests resolve independently', async () => {
  const ask = useConfirm()
  const first = ask({ title: 'First', message: 'One' })
  const second = ask({ title: 'Second', message: 'Two' })
  resolveConfirmation(true); assert.equal(await first, true)
  assert.equal(confirmation.value.title, 'Second')
  resolveConfirmation(false); assert.equal(await second, false)
  await Promise.resolve(); assert.equal(confirmation.value, null)
})

test('package cards expose independent keyboard and selection actions without nested buttons', async t => {
  const events = [], checked = ref(false)
  const app = createApp({ render: () => h(PackageCard, {
    item: { id: 'Author.Scene.1', name: 'Scene', creator: 'Author', version: 1, resource_types: ['scene'] },
    multiSelect: true, checked: checked.value, canLaunch: true,
    onDetails: () => events.push('details'), onLaunch: () => events.push('launch'),
    onToggle: () => { checked.value = !checked.value },
  }) })
  app.mount('#app'); t.after(() => app.unmount())
  assert.equal(document.querySelector('button button'), null)
  const target = document.querySelector('.card-hit-target')
  key(target, ' '); key(target, 'Enter')
  assert.deepEqual(events, ['details', 'launch'])
  document.querySelector('.package-check input').click(); await nextTick()
  assert.equal(checked.value, true)
  assert.equal(document.querySelector('.package-check input').checked, true)
})

test('modal tab order excludes collapsed details and hidden ancestors', async t => {
  const { focusable } = await import(load('src/components/ui/overlay.ts'))
  const root = document.createElement('section')
  root.innerHTML = '<button id="visible">Visible</button><details><summary id="summary">Options</summary><button id="collapsed">Hidden</button></details><div style="display:none"><button id="css-hidden">Hidden</button></div>'
  document.body.append(root); t.after(() => root.remove())
  assert.deepEqual(focusable(root).map(el => el.id), ['visible', 'summary'])
  root.querySelector('details').open = true
  assert.deepEqual(focusable(root).map(el => el.id), ['visible', 'summary', 'collapsed'])
})

test('card status badges coexist in order and give way to selection in multi-select mode', async t => {
  const multiSelect = ref(false)
  const app = createApp({ render: () => h(PackageCard, {
    item: { id: 'Author.Scene.1', name: 'Scene' }, multiSelect: multiSelect.value,
    fresh: true, missing: 3, favorite: true, favoriteTitle: 'Contains 2 favorite scenes',
  }) })
  app.mount('#app'); t.after(() => app.unmount())
  assert.deepEqual([...document.querySelector('.package-badges').children].map(el => el.className), ['package-new', 'package-missing', 'package-favorite'])
  assert.equal(document.querySelector('.package-hover'), null)
  assert.equal(document.querySelector('[aria-label="ui.more"]'), null)
  assert.equal(document.querySelector('.package-favorite').title, 'Contains 2 favorite scenes')
  assert.equal(document.querySelector('.package-badges button'), null)
  multiSelect.value = true; await nextTick()
  assert.equal(document.querySelector('.package-badges'), null)
  assert.ok(document.querySelector('.package-check input'))
})

test('package cards show recovered version text without inventing v0', async () => {
  const item = ref({ id: 'Author.Scene.1_2', name: 'Scene', creator: 'Author', version: 0 })
  const app = createApp({ render: () => h(PackageCard, { item: item.value }) })
  app.mount('#app')
  try {
    assert.match(document.querySelector('#app').textContent, /1_2/)
    assert.doesNotMatch(document.querySelector('#app').textContent, /v0/)
    item.value = { ...item.value, id: 'Author.Scene.latest' }
    await nextTick()
    assert.match(document.querySelector('#app').textContent, /latest/)
  } finally { app.unmount() }
})

test('custom select opens listbox, supports keyboard navigation, emits change only on value change and restores focus on Escape', async t => {
  const value = ref('free')
  const changes = []
  const options = [
    { value: 'free', label: '免费' },
    { value: 'disabled', label: '不可用', disabled: true },
    { value: 'all', label: '全部价格' },
    { value: 'premium', label: '付费' },
  ]
  const app = createApp({
    render: () => h(UiSelect, {
      modelValue: value.value,
      options,
      ariaLabel: '价格筛选',
      'onUpdate:modelValue': v => { value.value = v },
      onChange: v => changes.push(v),
    }),
  })
  app.mount('#app')
  t.after(() => app.unmount())

  const trigger = document.querySelector('.ui-select-trigger')
  assert.equal(trigger.textContent.trim(), '免费')
  assert.equal(document.querySelector('.ui-select-panel'), null)

  // 点击展开后默认聚焦当前选中项
  trigger.click()
  await nextTick(); await nextTick()
  assert.ok(document.querySelector('.ui-select-panel[role="listbox"]'))
  assert.equal(document.activeElement.textContent.trim(), '免费')

  // 向下方向键应跳过禁用项，直接到「全部价格」
  key(document.activeElement, 'ArrowDown')
  assert.equal(document.activeElement.textContent.trim(), '全部价格')
  document.activeElement.click()
  await nextTick()
  assert.equal(value.value, 'all')
  assert.deepEqual(changes, ['all'])
  assert.equal(document.querySelector('.ui-select-panel'), null)
  assert.equal(document.activeElement, trigger)

  // 再次打开并点同一项不应重复触发 change
  trigger.click()
  await nextTick(); await nextTick()
  assert.equal(document.activeElement.textContent.trim(), '全部价格')
  document.activeElement.click()
  await nextTick()
  assert.deepEqual(changes, ['all'])

  // 键盘打开后按 Escape 关闭并归还焦点到触发器
  key(trigger, 'ArrowDown')
  await nextTick(); await nextTick()
  assert.ok(document.querySelector('.ui-select-panel'))
  key(document.activeElement, 'Escape')
  await nextTick()
  assert.equal(document.querySelector('.ui-select-panel'), null)
  assert.equal(document.activeElement, trigger)
})

test('surface quality honors reduced transparency independently of motion and old optical settings', async t => {
  const storage = dom.window.localStorage
  globalThis.localStorage = storage
  storage.setItem('vamlibrary-lg-refraction', 'on')
  storage.setItem('vamlibrary-lg-scale', '120')
  storage.setItem('vamlibrary-material', 'ultra')
  storage.setItem('vamlibrary-motion', 'performance')
  const solid = new dom.window.EventTarget()
  solid.matches = true
  const oldMatch = window.matchMedia
  window.matchMedia = query => query.includes('reduced-transparency') ? solid : undefined
  const { installDisplayPreferences, materialLevel, motionLevel } = await import(load('src/composables/useDisplayPreferences.ts'))
  const dispose = installDisplayPreferences()
  t.after(() => {
    dispose()
    materialLevel.value = motionLevel.value = 'standard'
    window.matchMedia = oldMatch
    storage.clear()
    delete globalThis.localStorage
    delete document.documentElement.dataset.materialLevel
    delete document.documentElement.dataset.motionLevel
  })
  const root = document.documentElement
  assert.equal(root.dataset.materialLevel, 'reduced')
  assert.equal(root.dataset.motionLevel, 'performance')
  solid.matches = false
  solid.dispatchEvent(new dom.window.Event('change'))
  assert.equal(root.dataset.materialLevel, 'ultra')
  materialLevel.value = 'performance'
  assert.equal(storage.getItem('vamlibrary-material'), 'performance')
  assert.equal(root.style.getPropertyValue('--lg-refraction-scale'), '')
  assert.equal(root.hasAttribute('data-liquid-refraction'), false)
})

test('PageHeader renders title, actions and filters without vue-router', async t => {
  const { default: PageHeader } = await import(load('src/components/layout/PageHeader.vue'))
  const app = createApp({
    render: () => h(
      PageHeader,
      { title: 'Packages', subtitle: 'Local vault' },
      {
        actions: () => h('button', { id: 'ph-action' }, 'Scan'),
        filters: () => h('span', { id: 'ph-filter' }, 'All'),
      },
    ),
  })
  app.mount('#app')
  t.after(() => app.unmount())
  await nextTick()
  assert.ok(document.querySelector('.page-header'))
  assert.ok(document.querySelector('.page-header').textContent.includes('Packages'))
  assert.equal(document.querySelector('#ph-action')?.textContent, 'Scan')
  assert.equal(document.querySelector('#ph-filter')?.textContent, 'All')
})

test('CommandPalette filters entries, navigates with keyboard and closes on Escape', async t => {
  const { default: CommandPalette } = await import(load('src/components/layout/CommandPalette.vue'))
  const open = ref(true)
  const executed = []
  const entries = [
    { id: 'act-scan', group: 'actions', label: 'Rescan library', icon: 'refresh', run: () => { executed.push('scan') } },
    { id: 'nav-settings', group: 'navigate', label: 'Settings', icon: 'settings', run: () => { executed.push('settings') } },
    { id: 'pkg-demo', group: 'packages', label: 'Creator.SceneDemo.1', subtitle: 'Creator', icon: 'package', run: () => { executed.push('pkg') } },
  ]
  const app = createApp({
    render: () => h(CommandPalette, {
      open: open.value,
      entries,
      'onUpdate:open': value => { open.value = value },
    }),
  })
  app.mount('#app')
  t.after(() => app.unmount())
  await nextTick(); await nextTick()

  const dialog = document.body.querySelector('[role="dialog"]')
  assert.ok(dialog)
  // 未输入关键字时隐藏 packages 分组，仅展示前两项
  assert.equal(dialog.querySelectorAll('.palette-item').length, 2)

  // 按 ArrowDown + Enter 选中第二项（Settings）
  const input = dialog.querySelector('.palette-input')
  key(input, 'ArrowDown')
  await nextTick()
  key(input, 'Enter')
  await nextTick()
  assert.deepEqual(executed, ['settings'])
  assert.equal(open.value, false)

  // 重新打开后输入关键字过滤出资源包，并按 Escape 关闭
  open.value = true
  await nextTick(); await nextTick()
  const inputAgain = document.body.querySelector('.palette-input')
  inputAgain.value = 'SceneDemo'
  inputAgain.dispatchEvent(new dom.window.Event('input', { bubbles: true }))
  await nextTick()
  const filteredItems = document.body.querySelectorAll('.palette-item')
  assert.equal(filteredItems.length, 1)
  assert.ok(filteredItems[0].textContent.includes('Creator.SceneDemo.1'))

  key(inputAgain, 'Escape')
  await nextTick()
  assert.equal(open.value, false)
})

test('motion directives and composables degrade safely to immediate target state in jsdom', async t => {
  const {
    vScrollReveal,
    vMagnetic,
    vTilt,
    vMarquee,
    useCountUp,
    useTextScramble,
    useTypewriter,
    useScrollNarrative,
  } = await import(load('src/composables/useMotion.ts'))

  const targetNum = ref(128)
  const targetText = ref('就绪')
  const open = ref(true)
  let countDisplay
  let scrambleDisplay
  let typewriterResult
  let scrollNarrative

  const app = createApp({
    setup() {
      countDisplay = useCountUp(() => targetNum.value)
      scrambleDisplay = useTextScramble(() => targetText.value)
      typewriterResult = useTypewriter(() => '搜索命令与资源包', () => open.value)
      scrollNarrative = useScrollNarrative()
      return () => h('div', { class: 'motion-probe' }, [
        h('span', { class: 'probe-count' }, countDisplay.value),
        h('span', { class: 'probe-scramble' }, scrambleDisplay.value),
        h('span', { class: 'probe-type' }, typewriterResult.displayText.value),
      ])
    },
  })
  app.mount('#app')
  t.after(() => app.unmount())
  await nextTick()

  assert.equal(document.querySelector('.probe-count').textContent, '128')
  assert.equal(document.querySelector('.probe-scramble').textContent, '就绪')
  assert.equal(document.querySelector('.probe-type').textContent, '搜索命令与资源包')
  assert.equal(typewriterResult.isTyping.value, false)

  targetNum.value = 256
  targetText.value = '已更新'
  await nextTick()
  assert.equal(document.querySelector('.probe-count').textContent, '256')
  assert.equal(document.querySelector('.probe-scramble').textContent, '已更新')

  const el = document.querySelector('.motion-probe')
  for (const dir of [vScrollReveal, vMagnetic, vTilt, vMarquee]) {
    dir.mounted(el, { value: true })
    dir.unmounted(el)
  }
  assert.equal(el.classList.contains('is-revealed'), true)

  scrollNarrative.updateFromTarget({ scrollTop: 48 })
  scrollNarrative.resetScrollState()
  assert.equal(scrollNarrative.isScrolled.value, false)
})

test('floating launcher opens navigation without starting the game and stays open in its tools menu', async t => {
  const calls = []
  globalThis.__dockInvoke = (command, args) => { calls.push([command, args]); return Promise.resolve() }
  const loadDock = componentLoader({
    'vue-router': moduleUrl("export const useRouter = () => ({ push(path) { globalThis.__dockRoutes.push(path) } }); export const useRoute = () => ({ path: '/dashboard' })"),
    'vue-i18n': moduleUrl('export const useI18n = () => ({ t: key => key })'),
    '@/stores/app': moduleUrl("export const useAppStore = () => ({ vamRootPath: 'C:/Sample' })"),
    '@/stores/download': moduleUrl('export const useDownloadStore = () => ({ startListeners() {}, stopListeners() {}, fetchQueue() {}, activeAndPendingCount: 0 })'),
    '@tauri-apps/api/core': moduleUrl('export const invoke = (...args) => globalThis.__dockInvoke(...args)'),
  })
  const { default: Sidebar } = await import(loadDock('src/components/layout/AppSidebar.vue'))
  const routes = globalThis.__dockRoutes = []
  const app = createApp(Sidebar)
  app.mount('#app')
  t.after(() => { app.unmount(); delete globalThis.__dockInvoke; delete globalThis.__dockRoutes })
  const dock = document.querySelector('.app-sidebar')
  const trigger = dock.querySelector('.dock-trigger')
  const flyout = dock.querySelector('.dock-flyout')
  assert.ok(flyout.hasAttribute('inert'))
  const tabs = [...flyout.querySelectorAll('.dock-tab')]
  assert.deepEqual(tabs.map(tab => tab.querySelector('svg').dataset.icon), ['dashboard', 'package', 'globe', 'chart', 'tools', 'settings'])
  assert.ok(tabs.every(tab => tab.getAttribute('aria-label') && tab.textContent.trim() === ''))
  assert.equal(tabs[0].getAttribute('aria-current'), 'page')
  dock.dispatchEvent(new dom.window.PointerEvent('pointerenter', { pointerType: 'mouse' }))
  await nextTick()
  assert.equal(flyout.hasAttribute('inert'), false)
  dock.querySelector('[aria-haspopup="menu"]').click()
  await nextTick(); await nextTick()
  dock.dispatchEvent(new dom.window.PointerEvent('pointerleave', { pointerType: 'mouse' }))
  await nextTick()
  assert.equal(flyout.hasAttribute('inert'), false)
  key(document.querySelector('[role="menuitem"]'), 'Escape')
  await nextTick()
  key(trigger, 'Escape')
  await nextTick()
  assert.ok(flyout.hasAttribute('inert'))
  trigger.dispatchEvent(new dom.window.PointerEvent('click', { pointerType: 'touch', bubbles: true }))
  await nextTick()
  assert.equal(flyout.hasAttribute('inert'), false)
  assert.deepEqual(calls, [])
  trigger.dispatchEvent(new dom.window.PointerEvent('click', { pointerType: 'touch', bubbles: true }))
  assert.equal(calls.length, 1)
  tabs[1].click()
  await nextTick()
  assert.deepEqual(routes, ['/packages'])
  assert.ok(flyout.hasAttribute('inert'))
  trigger.click()
  assert.deepEqual(calls, Array(2).fill(['launch_vam_direct', { vamRoot: 'C:/Sample' }]))
})

test('unified titlebar exposes deep drag region, brand logo and syncs window maximize state', async t => {
  let resizeHandler = null
  let maximized = false
  let unlistened = false
  const winActions = []
  globalThis.__titlebarWin = {
    async isDecorated() { return false },
    async isMaximized() { return maximized },
    async onResized(cb) { resizeHandler = cb; return () => { unlistened = true } },
    async minimize() { winActions.push('minimize') },
    async toggleMaximize() { winActions.push('toggleMaximize'); maximized = !maximized },
    async close() { winActions.push('close') },
  }
  globalThis.__titlebarRef = ref
  window.__TAURI_INTERNALS__ = {}
  const loadTitlebar = componentLoader({
    'vue-router': moduleUrl("export const useRouter = () => ({ push() {} }); export const useRoute = () => ({ path: '/settings' })"),
    'vue-i18n': moduleUrl('export const useI18n = () => ({ t: key => key })'),
    pinia: moduleUrl('export const storeToRefs = s => ({ vamInstances: globalThis.__titlebarRef(s.vamInstances), activeInstanceId: globalThis.__titlebarRef(s.activeInstanceId), vamRootPath: globalThis.__titlebarRef(s.vamRootPath), lightTheme: globalThis.__titlebarRef(s.lightTheme) })'),
    '@/stores/app': moduleUrl("export const useAppStore = () => ({ vamInstances: [{ id: '1', name: 'Default' }], activeInstanceId: '1', vamRootPath: 'E:/Game/vam', lightTheme: true, saveInstances() {}, setTheme() {} })"),
    '@/stores/download': moduleUrl('export const useDownloadStore = () => ({ activeAndPendingCount: 0 })'),
    '@tauri-apps/api/window': moduleUrl('export const getCurrentWindow = () => globalThis.__titlebarWin'),
  })
  const { default: SpatialTopBar } = await import(loadTitlebar('src/components/layout/SpatialTopBar.vue'))
  const events = []
  const app = createApp({
    render: () => h(SpatialTopBar, { onMaximizedChange: val => events.push(val) }),
  })
  app.mount('#app')
  t.after(() => {
    app.unmount()
    delete window.__TAURI_INTERNALS__
    delete globalThis.__titlebarWin
    delete globalThis.__titlebarRef
  })
  await new Promise(resolve => setTimeout(resolve, 20))
  await nextTick()

  const header = document.querySelector('.app-titlebar')
  assert.equal(header.getAttribute('data-tauri-drag-region'), 'deep')
  assert.ok(header.classList.contains('is-undecorated'))
  assert.ok(header.querySelector('.brand-logo'))
  assert.ok(header.querySelector('.titlebar-divider'))

  const controls = [...header.querySelectorAll('.window-controls .win-btn')]
  assert.equal(controls.length, 3)
  assert.equal(controls[1].querySelector('svg').dataset.icon, 'win-maximize')

  // 点击最大化按钮并验证图标与事件同步
  controls[1].click()
  await new Promise(resolve => setTimeout(resolve, 20))
  await nextTick()
  assert.deepEqual(winActions, ['toggleMaximize'])
  assert.equal(controls[1].querySelector('svg').dataset.icon, 'win-restore')
  assert.deepEqual(events, [true])

  // 模拟外部触发窗口还原（如 Win+↓ 或拖拽还原），验证 onResized 同步
  maximized = false
  await resizeHandler()
  await nextTick()
  assert.equal(controls[1].querySelector('svg').dataset.icon, 'win-maximize')
  assert.deepEqual(events, [true, false])

  app.unmount()
  assert.equal(unlistened, true)
})
