import { test } from 'node:test'
import assert from 'node:assert/strict'
import { HeatingHistory } from './heating-history.ts'

const key = 'kettle'
const memory = () => {
  const values = new Map()
  return {
    getItem: key => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
  }
}

const sample = (history, mode, temperature, now, target = 80) =>
  history.observe({ mode, temperature, target, error: null }, now)

test('learns a slower finish and scales the curve for a different fill', () => {
  const store = memory()
  const training = new HeatingHistory(key, store)
  for (const [temperature, time] of [[50, 0], [60, 10], [70, 20], [74, 30], [77, 40], [80, 50]]) {
    sample(training, 3, temperature, time)
  }
  sample(training, 0, 80, 52)

  const reloaded = new HeatingHistory(key, store)
  assert.equal(sample(reloaded, 3, 60, 0).phase, 'heating')
  assert.equal(sample(reloaded, 3, 65, 10).phase, 'heating')
  assert.equal(sample(reloaded, 3, 70, 20).etaSeconds, 64)
})

test('learns IQ Boil pauses and uses their elapsed time in the estimate', () => {
  const store = memory()
  const training = new HeatingHistory(key, store)
  for (const [temperature, time] of [[70, 0], [80, 10], [80, 16], [90, 26], [90, 32], [99, 44]]) {
    sample(training, 5, temperature, time, 0)
  }
  sample(training, 0, 99, 46, 0)

  const reloaded = new HeatingHistory(key, store)
  sample(reloaded, 5, 70, 0, 0)
  const beforePause = sample(reloaded, 5, 80, 10, 0)
  const duringPause = sample(reloaded, 5, 80, 14, 0)
  assert.equal(beforePause.etaSeconds, 36)
  assert.equal(duringPause.etaSeconds, 32)
  assert.equal(sample(new HeatingHistory(key, store), 1, 80, 10, 0).etaSeconds, null)
})

test('omits estimates before a measurable rise or after telemetry stalls', () => {
  const history = new HeatingHistory(key)
  assert.equal(sample(history, 3, 50, 0).etaSeconds, null)
  assert.equal(sample(history, 3, 53, 3).etaSeconds, null)
  assert.equal(sample(history, 3, 55, 5).etaSeconds, 25)
  for (const now of [15, 25, 35]) sample(history, 3, 55, now)
  assert.equal(sample(history, 3, 55, 36).etaSeconds, null)
})

test('does not save interrupted cycles or runs with missing telemetry', () => {
  const store = memory()
  const history = new HeatingHistory(key, store)
  sample(history, 3, 50, 0)
  sample(history, 3, 65, 10)
  history.interrupt()
  sample(history, 0, 80, 13)
  sample(history, 3, 50, 20)
  sample(history, 3, 65, 30)
  sample(history, 0, 80, 70)
  assert.equal(store.getItem(key), null)
})

test('keep-warm maintenance does not restart the ETA after reaching the target', () => {
  const history = new HeatingHistory(key)
  assert.equal(sample(history, 4, 65, 0).phase, 'heating')
  assert.deepEqual(sample(history, 4, 80, 14), { phase: 'holding', etaSeconds: null })
  assert.deepEqual(sample(history, 4, 77, 17), { phase: 'holding', etaSeconds: null })
  assert.equal(sample(history, 0, 77, 20).phase, 'idle')
})
