type Kind = 'boil' | 'warm' | 'iq'
type Point = [temperature: number, seconds: number]
type Profile = { kind: Kind; target: number; points: Point[] }
type Run = Profile & { mode: number; started: number; lastSeen: number; lastPlateau?: number }

export type HeatingReading = {
  mode: number | null
  temperature: number | null
  target: number | null
  error: number | null
}

export type HeatingProgress = {
  phase: 'idle' | 'heating' | 'holding' | 'active'
  etaSeconds: number | null
}

const profileLimit = 8
const sampleGap = 15
const minimumRise = 5

function plan({ mode, target }: HeatingReading): { kind: Kind; target: number } | null {
  if (mode === 1 || mode === 2) return { kind: 'boil', target: 100 }
  if (mode === 5) return { kind: 'iq', target: 100 }
  if ((mode === 3 || mode === 4) && target !== null && target >= 30 && target <= 100) {
    return { kind: 'warm', target }
  }
  return null
}

function timeAt(points: Point[], temperature: number): number | undefined {
  if (temperature < points[0][0]) return
  const index = points.findIndex(([value]) => value >= temperature)
  if (index < 0) return
  const [high, end] = points[index]
  if (index === 0 || high === temperature) return end
  const [low, start] = points[index - 1]
  return start + (end - start) * (temperature - low) / (high - low)
}

const lastPoint = (points: Point[]) => points[points.length - 1]
const median = (values: number[]) => {
  const sorted = [...values].sort((a, b) => a - b)
  const middle = Math.floor(sorted.length / 2)
  return (sorted[middle] + sorted[Math.ceil(sorted.length / 2) - 1]) / 2
}

function learnedTime(run: Run, profile: Profile, peak: number, elapsed: number): number | undefined {
  const [top, finish] = lastPoint(profile.points)
  const finishTemperature = run.kind === 'warm' ? Math.min(run.target, top) : top
  if (profile.kind !== run.kind || (run.kind === 'warm' && top < run.target - 1.5) || peak < profile.points[0][0]) return
  if (peak >= finishTemperature) return 0
  const current = timeAt(profile.points, peak)
  const end = finishTemperature < top ? timeAt(profile.points, finishTemperature) : finish
  if (current === undefined || end === undefined) return

  // Calibrate the historical curve against this fill, using the last shared rise in temperature.
  const anchor = Math.max(run.points[0][0], profile.points[0][0], peak - 15)
  const historicalAnchor = timeAt(profile.points, anchor)
  const liveAnchor = timeAt(run.points, anchor)
  const livePeak = timeAt(run.points, peak)!
  const scale = peak - anchor >= minimumRise && historicalAnchor !== undefined && liveAnchor !== undefined
    && current - historicalAnchor >= 2
    ? Math.max(0.35, Math.min(3, (livePeak - liveAnchor) / (current - historicalAnchor)))
    : 1
  // A flat section can be real, especially around the two IQ Boil pauses.
  return Math.max(0, (end - current) * scale - (elapsed - livePeak))
}

function estimate(run: Run, profiles: Profile[], elapsed: number): number | null {
  const [peak] = lastPoint(run.points)
  const reached = timeAt(run.points, peak)!
  if (elapsed - reached > 30) return null
  if (peak - run.points[0][0] < minimumRise) return null
  const matching = profiles.flatMap(profile => {
    const seconds = learnedTime(run, profile, peak, elapsed)
    return seconds === undefined ? [] : [seconds]
  })
  if (matching.length) return median(matching)

  // Before the first completed run, wait for a measurable rise before extrapolating.
  const anchor = Math.max(run.points[0][0], peak - 12)
  const rise = peak - anchor
  const seconds = elapsed - timeAt(run.points, anchor)!
  const remaining = Math.max(0, run.target - peak)
  return Math.min(1800, remaining * seconds / rise)
}

function validProfile(value: unknown): value is Profile {
  if (!value || typeof value !== 'object') return false
  const { kind, target, points } = value as Profile
  return (kind === 'boil' || kind === 'warm' || kind === 'iq')
    && Number.isFinite(target) && target >= 30 && target <= 100
    && Array.isArray(points) && points.length >= 2 && points.length <= 256
    && points.every((point, index) => Array.isArray(point) && point.length === 2
      && Number.isFinite(point[0]) && point[0] >= 0 && point[0] <= 105
      && Number.isFinite(point[1]) && point[1] >= 0 && point[1] <= 1800
      && (index === 0 || point[0] >= points[index - 1][0] && point[1] >= points[index - 1][1]))
}

