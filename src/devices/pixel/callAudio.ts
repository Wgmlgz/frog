import captureModule from './pcm-capture.js?url'

const sampleRate = 16_000

export async function openPixelAudio(microphone: boolean) {
  const context = new AudioContext({ sampleRate })
  let stream: MediaStream | undefined
  let capture: AudioWorkletNode | undefined
  let cursor = 0
  const queue: Uint8Array[] = []
  try {
    await context.resume()
    if (microphone) {
      if (!navigator.mediaDevices?.getUserMedia) throw new Error('Microphone access is unavailable in this Frog build')
      stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } })
      await context.audioWorklet.addModule(captureModule)
      capture = new AudioWorkletNode(context, 'pixel-pcm-capture')
      capture.port.onmessage = ({ data }: MessageEvent<ArrayBuffer>) => {
        if (queue.length >= 10) queue.shift()
        queue.push(new Uint8Array(data))
      }
      context.createMediaStreamSource(stream).connect(capture)
      const sink = context.createGain()
      sink.gain.value = 0
      capture.connect(sink).connect(context.destination)
    }
  } catch (error) {
    stream?.getTracks().forEach(track => track.stop())
    await context.close()
    throw error
  }

  return {
    takeUplink() {
      const blocks = queue.splice(0)
      let chars = ''
      for (const block of blocks) {
        for (const byte of block) chars += String.fromCharCode(byte)
      }
      return btoa(chars)
    },
    play(downlink: string) {
      if (!downlink) return
      const bytes = Uint8Array.from(atob(downlink), char => char.charCodeAt(0))
      if (bytes.length < 2) return
      const size = Math.floor(bytes.length / 2)
      const pcm = new DataView(bytes.buffer)
      const audio = context.createBuffer(1, size, sampleRate)
      const samples = audio.getChannelData(0)
      for (let index = 0; index < size; index++) samples[index] = pcm.getInt16(index * 2, true) / 32768
      const output = context.createBufferSource()
      output.buffer = audio
      output.connect(context.destination)
      const now = context.currentTime
      cursor = Math.max(cursor, now + 0.045)
      output.start(cursor)
      cursor += audio.duration
    },
    async close() {
      capture?.disconnect()
      stream?.getTracks().forEach(track => track.stop())
      if (context.state !== 'closed') await context.close()
    },
  }
}
