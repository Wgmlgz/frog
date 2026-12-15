export type LampState = {
  power: boolean
  brightness: number
  temperature: number | null
  rgb: number | null
  color_mode: number | null
}

const rgbMode = 1
const temperatureMode = 2

export function activeLampRgb(state: LampState | undefined) {
  return state?.color_mode === temperatureMode ? null : state?.rgb ?? null
}

export type LampCommand =
  | { name: 'set_lamp_power'; args: { on: boolean } }
  | { name: 'set_lamp_brightness'; args: { brightness: number } }
  | { name: 'set_lamp_temperature'; args: { temperature: number } }
  | { name: 'set_lamp_rgb'; args: { rgb: number } }

export function confirmedLampState(state: LampState, command: LampCommand): LampState {
  // The lamp can acknowledge a slider command while it is still transitioning.
  switch (command.name) {
    case 'set_lamp_brightness': return { ...state, brightness: command.args.brightness }
    case 'set_lamp_temperature': return { ...state, temperature: command.args.temperature, color_mode: temperatureMode }
    case 'set_lamp_rgb': return { ...state, rgb: command.args.rgb, color_mode: rgbMode }
    default: return state
  }
}
