import { Channel, invoke } from '@tauri-apps/api/core'

export type RefreshMode = 'default' | 'api' | 'skip-api'
export type ImportMode = 'file' | 'cpa' | 'purge'

export type CliCommandResult = {
  ok: boolean
  stdout: string
  stderr: string
  exitCode: number | null
  commandDisplay: string
}

export type CliStatusOverview = {
  autoSwitchEnabled: boolean
  autoSwitchLabel: string
  serviceStatus: string
  threshold5hPercent: number | null
  thresholdWeeklyPercent: number | null
  usageMode: string
  accountMode: string
  rawStatus: string
}

export type CliAccountOverview = {
  index: string
  label: string
  email: string | null
  selector: string
  plan: string
  usage5h: string
  usageWeekly: string
  lastActivity: string
  isActive: boolean
}

export type CliOverview = {
  version: string
  cliPath: string
  status: CliStatusOverview
  accounts: CliAccountOverview[]
  supportedCommands: string[]
  rawHelp: string
}

export type ImportRequest = {
  mode: ImportMode
  path?: string
  alias?: string
}

export type CliOptions = {
  cliPath?: string
}

function normalizedCliPath(options?: CliOptions) {
  const cliPath = options?.cliPath?.trim()
  return cliPath || null
}

export async function getCliOverview(
  refreshMode: RefreshMode = 'default',
  options?: CliOptions,
) {
  return invoke<CliOverview>('codex_get_cli_overview', {
    refreshMode: refreshMode === 'default' ? null : refreshMode,
    cliPath: normalizedCliPath(options),
  })
}

export async function switchAccount(
  selector: string,
  options?: CliOptions,
) {
  return invoke<CliCommandResult>('codex_switch_account', {
    accountId: selector,
    cliPath: normalizedCliPath(options),
  })
}

export async function switchAccountAndRelaunch(
  selector: string,
  options?: CliOptions,
) {
  return invoke<CliCommandResult>('codex_switch_account_and_relaunch', {
    accountId: selector,
    cliPath: normalizedCliPath(options),
  })
}

export async function stopCodexGui() {
  return invoke<void>('codex_stop_gui')
}

export async function startCodexGui() {
  return invoke<void>('codex_start_gui')
}

export async function restartCodexGui() {
  await stopCodexGui()
  await startCodexGui()
}

export async function removeAccounts(
  selectors: string[],
  options?: CliOptions,
) {
  return invoke<CliCommandResult>('codex_remove_accounts', {
    accountIds: selectors,
    cliPath: normalizedCliPath(options),
  })
}

export async function startLogin(deviceAuth: boolean, onLine: (line: string) => void, options?: CliOptions) {
  const progress = new Channel<string>()
  progress.onmessage = onLine
  return invoke<void>('codex_start_login', {
    progress,
    deviceAuth,
    cliPath: normalizedCliPath(options),
  })
}

export async function exportAccounts(options?: CliOptions) {
  return invoke<CliCommandResult>('codex_export_accounts', { cliPath: normalizedCliPath(options) })
}

export async function runImport(request: ImportRequest, options?: CliOptions) {
  return invoke<CliCommandResult>('codex_run_import', {
    request,
    cliPath: normalizedCliPath(options),
  })
}

export async function setAutoSwitch(enabled: boolean, options?: CliOptions) {
  return invoke<CliCommandResult>('codex_set_auto_switch', {
    enabled,
    cliPath: normalizedCliPath(options),
  })
}

export async function setAutoSwitchThresholds(
  threshold5hPercent?: number,
  thresholdWeeklyPercent?: number,
  options?: CliOptions,
) {
  return invoke<CliCommandResult>('codex_set_auto_switch_thresholds', {
    threshold5hPercent: threshold5hPercent ?? null,
    thresholdWeeklyPercent: thresholdWeeklyPercent ?? null,
    cliPath: normalizedCliPath(options),
  })
}

export async function setApiMode(enabled: boolean, options?: CliOptions) {
  return invoke<CliCommandResult>('codex_set_api_mode', {
    enabled,
    cliPath: normalizedCliPath(options),
  })
}

export async function cleanAccounts(options?: CliOptions) {
  return invoke<CliCommandResult>('codex_clean_accounts', {
    cliPath: normalizedCliPath(options),
  })
}

export async function getCommandHelp(command?: string, options?: CliOptions) {
  return invoke<CliCommandResult>('codex_get_command_help', {
    command: command?.trim() ? command.trim() : null,
    cliPath: normalizedCliPath(options),
  })
}

export async function runRawCommand(command: string, options?: CliOptions) {
  return invoke<CliCommandResult>('codex_run_raw_command', {
    command,
    cliPath: normalizedCliPath(options),
  })
}

export type T3Setup = {
  config: string
  root: string
  accounts: { name: string; folder: string; added: boolean }[]
  removed: string[]
}

export function getT3Setup() {
  return invoke<T3Setup | null>('codex_t3_setup')
}

export function exportT3(options: CliOptions) {
  return invoke<T3Setup>('codex_t3_export', { cliPath: normalizedCliPath(options) })
}

export function openT3(folder: boolean) {
  return invoke<void>('codex_t3_open', { folder })
}
