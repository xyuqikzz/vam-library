/** Unit step response of a damped spring, sampled for CSS linear() and the design lab. */
export function springAt(seconds: number, stiffness = 360, damping = 36, mass = 1): number {
  const w = Math.sqrt(Math.max(1, stiffness) / Math.max(0.1, mass))
  const z = Math.max(0.01, damping) / (2 * Math.sqrt(Math.max(1, stiffness) * Math.max(0.1, mass)))
  if (Math.abs(z - 1) < 0.001) return 1 - Math.exp(-w * seconds) * (1 + w * seconds)
  if (z < 1) {
    const v = w * Math.sqrt(1 - z * z)
    return (
      1 -
      Math.exp(-z * w * seconds) * (Math.cos(v * seconds) + ((z * w) / v) * Math.sin(v * seconds))
    )
  }
  const v = Math.sqrt(z * z - 1),
    a = -w * (z - v),
    b = -w * (z + v)
  return 1 - (b * Math.exp(a * seconds) - a * Math.exp(b * seconds)) / (b - a)
}
export function springEasing(stiffness = 360, damping = 36, mass = 1) {
  const duration = Math.min(2, Math.max(0.28, (12 * mass) / damping))
  const values = Array.from({ length: 25 }, (_, n) =>
    n === 24 ? '1' : springAt((n / 24) * duration, stiffness, damping, mass).toFixed(4),
  )
  return 'linear(' + values.join(',') + ')'
}
