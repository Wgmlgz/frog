import { invoke } from '@tauri-apps/api/core'

export type XiaomiAccount = { user_id: string; username: string; region: string }
export type CloudDevice = { did: string; name: string; model: string; local_ip: string; has_token: boolean }
export type XiaomiLoginStep =
  | { status: 'captcha'; image: string; wrong: boolean }
  | { status: 'email_code' }
  | { status: 'ready'; devices: CloudDevice[] }

export const xiaomiAccountsKey = ['xiaomi-accounts'] as const
export const listXiaomiAccounts = () => invoke<XiaomiAccount[]>('list_xiaomi_accounts')

export const xiaomiRegions = {
  all: 'All regions', ru: 'Russia', de: 'Europe', cn: 'China', us: 'United States',
  sg: 'Singapore', in: 'India', i2: 'India 2', tw: 'Taiwan',
}
