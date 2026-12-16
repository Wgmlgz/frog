package dev.abin.phonebridge;

import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.net.LocalServerSocket;
import android.net.LocalSocket;

import java.io.IOException;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;

/**
 * Serves call audio to the Mac over an abstract local socket, reached through
 * {@code adb forward} (USB, Wi-Fi, the phone's hotspot or a VPN alike).
 *
 * The Mac may connect before a call is live, for instance while the phone is
 * still ringing. A watcher follows the phone's audio mode and opens the
 * call's audio only while a call is in progress, telling the Mac with CALL
 * frames, so audio is ready the moment the call connects.
 */
final class AudioServer {
    /** The Mac connects right after READY; give up if it never does. */
    private static final long ACCEPT_TIMEOUT_MS = 20_000;
    private static final long MODE_POLL_MS = 100;
    /** AudioManager.MODE_CALL_SCREENING (API 30). */
    private static final int MODE_CALL_SCREENING = 4;

    private static volatile boolean accepted;

    private AudioServer() {
    }

    static void serve(String socketName, int prebufferMs) throws Exception {
        try (LocalServerSocket server = new LocalServerSocket(socketName);
                LocalSocket client = acceptClient(server)) {
            handleClient(client, prebufferMs);
        }
    }

    private static LocalSocket acceptClient(LocalServerSocket server) throws IOException {
        exitUnlessConnectedWithin(ACCEPT_TIMEOUT_MS);
        System.out.println("READY " + Protocol.VERSION);
        System.out.flush();
        LocalSocket client = server.accept();
        accepted = true;
        return client;
    }

    private static void handleClient(LocalSocket client, int prebufferMs) throws Exception {
        Protocol.Channel channel = new Protocol.Channel(client.getInputStream(), client.getOutputStream());
        channel.sendText(Protocol.HELLO, "PhoneBridge " + Protocol.VERSION + " "
                + Protocol.SAMPLE_RATE + " " + Protocol.FRAME_MS);
        CallControl control = new CallControl();
        CallWatcher watcher = new CallWatcher(channel, prebufferMs, control);
        try {
            if (control.state() == android.telephony.TelephonyManager.CALL_STATE_OFFHOOK) {
                throw new IllegalStateException("Finish the existing call before starting this bridge");
            }
            control.silenceHandset();
            channel.sendText(Protocol.STATUS, "quiet=ready");
            watcher.start();
            receiveFromMac(channel, watcher);
        } catch (Exception error) {
            sendQuietly(channel, Protocol.ERROR, describe(error));
        } finally {
            try {
                client.close();
            } finally {
                watcher.stop();
                control.finishSession();
            }
        }
    }

    /** Hands the Mac's microphone to the live call, until the Mac disconnects or quits. */
    private static void receiveFromMac(Protocol.Channel channel, CallWatcher watcher) throws IOException {
        while (true) {
            Protocol.Frame frame = channel.receive();
            if (frame == null || frame.type == Protocol.QUIT) {
                return;
            }
            if (frame.type == Protocol.UPLINK) {
                watcher.uplink(frame.payload);
            } else if (frame.type == Protocol.ANSWER) {
                watcher.armAnswer();
            } else if (frame.type == Protocol.HANGUP) {
                watcher.hangUp();
            }
        }
    }

    private static void exitUnlessConnectedWithin(long timeoutMs) {
        Thread watchdog = new Thread(() -> {
            try {
                Thread.sleep(timeoutMs);
            } catch (InterruptedException ignored) {
                return;
            }
            if (!accepted) {
                System.out.println("ERROR the Mac didn't connect within " + timeoutMs / 1000 + " s");
                System.exit(2);
            }
        }, "accept-watchdog");
        watchdog.setDaemon(true);
        watchdog.start();
    }

    static String describe(Throwable error) {
        Throwable cause = error instanceof InvocationTargetException && error.getCause() != null
                ? error.getCause() : error;
        String message = cause.getMessage();
        return message == null ? cause.getClass().getSimpleName() : message;
    }

    /** Opens the call's audio when a call starts and closes it when it ends. */
    private static final class CallWatcher implements Runnable {
        private final Protocol.Channel channel;
        private final int prebufferMs;
        private final CallControl control;
        private volatile boolean answerArmed;
        private volatile boolean running = true;
        private volatile LiveCall live;
        private Thread thread;

        CallWatcher(Protocol.Channel channel, int prebufferMs, CallControl control) {
            this.channel = channel;
            this.prebufferMs = prebufferMs;
            this.control = control;
        }

        void start() {
            thread = new Thread(this, "call-watcher");
            thread.start();
        }

        void uplink(byte[] pcm) {
            LiveCall current = live;
            if (current != null) {
                current.uplink(pcm);
            }
        }

        void armAnswer() {
            answerArmed = true;
        }

        void hangUp() throws IOException {
            answerArmed = false;
            control.hangUp();
        }

