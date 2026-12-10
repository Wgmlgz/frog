import { test } from 'node:test'
import assert from 'node:assert/strict'
import { TemperatureHistory, temperatureSegments } from './temperature-history.ts'

test('persists heating and cooling samples and keeps connection gaps in the trace', () => {
  const values = new Map()
  const storage = {
    getItem: key => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
  }
  const time = 2_000_000_000_000
  const history = new TemperatureHistory('kettle', storage, time)
  history.record(time, 48)
  history.record(time + 2500, 53)
  history.breakLine()
  history.record(time + 9000, 70)
  history.record(time + 17_000, 69)
  history.record(time + 48_000, 64)
  history.flush(time + 48_000)
  const reloaded = new TemperatureHistory('kettle', storage, time + 48_000)
  const segments = temperatureSegments(reloaded.samples, time, time + 60_000)
  assert.deepEqual(segments.map(segment => segment.map(sample => sample[1])), [[48, 53], [70, 69], [64]])
  assert.equal(new TemperatureHistory('kettle', storage, time + 25 * 60 * 60 * 1000).samples.length, 0)
})
