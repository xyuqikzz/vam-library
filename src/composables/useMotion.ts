/**
 * VAM Library 高性能动效系统（16 种微交互与物理过渡）
 * 严守三条性能原则：
 * 1. 微交互控制在 100-200ms，过渡控制在 200-300ms；
 * 2. 仅驱动 transform、opacity 与径向变量，零布局属性动画；
 * 3. 在 prefers-reduced-motion 或 JSDOM 无头测试沙盒中自动无副作用直达终态。
 */
import { onBeforeUnmount, ref, watch, type Directive, type Ref } from 'vue'

/** 检测是否为无头测试环境（如 JSDOM / productionStartup 沙盒） */
export function isHeadlessMotionEnv(): boolean {
  if (typeof window === 'undefined' || typeof document === 'undefined') return true
  const ua =
    window.navigator?.userAgent ||
    (typeof navigator !== 'undefined' ? navigator.userAgent || '' : '')
  if (/jsdom/i.test(ua)) return true
  if (typeof window.requestAnimationFrame !== 'function') return true
  if (typeof window.matchMedia !== 'function') return true
  return false
}

/** 检测用户系统是否开启了“减少动态效果” */
export function isReducedMotionPreferred(): boolean {
  if (isHeadlessMotionEnv() || document.documentElement.dataset?.motionLevel === 'reduced' || document.hidden) return true
  if (typeof window.matchMedia !== 'function') return false
  try {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches
  } catch {
    return false
  }
}

function pointerMotionAllowed() {
  return !isReducedMotionPreferred() && document.documentElement.dataset?.motionLevel !== 'performance' &&
    !document.documentElement.hasAttribute('data-window-inactive')
}

type CleanupFn = () => void
const directiveCleanups = new WeakMap<HTMLElement, Map<string, CleanupFn>>()

function registerCleanup(el: HTMLElement, key: string, fn: CleanupFn): void {
  let map = directiveCleanups.get(el)
  if (!map) {
    map = new Map()
    directiveCleanups.set(el, map)
  }
  const prev = map.get(key)
  if (prev) prev()
  map.set(key, fn)
}

function runCleanup(el: HTMLElement, key: string): void {
  const map = directiveCleanups.get(el)
  if (!map) return
  const fn = map.get(key)
  if (fn) {
    fn()
    map.delete(key)
  }
}

/**
 * 2. Scroll Reveal 滚动显示指令（v-scroll-reveal）
 * 元素进入视口时以 240ms Ease Out 轻盈上浮显现；在无 IntersectionObserver 环境下立即显现。
 */
export const vScrollReveal: Directive<HTMLElement, { delay?: number } | boolean | undefined> = {
  mounted(el, binding) {
    if (binding.value === false) return
    el.classList.add('motion-scroll-reveal')
    const delay = typeof binding.value === 'object' && binding.value?.delay ? binding.value.delay : 0
    if (delay > 0) {
      el.style.setProperty('--reveal-delay', `${Math.min(delay, 180)}ms`)
    }

    if (
      isReducedMotionPreferred() ||
      typeof IntersectionObserver === 'undefined'
    ) {
      el.classList.add('is-revealed')
      return
    }

    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            el.classList.add('is-revealed')
            observer.disconnect()
            break
          }
        }
      },
      { threshold: 0.06, rootMargin: '0px 0px -24px 0px' },
    )
    observer.observe(el)

    // 兜底定时器：避免极高容器在首屏始终未触发阈值
    const fallbackTimer = window.setTimeout(() => {
      el.classList.add('is-revealed')
      observer.disconnect()
    }, 320)

    registerCleanup(el, 'reveal', () => {
      window.clearTimeout(fallbackTimer)
      observer.disconnect()
    })
  },
  unmounted(el) {
    runCleanup(el, 'reveal')
  },
}

/**
 * 4. Magnetic Button 磁吸按钮指令（v-magnetic）
 * 悬停核心按钮时向指针方向产生克制微偏移（最大 ±3.5px），移出后弹性归位。
 */
