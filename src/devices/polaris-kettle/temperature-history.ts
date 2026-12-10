export type TemperatureSample = [at: number, celsius: number, gap?: true]

const retention = 24 * 60 * 60 * 1000
const saveInterval = 30_000
const sampleLimit = 16_000

function validSample(sample: unknown): sample is TemperatureSample {
  return Array.isArray(sample) && (sample.length === 2 || sample.length === 3 && sample[2] === true)
    && Number.isFinite(sample[0]) && Number.isFinite(sample[1]) && sample[1] >= 0 && sample[1] <= 105
}

export class TemperatureHistory {
  readonly samples: TemperatureSample[]
  private readonly storageKey: string
  private readonly storage?: Pick<Storage, 'getItem' | 'setItem'>
  private lastSave: number
  private gap = true
  private dirty = false

  constructor(storageKey: string, storage?: Pick<Storage, 'getItem' | 'setItem'>, now = Date.now()) {
    this.storageKey = storageKey
    this.storage = storage
    this.lastSave = now - saveInterval
    try {
      const saved: unknown = JSON.parse(storage?.getItem(storageKey) ?? '[]')
      this.samples = Array.isArray(saved) ? saved.filter(validSample)
        .filter(([at]) => at >= now - retention && at <= now).slice(-sampleLimit) : []
    } catch {
      this.samples = []
    }
  }

  breakLine() {
    this.gap = true
  }

  record(at: number, temperature: number | null) {
    if (temperature === null || !Number.isFinite(temperature) || temperature < 0 || temperature > 105) {
      this.breakLine()
      return
    }
    const last = this.samples.at(-1)
    if (last && at === last[0]) return
    if (last && at < last[0]) {
      // Keep timestamps sorted if the system clock was moved backwards.
      this.samples.splice(this.samples.findIndex(sample => sample[0] >= at))
      this.breakLine()
    } else if (last && at - last[0] < 1800 && !this.gap) {
      return
    }
    this.samples.push(this.gap ? [at, temperature, true] : [at, temperature])
    this.gap = false
    this.dirty = true
    if (this.samples.length > sampleLimit) this.samples.splice(0, this.samples.length - sampleLimit)
    if (at < this.lastSave || at - this.lastSave >= saveInterval) this.flush(at)
  }

  flush(now = Date.now()) {
    if (!this.dirty) return
    const expired = this.samples.findIndex(([at]) => at >= now - retention)
    if (expired !== 0) this.samples.splice(0, expired < 0 ? this.samples.length : expired)
    this.lastSave = now
    this.dirty = false
    try { this.storage?.setItem(this.storageKey, JSON.stringify(this.samples)) } catch { /* retain the trace in memory */ }
  }
}

export function temperatureSegments(samples: readonly TemperatureSample[], start: number, end: number) {
  const segments: TemperatureSample[][] = []
  let current: TemperatureSample[] | undefined
  for (const sample of samples) {
    const [at, , gap] = sample
    if (at < start || at > end) continue
    const previous = current?.at(-1)
    if (!current || gap || (previous && at - previous[0] > 22_000)) {
      current = []
      segments.push(current)
    }
    current.push(sample)
  }
  return segments
}
