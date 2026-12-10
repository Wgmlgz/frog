import { useIsMutating, useQuery } from '@tanstack/react-query'
import { kettleCommandKey, kettleQuery } from './polaris-kettle'

export default function PolarisKettleMonitor({ deviceId, selected }: {
  deviceId: string; selected: boolean
}) {
  const commanding = useIsMutating({ mutationKey: kettleCommandKey(deviceId) }) > 0
  useQuery({
    ...kettleQuery(deviceId),
    refetchInterval: ({ state }) => {
      if (commanding) return false
      if (state.status === 'error') return selected ? 5000 : 15000
      return selected || state.data?.phase === 'heating' ? 2500 : 8000
    },
  })
  return null
}