export const vMagnetic: Directive<HTMLElement, { strength?: number } | boolean | undefined> = {
  mounted(el, binding) {
    if (binding.value === false) return
    el.classList.add('motion-magnetic')
    if (isHeadlessMotionEnv()) return

    const maxShift = typeof binding.value === 'object' && binding.value?.strength
      ? Math.min(5, Math.max(1.5, binding.value.strength))
      : 3.5

    let rafId = 0
    const onMove = (event: PointerEvent) => {
      if ((el as HTMLButtonElement).disabled || rafId || !pointerMotionAllowed()) return
      rafId = window.requestAnimationFrame(() => {
        rafId = 0
        const rect = el.getBoundingClientRect()
        if (rect.width <= 0 || rect.height <= 0) return
        const nx = ((event.clientX - rect.left) / rect.width - 0.5) * 2
        const ny = ((event.clientY - rect.top) / rect.height - 0.5) * 2
        const tx = Math.max(-maxShift, Math.min(maxShift, nx * maxShift))
        const ty = Math.max(-maxShift, Math.min(maxShift, ny * maxShift))
        el.style.setProperty('--mag-x', `${tx.toFixed(2)}px`)
        el.style.setProperty('--mag-y', `${ty.toFixed(2)}px`)
      })
    }
    const onLeave = () => {
      if (rafId) {
        window.cancelAnimationFrame(rafId)
        rafId = 0
      }
      el.style.setProperty('--mag-x', '0px')
      el.style.setProperty('--mag-y', '0px')
    }

    el.addEventListener('pointermove', onMove, { passive: true })
    el.addEventListener('pointerleave', onLeave, { passive: true })
    registerCleanup(el, 'magnetic', () => {
      if (rafId) window.cancelAnimationFrame(rafId)
      el.removeEventListener('pointermove', onMove)
      el.removeEventListener('pointerleave', onLeave)
      el.classList.remove('motion-magnetic')
    })
  },
  unmounted(el) {
    runCleanup(el, 'magnetic')
  },
}

/**
 * 6. 3D Tilt 3D 倾斜指令（v-tilt）
 * 卡片随指针位置呈现 Apple TV 海报级的轻盈立体微倾（最大 ±3.2°），移出即复位。
 */
export const vTilt: Directive<HTMLElement, { maxDeg?: number } | boolean | undefined> = {
  mounted(el, binding) {
    if (binding.value === false) return
    el.classList.add('motion-tilt')
    if (isHeadlessMotionEnv()) return

    const maxDeg = typeof binding.value === 'object' && binding.value?.maxDeg
      ? Math.min(6, Math.max(1, binding.value.maxDeg))
      : 3.2

    let rafId = 0
    const onMove = (event: PointerEvent) => {
      if (rafId || !pointerMotionAllowed()) return
      rafId = window.requestAnimationFrame(() => {
        rafId = 0
        const rect = el.getBoundingClientRect()
        if (rect.width <= 0 || rect.height <= 0) return
        const px = (event.clientX - rect.left) / rect.width
        const py = (event.clientY - rect.top) / rect.height
        const ry = (px - 0.5) * 2 * maxDeg
        const rx = (0.5 - py) * 2 * maxDeg
        el.style.setProperty('--tilt-rx', `${rx.toFixed(2)}deg`)
        el.style.setProperty('--tilt-ry', `${ry.toFixed(2)}deg`)
      })
    }
    const onLeave = () => {
      if (rafId) {
        window.cancelAnimationFrame(rafId)
        rafId = 0
      }
      el.style.setProperty('--tilt-rx', '0deg')
      el.style.setProperty('--tilt-ry', '0deg')
    }

    el.addEventListener('pointermove', onMove, { passive: true })
    el.addEventListener('pointerleave', onLeave, { passive: true })
    registerCleanup(el, 'tilt', () => {
      if (rafId) window.cancelAnimationFrame(rafId)
      el.removeEventListener('pointermove', onMove)
      el.removeEventListener('pointerleave', onLeave)
      el.classList.remove('motion-tilt')
    })
  },
  unmounted(el) {
    runCleanup(el, 'tilt')
  },
}