export class HeatingHistory {
  private profiles: Profile[]
  private run: Run | null = null
  private held: { mode: number; target: number; lastSeen: number } | null = null
  private readonly storageKey: string
  private readonly storage?: Pick<Storage, 'getItem' | 'setItem'>

  constructor(storageKey: string, storage?: Pick<Storage, 'getItem' | 'setItem'>) {
    this.storageKey = storageKey
    this.storage = storage
    try {
      const saved: unknown = JSON.parse(storage?.getItem(storageKey) ?? '[]')
      this.profiles = Array.isArray(saved) ? saved.filter(validProfile).slice(-3 * profileLimit) : []
    } catch {
      this.profiles = []
    }
  }

  interrupt() {
    this.run = null
    this.held = null
  }

  private finish(run: Run, temperature: number, elapsed: number) {
    const [peak, atPeak] = lastPoint(run.points)
    const end = Math.max(peak, temperature)
    const tolerance = run.kind === 'warm' ? 1.5 : 4
    if (end < run.target - tolerance || end - run.points[0][0] < minimumRise
      || elapsed - atPeak > 30 || elapsed > 1800) return

    const profile: Profile = { kind: run.kind, target: run.target, points: [...run.points, [end, elapsed]] }
    if (!validProfile(profile)) return
    const old = this.profiles.filter(item => item.kind === profile.kind).slice(1 - profileLimit)
    this.profiles = [...this.profiles.filter(item => item.kind !== profile.kind), ...old, profile]
    try {
      this.storage?.setItem(this.storageKey, JSON.stringify(this.profiles))
    } catch {
      // The in-memory history still works when storage is unavailable or full.
    }
  }

  observe(reading: HeatingReading, now: number): HeatingProgress {
    const { mode, temperature, error } = reading
    const heat = plan(reading)
    if (error || temperature === null || !Number.isFinite(temperature) || temperature < 0 || temperature > 105) {
      this.interrupt()
      return { phase: mode ? 'active' : 'idle', etaSeconds: null }
    }

    const run = this.run
    if (run && now - run.lastSeen > sampleGap) this.run = null
    if (this.run && (!heat || mode !== this.run.mode || heat.target !== this.run.target)) {
      if (mode === 0) this.finish(this.run, temperature, now - this.run.started)
      this.run = null
    }
    if (!heat || mode === null) {
      this.held = null
      return { phase: mode ? 'active' : 'idle', etaSeconds: null }
    }

    const keepWarm = mode === 2 || mode === 4
    const holding = this.held?.mode === mode && this.held.target === heat.target && now - this.held.lastSeen <= sampleGap
    this.held = null
    if (keepWarm && (holding || temperature >= heat.target)) {
      if (this.run) this.finish(this.run, temperature, now - this.run.started)
      this.run = null
      this.held = { mode, target: heat.target, lastSeen: now }
      return { phase: 'holding', etaSeconds: null }
    }

    if (!this.run || temperature < lastPoint(this.run.points)[0] - 4) {
      this.run = { ...heat, mode, started: now, lastSeen: now, points: [[temperature, 0]] }
    }
    const current = this.run
    const elapsed = now - current.started
    current.lastSeen = now
    if (elapsed > 1800 || current.points.length >= 255) {
      this.run = null
      return { phase: 'heating', etaSeconds: null }
    }

    const [peak, peakAt] = lastPoint(current.points)
    if (temperature > peak) {
      // Keep the last reading before a rise so interpolation retains time spent on a plateau.
      if (current.lastPlateau !== undefined && current.lastPlateau > peakAt) {
        current.points.push([peak, current.lastPlateau])
      }
      current.points.push([temperature, elapsed])
      current.lastPlateau = undefined
    } else if (temperature === peak) {
      current.lastPlateau = elapsed
    }
    return { phase: 'heating', etaSeconds: estimate(current, this.profiles, elapsed) }
  }
}
