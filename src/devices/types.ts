export type Device = {
  id: string
  name: string
  type: 'tv' | 'bedside_lamp' | 'color_bulb' | 'gate' | 'polaris_kettle' | 'bosch_dishwasher' | 'frog' | 'pixel' | 'robot_vacuum' | 'openwrt' | 'qingping'
  address: string
  can_wake?: boolean
  quick_programs?: [number, number]
  quick_temperatures?: [number, number]
}

export function isLamp(device: Device) {
  return device.type === 'bedside_lamp' || device.type === 'color_bulb'
}