/**
 * 14. Marquee 跑马灯指令（v-marquee）
 * 当卡片标题或路径文本超出容器宽度时，悬停自动平滑横向滚动展示完整内容，移开复位。
 */
export const vMarquee: Directive<HTMLElement, boolean | undefined> = {
  mounted(el, binding) {
    if (binding.value === false) return
    el.classList.add('motion-marquee')
    if (isHeadlessMotionEnv()) return

    const triggerEl = el.closest('.package-card, .cockpit-env, .path-display') || el
    const onEnter = () => {
      if (!pointerMotionAllowed()) return
      const overflow = el.scrollWidth - el.clientWidth
      if (overflow > 6) {
        const duration = Math.min(6, Math.max(2.2, overflow / 36))
        el.style.setProperty('--marquee-shift', `-${Math.ceil(overflow + 12)}px`)
        el.style.setProperty('--marquee-duration', `${duration.toFixed(2)}s`)
        el.classList.add('is-marquee-active')
      }
    }
    const onLeave = () => {
      el.classList.remove('is-marquee-active')
      el.style.removeProperty('--marquee-shift')
    }

    triggerEl.addEventListener('pointerenter', onEnter, { passive: true })
    triggerEl.addEventListener('pointerleave', onLeave, { passive: true })
    registerCleanup(el, 'marquee', () => {
      triggerEl.removeEventListener('pointerenter', onEnter)
      triggerEl.removeEventListener('pointerleave', onLeave)
      el.classList.remove('motion-marquee', 'is-marquee-active')
    })
  },
  unmounted(el) {
    runCleanup(el, 'marquee')
  },
}

/**
 * 10. Count Up 数字递增组合式（260ms easeOutQuart）
 * 在数据看板与统计舱中让数值从旧值平滑滚动到新值；无头环境直接同步输出终值。
 */
export function useCountUp(
  source: () => number,
  formatter: (value: number) => string = (v) => Math.round(v).toLocaleString(),
  duration = 260,
): Ref<string> {
  const initial = Number.isFinite(source()) ? source() : 0
  const display = ref<string>(formatter(initial))
  let currentVal = initial
  let rafId = 0

  const stop = () => {
    if (rafId && typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      window.cancelAnimationFrame(rafId)
      rafId = 0
    }
  }

  watch(
    source,
    (nextRaw) => {
      const target = Number.isFinite(nextRaw) ? nextRaw : 0
      stop()
      if (isReducedMotionPreferred() || target === currentVal) {
        currentVal = target
        display.value = formatter(target)
        return
      }
      const startVal = currentVal
      const startTime = typeof performance !== 'undefined' ? performance.now() : Date.now()
      const step = (now: number) => {
        const elapsed = Math.max(0, now - startTime)
        const progress = Math.min(1, elapsed / duration)
        // easeOutQuart：快进慢停，自然精准
        const eased = 1 - Math.pow(1 - progress, 4)
        currentVal = startVal + (target - startVal) * eased
        display.value = formatter(progress >= 1 ? target : currentVal)
        if (progress < 1) {
          rafId = window.requestAnimationFrame(step)
        } else {
          currentVal = target
          rafId = 0
        }
      }
      rafId = window.requestAnimationFrame(step)
    },
    { flush: 'sync' },
  )

  onBeforeUnmount(stop)
  return display
}

const SCRAMBLE_GLYPHS = '0123456789ABCDEFGHJKLMNPQRSTUVWXYZ'

/**
 * 7. Text Scramble 文字解码组合式（200ms 短促解码）
 * 用于环境就绪状态徽章与版本刷新提示；无头或减少动态效果时直接同步输出原文本。
 */
