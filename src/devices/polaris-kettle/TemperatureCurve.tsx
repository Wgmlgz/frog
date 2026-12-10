import { useEffect, useRef, useState } from 'react'
import { temperatureSegments, type TemperatureSample } from './temperature-history'

const intervals = [
  { title: '5 min', duration: 5 * 60_000 },
  { title: '1 h', duration: 60 * 60_000 },
  { title: '24 h', duration: 24 * 60 * 60_000 },
]

function draw(
  canvas: HTMLCanvasElement,
  segments: TemperatureSample[][],
  start: number,
  end: number,
  low: number,
  high: number,
) {
  const { width, height } = canvas.getBoundingClientRect()
  if (!width || !height) return
  const pixels = window.devicePixelRatio || 1
  canvas.width = Math.round(width * pixels)
  canvas.height = Math.round(height * pixels)
  const context = canvas.getContext('2d')
  if (!context) return
  context.scale(pixels, pixels)
  const x = (at: number) => 2 + (at - start) / (end - start) * (width - 4)
  const y = (temperature: number) => 3 + (high - temperature) / (high - low) * (height - 6)
  const ink = getComputedStyle(canvas).color
  context.strokeStyle = ink
  context.fillStyle = ink
  context.globalAlpha = 0.18
  context.setLineDash([3, 5])
  for (const temperature of [low, (low + high) / 2, high]) {
    context.beginPath()
    context.moveTo(0, y(temperature))
    context.lineTo(width, y(temperature))
    context.stroke()
  }
  context.setLineDash([])
  context.lineWidth = 2
  context.lineJoin = 'round'
  context.lineCap = 'round'

  for (const segment of segments) {
    const [first, ...rest] = segment
    const last = segment[segment.length - 1]
    context.globalAlpha = 0.62
    context.beginPath()
    if (rest.length === 0) {
      context.arc(x(first[0]), y(first[1]), 2, 0, Math.PI * 2)
      context.fill()
      continue
    }
    context.moveTo(x(first[0]), y(first[1]))
    for (const [at, temperature] of rest) context.lineTo(x(at), y(temperature))
    context.stroke()
    context.lineTo(x(last[0]), height)
    context.lineTo(x(first[0]), height)
    context.closePath()
    context.globalAlpha = 0.07
    context.fill()
  }
}

export default function TemperatureCurve({ samples, now }: { samples: TemperatureSample[]; now: number }) {
  const [range, setRange] = useState(intervals[0].duration)
  const canvas = useRef<HTMLCanvasElement>(null)
  const earliest = samples[0]?.[0] ?? now
  const start = Math.max(now - range, Math.min(earliest, now - 60_000))
  const segments = temperatureSegments(samples, start, now)
  const temperatures = segments.flatMap(segment => segment.map(sample => sample[1]))
  const min = temperatures.length ? Math.min(...temperatures) : 0
  const max = temperatures.length ? Math.max(...temperatures) : 100
  const low = Math.max(0, Math.floor(min / 10) * 10 - 5)
  const high = Math.ceil(max / 10) * 10 + 5

  useEffect(() => {
    const element = canvas.current
    if (!element) return
    const redraw = () => draw(element, segments, start, now, low, high)
    redraw()
    const observer = new ResizeObserver(redraw)
    observer.observe(element)
    const theme = window.matchMedia('(prefers-color-scheme: dark)')
    theme.addEventListener('change', redraw)
    return () => {
      observer.disconnect()
      theme.removeEventListener('change', redraw)
    }
  }, [segments, start, now, low, high])

  const minutes = Math.max(1, Math.round((now - start) / 60_000))
  const leftTime = minutes >= 60 ? `${Math.round(minutes / 60)} h ago` : `${minutes} min ago`

  return <div className="relative space-y-2 border-t border-border/60 pt-3">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-xs font-medium">Temperature history</span>
      <div role="group" aria-label="Temperature history range" className="flex gap-0.5">
        {intervals.map(interval => <button key={interval.duration} type="button" aria-pressed={range === interval.duration}
          onClick={() => setRange(interval.duration)}
          className="min-h-7 rounded px-2 text-xs text-muted-foreground hover:text-foreground focus-visible:outline-2 aria-pressed:bg-foreground/10 aria-pressed:text-foreground">
          {interval.title}
        </button>)}
      </div>
    </div>
    {!temperatures.length && <p className="text-xs text-muted-foreground">No readings in this time range.</p>}
    <div className={temperatures.length ? 'grid grid-cols-[2.4rem_1fr] gap-x-1' : 'hidden'}>
      <div className="flex h-[4.5rem] flex-col justify-between text-[10px] leading-none text-muted-foreground" aria-hidden="true">
        <span>{high} °C</span><span>{low} °C</span>
      </div>
      <div className="relative h-[4.5rem]">
        <canvas ref={canvas} className="absolute inset-0 h-full w-full text-foreground" role="img"
          aria-label={`Kettle temperature over the last ${minutes} minutes, between ${Math.round(min)} and ${Math.round(max)} degrees Celsius`} />
      </div>
      <div className="col-start-2 flex justify-between text-[10px] text-muted-foreground" aria-hidden="true">
        <span>{leftTime}</span><span>Now</span>
      </div>
    </div>
  </div>
}