        @Override
        public void run() {
            try {
                // AudioManager.getMode() can map screening to the ordinary call mode for legacy contexts.
                Method getService = AudioManager.class.getDeclaredMethod("getService");
                getService.setAccessible(true);
                Object service = getService.invoke(null);
                Method getMode =
                        Class.forName("android.media.IAudioService").getMethod("getMode");
                while (running) {
                    int mode = (Integer) getMode.invoke(service);
                    if (answerArmed && mode == MODE_CALL_SCREENING) {
                        control.adoptScreenedCall();
                        answerArmed = false;
                        channel.sendText(Protocol.STATUS, "answered_in_screening_mode");
                    }
                    boolean inCall = control.ownsCall() && mode == MODE_CALL_SCREENING;
                    if (inCall && !control.quiet()) {
                        if (live == null) {
                            control.silenceHandset();
                            channel.sendText(Protocol.STATUS, "mutes_reapplied_in_screening_mode");
                        } else {
                            throw new IllegalStateException("Handset mute was lost in screening mode");
                        }
                    }
                    if (inCall && live == null) {
                        live = LiveCall.open(channel, prebufferMs);
                        channel.sendText(Protocol.CALL, "1");
                    } else if (!inCall && live != null) {
                        closeLive();
                        if (control.state() != android.telephony.TelephonyManager.CALL_STATE_IDLE) {
                            control.hangUp();
                        }
                        channel.sendText(Protocol.CALL, "0");
                    }
                    Thread.sleep(MODE_POLL_MS);
                }
            } catch (InterruptedException stopping) {
                Thread.currentThread().interrupt();
            } catch (Exception error) {
                try {
                    channel.sendText(Protocol.ERROR, "watcher: " + describe(error));
                } catch (IOException macGone) {
                    System.out.println("ERROR watcher: " + describe(error));
                }
            } finally {
                closeLive();
            }
        }

        void stop() {
            running = false;
            if (thread != null) {
                thread.interrupt();
                try {
                    thread.join(2000);
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                }
            }
        }

        private void closeLive() {
            LiveCall current = live;
            live = null;
            if (current != null) {
                current.close();
            }
        }
    }

    /** One live call: the caller's voice out, the Mac's microphone in. */
    private static final class LiveCall {
        private final Downlink downlink;
        private final int prefillFrames;
        private AudioTrack track;
        private long frames;
        private boolean closed;

        private LiveCall(Protocol.Channel channel, int prebufferMs) {
            this.downlink = new Downlink(channel);
            this.prefillFrames = Math.max(1, prebufferMs / Protocol.FRAME_MS);
            try {
                track = CallAudio.openUplink(Math.max(Protocol.FRAME_BYTES * 6,
                        prefillFrames * Protocol.FRAME_BYTES * 2));
            } catch (Exception error) {
                sendQuietly(channel, Protocol.ERROR, "uplink: " + describe(error));
            }
        }

        static LiveCall open(Protocol.Channel channel, int prebufferMs) {
            LiveCall call = new LiveCall(channel, prebufferMs);
            call.downlink.start();
            return call;
        }

        synchronized void uplink(byte[] pcm) {
            if (closed || track == null) {
                return;
            }
            // 16-bit samples: a stray odd byte would shift every later sample.
            int written = track.write(pcm, 0, pcm.length & ~1);
            if (written < 0) {
                track.release();
                track = null;
                return;
            }
            frames++;
            if (frames == prefillFrames) {
                track.play();
            }
        }

        synchronized void close() {
            closed = true;
            downlink.stop();
            if (track != null) {
                track.release();
                track = null;
            }
        }
    }

    private static void sendQuietly(Protocol.Channel channel, int type, String text) {
        try {
            channel.sendText(type, text);
        } catch (IOException macGone) {
            System.out.println("ERROR " + text);
        }
    }

    /** Captures the caller's voice and sends it to the Mac. */
    private static final class Downlink implements Runnable {
        private final Protocol.Channel channel;
        private volatile boolean running = true;
        private volatile AudioRecord record;
        private Thread thread;

        Downlink(Protocol.Channel channel) {
            this.channel = channel;
        }

        void start() {
            thread = new Thread(this, "downlink");
            thread.start();
        }

        @Override
        public void run() {
            try {
                record = CallAudio.openDownlink();
                record.startRecording();
                if (record.getRecordingState() != AudioRecord.RECORDSTATE_RECORDING) {
                    throw new IllegalStateException("capturing the call didn't start");
                }
                byte[] frame = new byte[Protocol.FRAME_BYTES];
                while (running) {
                    int read = record.read(frame, 0, frame.length);
                    if (read < 0) {
                        throw new IllegalStateException("capture stopped (" + read + ")");
                    }
                    if (read > 0) {
                        channel.send(Protocol.DOWNLINK, frame, read);
                    }
                }
            } catch (Exception error) {
                if (running) {
                    sendQuietly(channel, Protocol.ERROR, "downlink: " + describe(error));
                }
            } finally {
                AudioRecord current = record;
                if (current != null) {
                    current.release();
                }
            }
        }

        void stop() {
            running = false;
            AudioRecord current = record;
            if (current != null && current.getRecordingState() == AudioRecord.RECORDSTATE_RECORDING) {
                current.stop();
            }
            if (thread != null) {
                try {
                    thread.join(1000);
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                }
            }
        }
    }
}