export function useTextScramble(source: () => string, duration = 200): Ref<string> {
  const display = ref<string>(source() || '')
  let rafId = 0

  const stop = () => {
    if (rafId && typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      window.cancelAnimationFrame(rafId)
      rafId = 0
    }
  }

  watch(
    source,
    (target) => {
      stop()
      const text = target || ''
      if (isReducedMotionPreferred() || !text) {
        display.value = text
        return
      }
      const startTime = typeof performance !== 'undefined' ? performance.now() : Date.now()
      const step = (now: number) => {
        const progress = Math.min(1, Math.max(0, (now - startTime) / duration))
        const letters = Array.from(text)
        const lockedCount = Math.floor(progress * letters.length)
        let out = ''
        for (let i = 0; i < letters.length; i++) {
          const ch = letters[i]
          if (i < lockedCount || /\s/.test(ch)) {
            out += ch
          } else {
            const idx = Math.floor((now / 28 + i * 7) % SCRAMBLE_GLYPHS.length)
            out += SCRAMBLE_GLYPHS[idx]
          }
        }
        display.value = progress >= 1 ? text : out
        if (progress < 1) {
          rafId = window.requestAnimationFrame(step)
        } else {
          rafId = 0
        }
      }
      rafId = window.requestAnimationFrame(step)
    },
    { flush: 'sync' },
  )

  onBeforeUnmount(stop)
  return display
}

/**
 * 12. 打字机效果组合式（240ms 快速打字，完成后柔和隐去光标）
 * 用于 Ctrl+K 命令面板唤醒引导，无头环境下直接返回完整文案。
 */
export function useTypewriter(
  source: () => string,
  active: () => boolean,
  duration = 240,
): { displayText: Ref<string>; isTyping: Ref<boolean> } {
  const displayText = ref<string>(source() || '')
  const isTyping = ref<boolean>(false)
  let rafId = 0

  const stop = () => {
    if (rafId && typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      window.cancelAnimationFrame(rafId)
      rafId = 0
    }
  }

  watch(
    [active, source],
    ([isOpen, target]) => {
      stop()
      const text = target || ''
      if (!isOpen || isReducedMotionPreferred() || !text) {
        displayText.value = text
        isTyping.value = false
        return
      }
      isTyping.value = true
      displayText.value = ''
      const letters = Array.from(text)
      const startTime = typeof performance !== 'undefined' ? performance.now() : Date.now()
      const step = (now: number) => {
        const progress = Math.min(1, Math.max(0, (now - startTime) / duration))
        const count = Math.max(1, Math.round(progress * letters.length))
        displayText.value = letters.slice(0, count).join('')
        if (progress < 1) {
          rafId = window.requestAnimationFrame(step)
        } else {
          displayText.value = text
          isTyping.value = false
          rafId = 0
        }
      }
      rafId = window.requestAnimationFrame(step)
    },
    { immediate: true },
  )

  onBeforeUnmount(stop)
  return { displayText, isTyping }
}

/**
 * 5 & 9. 滚动叙事与视差滚动组合式
 * 通过 rAF 节流监听滚动深度，驱动 iOS 27 顶栏均匀磨砂切换与柔和视差偏移。
 */
export function useScrollNarrative() {
  const scrollDepth = ref(0)
  const isScrolled = ref(false)
  const parallaxY = ref(0)
  let rafId = 0

  function updateFromTarget(target: EventTarget | null) {
    if (!(target instanceof HTMLElement)) return
    const top = target.scrollTop || 0
    if (rafId) return
    if (isHeadlessMotionEnv()) {
      scrollDepth.value = top
      isScrolled.value = top > 10
      parallaxY.value = 0
      return
    }
    rafId = window.requestAnimationFrame(() => {
      rafId = 0
      scrollDepth.value = top
      isScrolled.value = top > 10
      // 克制的背景视差位移上限 24px，仅用于 transform: translate3d
      parallaxY.value = pointerMotionAllowed() ? Math.min(24, top * 0.12) : 0
    })
  }

  function resetScrollState() {
    scrollDepth.value = 0
    isScrolled.value = false
    parallaxY.value = 0
  }

  onBeforeUnmount(() => {
    if (rafId && typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      window.cancelAnimationFrame(rafId)
      rafId = 0
    }
  })

  return {
    scrollDepth,
    isScrolled,
    parallaxY,
    updateFromTarget,
    resetScrollState,
  }
}
