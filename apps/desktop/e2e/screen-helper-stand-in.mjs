// A stand-in screen helper for a sandbox host, so phones (apps/maestro/remote-screen.yaml) can open the remote screen
// live and in control without Codync Screen: it reports one display with capture and input allowed, answers each
// viewer's WebRTC offer with werift and sends an ffmpeg test pattern (H.264) as the picture. Input is ignored.
// Needs ffmpeg on PATH. Ctrl-C disconnects it; the host then shows the screen as unavailable again.
//   cd apps/desktop && node e2e/screen-helper-stand-in.mjs ~/.codync-dev-<sandbox name>/screen.sock
// Protocol: host/crates/screen-protocol.
import { spawn } from 'node:child_process'
import { createSocket } from 'node:dgram'
import { createConnection } from 'node:net'
import { createInterface } from 'node:readline'
import { MediaStreamTrack, RTCPeerConnection, RTCRtpCodecParameters } from 'werift'

const [socketPath, width = '1512', height = '982'] = process.argv.slice(2)
if (!socketPath) throw new Error('usage: screen-helper-stand-in.mjs <screen.sock> [width height]')

// ffmpeg → RTP on a local port → the track every viewer gets.
const track = new MediaStreamTrack({ kind: 'video' })
const rtp = createSocket('udp4')
rtp.on('message', (packet) => track.writeRtp(packet))
rtp.bind(0, '127.0.0.1', () => {
  const ffmpeg = spawn('ffmpeg', ['-loglevel', 'error', '-re', '-f', 'lavfi', '-i', `testsrc=size=${width}x${height}:rate=15`,
    '-c:v', 'libx264', '-profile:v', 'baseline', '-tune', 'zerolatency', '-pix_fmt', 'yuv420p', '-g', '15',
    '-bsf:v', 'h264_mp4toannexb', '-payload_type', '96', '-f', 'rtp', `rtp://127.0.0.1:${rtp.address().port}?pkt_size=1200`],
  { stdio: ['ignore', 'ignore', 'inherit'] })
  process.on('exit', () => ffmpeg.kill())
})

const socket = createConnection(socketPath)
const send = (message) => socket.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`)
const sessions = new Map()

function close(session) {
  sessions.get(session)?.close()
  sessions.delete(session)
}

/** Answers a viewer's offer with complete SDP (no trickle: the status doesn't claim it). */
async function answer({ session, sdp }) {
  close(session)
  const peer = new RTCPeerConnection({
    codecs: { video: [new RTCRtpCodecParameters({ mimeType: 'video/H264', clockRate: 90000,
      rtcpFeedback: [{ type: 'nack' }, { type: 'nack', parameter: 'pli' }],
      parameters: 'profile-level-id=42e01f;packetization-mode=1;level-asymmetry-allowed=1' })] },
  })
  sessions.set(session, peer)
  peer.connectionStateChange.subscribe((state) => {
    if (state === 'connected') send({ method: 'session', params: { session, state: 'connected' } })
    if (state === 'closed' || state === 'failed') send({ method: 'session', params: { session, state: 'closed' } })
  })
  await peer.setRemoteDescription({ type: 'offer', sdp })
  for (const transceiver of peer.getTransceivers()) {
    if (transceiver.kind !== 'video') continue
    transceiver.setDirection('sendonly')
    transceiver.sender.replaceTrack(track)
  }
  await peer.setLocalDescription(await peer.createAnswer())
  if (peer.iceGatheringState !== 'complete') {
    await new Promise((resolve) => peer.iceGatheringStateChange.subscribe((state) => state === 'complete' && resolve()))
  }
  return { sdp: peer.localDescription.sdp }
}

async function handle(method, params) {
  switch (method) {
    case 'answer': return answer(params)
    case 'close': close(params.session); return {}
    case 'closeAll': for (const session of [...sessions.keys()]) close(session); return {}
    default: throw new Error(`the stand-in helper has no ${method}`)
  }
}

socket.on('connect', () => {
  send({ method: 'status', params: {
    platform: 'macos', capture: true, input: true,
    displays: [{ id: 1, name: 'Stand-in', width: Number(width), height: Number(height), main: true }],
  } })
  console.log('ready')
})
createInterface({ input: socket }).on('line', async (line) => {
  const { id, method, params } = JSON.parse(line)
  if (id === undefined) return
  try {
    send({ id, result: await handle(method, params) })
  } catch (error) {
    send({ id, error: { code: -32000, message: String(error) } })
  }
})
socket.on('close', () => process.exit(0))
socket.on('error', (error) => {
  console.error(error.message)
  process.exit(1)
})
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => socket.end())
