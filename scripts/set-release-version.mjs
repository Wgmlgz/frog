import { readFileSync, writeFileSync } from 'node:fs'

const version = process.env.RELEASE_VERSION
if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.0$/.test(version ?? '')) {
  throw new Error('RELEASE_VERSION must be MAJOR.MINOR.0')
}

const path = new URL('../src-tauri/tauri.conf.json', import.meta.url)
const config = JSON.parse(readFileSync(path, 'utf8'))
config.version = version
writeFileSync(path, JSON.stringify(config, null, 2) + '\n')
