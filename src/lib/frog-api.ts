import { invoke as nativeInvoke } from '@tauri-apps/api/core'

const nativeCommands = new Set(['copy_api_token', 'export_config_to_clipboard', 'import_config_from_clipboard', 'get_openwrt_settings', 'save_openwrt', 'openwrt_state', 'qingping_status', 'qingping_settings', 'save_qingping'])
const hostCommands = new Set([
  'discover_devices', 'probe_device', 'finish_manual_lamp', 'finish_cloud_lamp', 'add_polaris_kettle',
  'add_pixel', 'save_bosch_dishwasher', 'begin_xiaomi_setup', 'submit_xiaomi_captcha', 'submit_xiaomi_email', 'use_xiaomi_account',
  'list_xiaomi_accounts', 'remove_xiaomi_account', 'check_xiaomi_account', 'pair_new_tv',
  'finish_new_tv', 'cancel_device_setup', 'save_robot_vacuum',
])

let setupExecutor: string | null = null

export function setSetupExecutor(executor: string | null) {
  setupExecutor = executor
}

export function invoke<T>(operation: string, args: Record<string, unknown> = {}): Promise<T> {
  if (nativeCommands.has(operation)) return nativeInvoke<T>(operation, args)
  if (operation === 'intelpark') {
    const request = args.request as { type: string; deviceId?: string; dial?: boolean; text?: string }
    if (request.type === 'copy_pass') return nativeInvoke<T>('copy_text', { text: request.text })
    if (request.type === 'gate_phone') {
      return invoke<string>('gate_number', { deviceId: request.deviceId, dial: request.dial })
        .then(text => nativeInvoke<T>(request.dial ? 'dial_phone' : 'copy_text', { text }))
    }
    return nativeInvoke<T>('frog_operation', { call: { operation, args } })
  }
  const executor = hostCommands.has(operation) ? setupExecutor : null
  return nativeInvoke<T>('frog_operation', { call: { operation, args, executor } })
}
