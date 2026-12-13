import { Button } from '@/components/ui/button'
import { convertFileSrc } from '@tauri-apps/api/core'
import type Hls from 'hls.js'
import { RefreshCw } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

type Images = { shown?: string; next?: string; failed?: boolean }

const SNAPSHOT_INTERVAL = 3_000
// Give the proxy time to return its 25-second upstream timeout.
const SNAPSHOT_DEADLINE = 27_000

export function GatePreviewRefresh({ refreshing, onRefresh }: { refreshing: boolean; onRefresh: () => void }) {
  return <Button variant="outline" size="icon" className="pointer-events-auto bg-background/95" disabled={refreshing}
    aria-label="Refresh gate preview" title="Refresh gate preview" onClick={onRefresh}>
    <RefreshCw className={refreshing ? 'motion-safe:animate-spin' : undefined} />
  </Button>
}
export function GateSnapshot({ ticket, name, refreshAt, cover = false }: {
  ticket: string; name: string; refreshAt: number; cover?: boolean
}) {
  const [images, setImages] = useState<Images>({})
  useEffect(() => {
    const url = `${convertFileSrc(ticket, 'gate-media')}?t=`
    const update = () => {
      if (document.hidden) return
      const source = `${url}${Date.now()}`
      setImages(current => current.next?.startsWith(url) ? current : { ...current, next: source })
    }
    const timer = window.setInterval(update, SNAPSHOT_INTERVAL)
    // Schedule immediately while leaving the effect free of synchronous state updates.
    const first = window.setTimeout(update, 0)
    document.addEventListener('visibilitychange', update)
    return () => {
      window.clearTimeout(first)
      window.clearInterval(timer)
      document.removeEventListener('visibilitychange', update)
    }
  }, [ticket, refreshAt])

  useEffect(() => {
    const source = images.next
    if (!source) return
    const timeout = window.setTimeout(() => {
      setImages(current => current.next === source ? { shown: current.shown, failed: true } : current)
    }, SNAPSHOT_DEADLINE)
    return () => window.clearTimeout(timeout)
  }, [images.next])

  return <>
    {[images.shown, images.next].map(source => source && <img key={source} src={source}
      alt={source === images.shown ? `View of ${name}` : ''}
      className={`absolute inset-0 size-full ${cover ? 'object-cover' : 'object-contain'} ${source === images.shown ? '' : 'pointer-events-none opacity-0'}`}
      onLoad={() => setImages(current => current.next === source ? { shown: source } : current)}
      onError={() => setImages(current => current.next === source ? { shown: current.shown, failed: true } : current)} />)}
    {!images.shown && <div role="status" className="absolute inset-0 grid place-items-center text-sm text-muted-foreground">
      {images.failed ? 'Snapshot unavailable' : 'Loading snapshot…'}
    </div>}
    {images.shown && images.failed && <div role="status" className="absolute bottom-2 left-2 rounded bg-black/75 px-2 py-1 text-xs text-white">Showing the last snapshot</div>}
  </>
}

export function GateVideo({ ticket, name, onError }: { ticket: string; name: string; onError: () => void }) {
  const videoRef = useRef<HTMLVideoElement>(null)
  const [ready, setReady] = useState(false)
  useEffect(() => {
    const video = videoRef.current
    if (!video) return
    const url = convertFileSrc(ticket, 'gate-media')
    let active = true
    let player: Hls | undefined
    const failed = () => { if (active) onError() }
    const playing = () => { if (active) setReady(true) }
    const start = () => { void video.play().catch(() => {}) }
    video.addEventListener('error', failed)
    video.addEventListener('canplay', playing)
    video.addEventListener('loadedmetadata', start)
    void import('hls.js').then(({ default: Player }) => {
      if (!active) return
      if (Player.isSupported()) {
        player = new Player({ lowLatencyMode: false })
        player.on(Player.Events.ERROR, (_event, data) => { if (data.fatal) failed() })
        player.loadSource(url)
        player.attachMedia(video)
      } else if (video.canPlayType('application/vnd.apple.mpegurl')) {
        video.src = url
      } else {
        failed()
      }
    }).catch(failed)
    return () => {
      active = false
      player?.destroy()
      video.removeEventListener('error', failed)
      video.removeEventListener('canplay', playing)
      video.removeEventListener('loadedmetadata', start)
      video.pause()
      video.removeAttribute('src')
      video.load()
    }
  }, [ticket, onError])

  return <>
    <video ref={videoRef} className="absolute inset-0 size-full object-contain" controls playsInline muted aria-label={`Live view of ${name}`} />
    {!ready && <div role="status" className="pointer-events-none absolute inset-0 grid place-items-center text-sm">Connecting to live feed…</div>}
  </>
}
