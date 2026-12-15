import * as Slider from '@radix-ui/react-slider'

const scales = {
  brightness: {
    label: 'Brightness', unit: '%', min: 1, max: 100, step: 1,
    gradient: 'linear-gradient(90deg, #343b47, #858b94, #fff8e8)',
  },
  temperature: {
    label: 'Color temperature', unit: ' K', min: 1700, max: 6500, step: 100,
    gradient: 'linear-gradient(90deg, #ff9b43, #fff1da, #a8d1ff)',
  },
}

export default function LampSlider({ tone, scope, value, disabled, saving, onChange, onCommit }: {
  tone: keyof typeof scales
  scope: string
  value: number
  disabled: boolean
  saving: boolean
  onChange: (value: number) => void
  onCommit: (value: number) => void
}) {
  const { label, unit, min, max, step, gradient } = scales[tone]
  const valueText = `${value}${unit}`
  const labelColor = tone === 'brightness' ? 'text-white' : ''
  return <Slider.Root
    className="relative flex h-11 min-w-0 cursor-ew-resize touch-none items-center rounded-full bg-secondary select-none data-[unavailable]:cursor-default"
    data-unavailable={disabled ? '' : undefined}
    min={min} max={max} step={step} value={[value]} disabled={disabled || saving}
    onValueChange={([next]) => onChange(next)} onValueCommit={([next]) => onCommit(next)}
  >
    <Slider.Track className="h-full w-full rounded-full" style={{ backgroundImage: gradient }} />
    <Slider.Thumb aria-label={`${scope} ${label.toLowerCase()}`} aria-valuetext={valueText}
      className="relative block size-11 rounded-full outline-none before:pointer-events-none before:absolute before:inset-1 before:rounded-full before:bg-secondary before:shadow-xs focus-visible:ring-2 focus-visible:ring-ring dark:before:bg-white" />
    <span aria-hidden="true" className="pointer-events-none absolute inset-x-[min(3rem,12%)] inset-y-0 flex items-center justify-between gap-2 text-sm font-medium text-zinc-950">
      <span className={`truncate ${labelColor}`}>{label}</span>
      <span className="shrink-0 font-mono tabular-nums">{valueText}</span>
    </span>
  </Slider.Root>
}
