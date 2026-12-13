import { skipToken, useQuery } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import type { Device } from '../types'

export type Gate = {
  gateId: number
  name: string
  property: string
  deviceId?: string
  phone?: string
  canDial?: boolean
  snapshot?: string
  stream?: string
}

export type Account = { phone: string | null }
export type Property = {
  id: number | string
  name: string
  balance?: number | string
  addPassNote?: string
  carNumberPassAllowed?: number | string
}
export type PassDetails = { objectId: number; amount: number; from: string; to: string; phone: string; carNumber: string }
export type Pass = {
  id: number | string
  code?: string
  objectName?: string
  from?: string
  to?: string
  phone?: string
  carNumber?: string
  note?: string
  smsTemplate?: string
}
export type Notice = {
  notificationId: number | string
  title?: string
  objectName?: string
  created?: string
  notification?: string
  viewed?: boolean | number | string
}

type Requests = {
  account: [undefined, Account]
  request_code: [{ phone: string }, string | null]
  login: [{ phone: string; code: string }, null]
  logout: [undefined, null]
  check_account: [undefined, boolean]
  gates: [undefined, Gate[]]
  add_gates: [{ gateIds: number[] }, Device[]]
  gate: [{ deviceId: string }, Gate]
  open_gate: [{ deviceId: string }, null]
  openable_gates: [undefined, string[]]
  open_gates: [{ deviceIds: string[] }, { accepted: number; total: number }]
  gate_phone: [{ deviceId: string; dial: boolean }, null]
  properties: [undefined, Property[]]
  passes: [undefined, Pass[]]
  create_pass: [{ details: PassDetails }, null]
  delete_pass: [{ id: number }, null]
  notifications: [undefined, Notice[]]
  update_notification: [{ id: string; read: boolean }, null]
  register_push: [{ token: string }, null]
  copy_pass: [{ text: string }, null]
}

export function intelpark<T extends keyof Requests>(
  type: T,
  ...[params]: Requests[T][0] extends undefined ? [] : [Requests[T][0]]
) {
  return invoke<Requests[T][1]>('intelpark', { request: { type, ...params } })
}

export const accountKey = ['intelpark', 'account']
export const gatesKey = ['intelpark', 'gates']
export const message = (error: unknown) => error instanceof Error ? error.message : String(error)

export function useGate(deviceId?: string) {
  return useQuery({
    queryKey: ['intelpark', 'gate', deviceId],
    queryFn: deviceId ? () => intelpark('gate', { deviceId }) : skipToken,
    // The Rust client can still reach Intelpark after a WebView offline event.
    networkMode: 'always',
    refetchInterval: 13 * 60 * 1000,
    staleTime: 60 * 1000,
    retry: (count, error) => count < 1 && message(error) === 'Intelpark connection failed',
  })
}
