import { ref, watch } from 'vue'
import { springEasing } from '../utils/spring'

export const qualityLevels = ['ultra', 'standard', 'performance', 'reduced'] as const
export type QualityLevel = (typeof qualityLevels)[number]
function read(key: string): QualityLevel {
  try {
    return qualityLevels.find((level) => level === localStorage.getItem(key)) ?? 'standard'
  } catch {
    return 'standard'
  }
}
export const materialLevel = ref(read('vamlibrary-material'))
export const motionLevel = ref(read('vamlibrary-motion'))

export function installDisplayPreferences() {
  const root = document.documentElement
  if (typeof CSS !== 'undefined' && CSS.supports('animation-timing-function', 'linear(0, 1)'))
    root.style.setProperty('--physical-spring', springEasing())
  const media = (query: string) =>
    typeof window.matchMedia === 'function' ? window.matchMedia(query) : undefined
  const reduce = media('(prefers-reduced-motion: reduce)')
  const solid = media('(prefers-reduced-transparency: reduce)')
  const contrast = media('(forced-colors: active)')
  const sync = () => {
    root.dataset.materialLevel =
      contrast?.matches || solid?.matches ? 'reduced' : materialLevel.value
    root.dataset.motionLevel = reduce?.matches ? 'reduced' : motionLevel.value
  }
  const active = () =>
    root.toggleAttribute('data-window-inactive', document.hidden || !document.hasFocus())
  const stop = watch(
    [materialLevel, motionLevel],
    () => {
      try {
        localStorage.setItem('vamlibrary-material', materialLevel.value)
        localStorage.setItem('vamlibrary-motion', motionLevel.value)
      } catch {
        /* The selected levels still apply to this session. */
      }
      sync()
    },
    { flush: 'sync' },
  )
  for (const m of [reduce, solid, contrast]) m?.addEventListener?.('change', sync)
  document.addEventListener('visibilitychange', active)
  window.addEventListener('blur', active)
  window.addEventListener('focus', active)
  sync()
  return () => {
    stop()
    for (const m of [reduce, solid, contrast]) m?.removeEventListener?.('change', sync)
    document.removeEventListener('visibilitychange', active)
    window.removeEventListener('blur', active)
    window.removeEventListener('focus', active)
  }
}
