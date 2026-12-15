import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Power } from 'lucide-react'
import type { ReactNode } from 'react'
import LampSlider from './LampSlider'
import type { LampCommand } from './lampState'

const rgbHex = (rgb: number) => `#${rgb.toString(16).padStart(6, '0')}`

function temperatureColor(temperature: number) {
  const kelvin = Math.min(6500, Math.max(1700, temperature))
  const warm = kelvin <= 4200
  const mix = warm ? (4200 - kelvin) / 2500 : (kelvin - 4200) / 2300
  return `color-mix(in srgb, ${warm ? '#ff9b43' : '#a8d1ff'} ${mix * 100}%, #fff1da)`
}

export default function LampControlsCard({
  title, status, group = false, power, powerDisabled, disabled, saving, brightness, temperature,
  rgb, light, showColor, onBrightnessChange, onTemperatureChange, onCommand, children,
}: {
  title: string
  status: string
  group?: boolean
  power: boolean
  powerDisabled: boolean
  disabled: boolean
  saving: boolean
  brightness: number
  temperature: number
  rgb: number | null
  light: { rgb: number | null; brightness: number; temperature: number } | null
  showColor: boolean
  onBrightnessChange: (value: number) => void
  onTemperatureChange: (value: number) => void
  onCommand: (command: LampCommand) => void
  children?: ReactNode
}) {
  const scope = group ? 'All lamps' : 'Lamp'
  const color = rgbHex(rgb ?? 0xffffff)
  let backgroundImage: string | undefined
  if (light) {
    const lightColor = light.rgb === null ? temperatureColor(light.temperature) : rgbHex(light.rgb)
    const strength = 4 + Math.min(100, Math.max(0, light.brightness)) * 0.28
    backgroundImage = `linear-gradient(112deg, color-mix(in srgb, ${lightColor} ${strength}%, transparent), color-mix(in srgb, ${lightColor} ${strength / 4}%, transparent) 67%, transparent)`
  }

  return <Card asChild className="gap-3 p-4 desktop:gap-4 desktop:p-5">
    <section aria-label={title} style={{ backgroundImage }}>
      {children}
      <div className="flex items-center gap-2 desktop:gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="mb-1 text-base font-semibold desktop:text-lg">{title}</h2>
          <p className="text-xs text-muted-foreground">{status}</p>
        </div>
        {showColor && <Input
          className="h-10 w-12 shrink-0 cursor-pointer overflow-hidden p-0 [&::-moz-color-swatch]:border-0 [&::-webkit-color-swatch]:border-0 [&::-webkit-color-swatch-wrapper]:p-0"
          aria-label={`${scope} color`} title={`${scope} color`} type="color" value={color} disabled={disabled || saving}
          onChange={event => onCommand({ name: 'set_lamp_rgb', args: { rgb: Number.parseInt(event.target.value.slice(1), 16) } })}
        />}
        <Button variant={power ? 'default' : 'outline'} size="icon-lg"
          aria-pressed={power} aria-label={`Turn ${group ? 'all lamps' : 'lamp'} ${power ? 'off' : 'on'}`}
          disabled={powerDisabled || saving} onClick={() => onCommand({ name: 'set_lamp_power', args: { on: !power } })}>
          <Power size={19} />
        </Button>
      </div>
      <div className="grid gap-3">
        <LampSlider scope={scope} tone="brightness"
          value={brightness} disabled={disabled} saving={saving} onChange={onBrightnessChange}
          onCommit={value => onCommand({ name: 'set_lamp_brightness', args: { brightness: value } })} />
        <LampSlider scope={scope} tone="temperature"
          value={temperature} disabled={disabled} saving={saving} onChange={onTemperatureChange}
          onCommit={value => onCommand({ name: 'set_lamp_temperature', args: { temperature: value } })} />
      </div>
    </section>
  </Card>
}
