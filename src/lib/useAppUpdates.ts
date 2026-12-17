import { useMutation, useQuery } from '@tanstack/react-query'
import { getVersion } from '@tauri-apps/api/app'
import { isTauri } from '@tauri-apps/api/core'
import { invoke } from '@/lib/frog-api'
import { useEffect, useRef, useState } from 'react'
import { toast } from 'sonner'

type UpdateCheck = { status: 'up_to_date' | 'unsupported' } | { status: 'available'; version: string }
type DownloadStatus = 'downloaded' | 'installer_opened' | 'permission_required'

const preferenceKey = 'frog.auto-check-updates'
const checkInterval = 6 * 60 * 60 * 1000

export function useAppUpdates() {
  const native = isTauri()
  const [automatic, setAutomatic] = useState(() => localStorage.getItem(preferenceKey) !== 'false')
  const notifiedVersion = useRef<string | null>(null)
  const manualCheck = useRef(false)
  const installed = useQuery({ queryKey: ['frog-version'], queryFn: getVersion, enabled: native, staleTime: Infinity })
  const check = useQuery({
    queryKey: ['frog-update'],
    queryFn: () => {
      const force = manualCheck.current
      manualCheck.current = false
      return invoke<UpdateCheck>('check_app_update', { force })
    },
    enabled: native && automatic,
    staleTime: checkInterval,
    refetchInterval: checkInterval,
    refetchOnWindowFocus: false,
  })
  const available = check.data?.status === 'available' ? check.data.version : null
  useEffect(() => {
    if (!automatic || !available || notifiedVersion.current === available) return
    notifiedVersion.current = available
    toast.info(`Frog ${available} is available`, { description: 'Download the update in Settings.' })
  }, [automatic, available])

  const download = useMutation({
    mutationFn: (version: string) => invoke<DownloadStatus>('download_app_update', { version }),
    onSuccess: status => {
      if (status === 'downloaded') toast.success('Installer saved to Downloads / Frog Updates')
      if (status === 'permission_required') toast.info('Allow installs from Frog, then return to continue.')
    },
  })
  return {
    native, automatic, installed, check, available, download,
    checkNow: () => {
      manualCheck.current = true
      return check.refetch({ cancelRefetch: false })
    },
    changeAutomatic: (enabled: boolean) => {
      localStorage.setItem(preferenceKey, String(enabled))
      setAutomatic(enabled)
    },
  }
}
