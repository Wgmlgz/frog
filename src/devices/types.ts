export type Device = {
  id: string
  name: string
  type: 'tv' | 'bedside_lamp' | 'color_bulb' | 'gate' | 'polaris_kettle' | 'computer' | 'pixel'
  address: string
  quick_temperatures?: [number, number, number]
}

export function isLamp(device: Device) {
  return device.type === 'bedside_lamp' || device.type === 'color_bulb'
}
