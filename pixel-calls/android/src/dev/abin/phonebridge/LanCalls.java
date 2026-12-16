package dev.abin.phonebridge;

import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.util.Base64;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.UUID;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.TimeUnit;

/** One authenticated audio controller, with call state visible to every client. */
final class LanCalls {
    private static final String APP = "dev.pixelcall.screening";
    private static final byte[] SILENCE = new byte[Protocol.FRAME_BYTES];
    private static final int BUFFER_FRAMES = 75;
    private Call active;

    synchronized JSONObject status() throws Exception {
        return new JSONObject().put("state", CallControl.label(new CallControl().state()))
                .put("bridge", active == null ? "idle" : active.live ? "live" : "waiting");
    }

    synchronized String arm() throws Exception {
        if (active != null || new CallControl().state() == android.telephony.TelephonyManager.CALL_STATE_OFFHOOK) {
            throw new LanServer.Failure(409, "A call already has a controller");
        }
        active = new Call();
        Call current = active;
        new Thread(() -> run(current), "frog-call").start();
        return current.lease;
    }

    synchronized JSONObject exchange(String lease, JSONObject data) throws Exception {
        Call call = require(lease);
        call.lastAccess = System.nanoTime();
        byte[] uplink = Base64.decode(data.optString("uplink", ""), Base64.DEFAULT);
        if (uplink.length > Protocol.FRAME_BYTES * 10 || uplink.length % Protocol.FRAME_BYTES != 0) {
            throw new LanServer.Failure(400, "Uplink must contain 20 ms PCM frames, up to 200 ms");
        }
        if (call.live) {
            for (int offset = 0; offset < uplink.length; offset += Protocol.FRAME_BYTES) {
                byte[] frame = java.util.Arrays.copyOfRange(uplink, offset, offset + Protocol.FRAME_BYTES);
                if (!call.uplink.offer(frame)) {
                    call.uplink.poll();
                    call.uplink.offer(frame);
                }
            }
        }
        java.io.ByteArrayOutputStream bytes = new java.io.ByteArrayOutputStream();
        synchronized (call.downlink) {
            while (!call.downlink.isEmpty()) {
                bytes.write(call.downlink.removeFirst());
            }
        }
        return new JSONObject().put("live", call.live)
                .put("downlink", Base64.encodeToString(bytes.toByteArray(), Base64.NO_WRAP));
    }

    synchronized void stop(String lease) throws Exception {
        require(lease).closing = true;
    }

    private Call require(String lease) throws Exception {
        if (active == null || !active.lease.equals(lease)) {
            throw new LanServer.Failure(409, "This client does not own an active call");
        }
        return active;
    }

    private void run(Call call) {
        Process audio = null;
        Process dialer = null;
        String socketName = "frog_pixel_" + call.lease;
        try (LocalSocket socket = new LocalSocket()) {
            audio = launch("app_process", "/", Main.class.getName(), "serve", socketName, "40");
            await(audio, "READY 1");
            socket.connect(new LocalSocketAddress(socketName, LocalSocketAddress.Namespace.ABSTRACT));
            Protocol.Channel channel = new Protocol.Channel(socket.getInputStream(), socket.getOutputStream());
            Protocol.Frame hello = channel.receive();
            Protocol.Frame ready = channel.receive();
            if (hello == null || hello.type != Protocol.HELLO || ready == null ||
                    ready.type != Protocol.STATUS || !Protocol.text(ready).equals("quiet=ready")) {
                throw new IOException("The audio helper did not confirm both handset mutes");
            }
            channel.sendText(Protocol.ANSWER, "");
            dialer = launch("am", "instrument", "-w", "-r", "--no-hidden-api-checks",
                    "-e", "wait", "120", APP + "/.ScreeningRun");
            await(dialer, "bridge=ready");
            Thread sender = new Thread(() -> sendAudio(call, channel, socket), "frog-call-uplink");
            sender.setDaemon(true);
            sender.start();
            Protocol.Frame frame;
            while ((frame = channel.receive()) != null) {
                if (frame.type == Protocol.DOWNLINK) {
                    synchronized (call.downlink) {
                        if (call.downlink.size() >= BUFFER_FRAMES) {
                            call.downlink.removeFirst();
                        }
                        call.downlink.addLast(frame.payload);
                    }
                } else if (frame.type == Protocol.CALL) {
                    call.live = Protocol.text(frame).equals("1");
                    if (!call.live) {
                        break;
                    }
                } else if (frame.type == Protocol.ERROR) {
                    throw new IOException(Protocol.text(frame));
                }
            }
        } catch (Exception failure) {
            System.err.println("Frog call: " + failure.getMessage());
        } finally {
            call.closing = true;
            if (dialer != null && dialer.isAlive()) {
                try {
                    Process stop = launch("am", "broadcast", "-n", APP + "/.StopReceiver");
                    stop.waitFor(3, TimeUnit.SECONDS);
                    if (!dialer.waitFor(5, TimeUnit.SECONDS)) {
                        dialer.destroy();
                    }
                } catch (Exception failure) {
                    dialer.destroy();
                }
            }
            if (audio != null) {
                try {
                    if (!audio.waitFor(6, TimeUnit.SECONDS)) {
                        System.err.println("Call audio helper is still restoring handset state");
                    }
                } catch (InterruptedException stopped) {
                    Thread.currentThread().interrupt();
                }
            }
            synchronized (this) {
                active = null;
            }
        }
    }

    private static Process launch(String... args) throws IOException {
        return new ProcessBuilder(args).redirectErrorStream(true).start();
    }

    private static void await(Process process, String marker) throws Exception {
        try {
            BufferedReader reader = new BufferedReader(new InputStreamReader(
                    process.getInputStream(), StandardCharsets.UTF_8));
            long until = System.nanoTime() + TimeUnit.SECONDS.toNanos(12);
            while (System.nanoTime() < until) {
                if (reader.ready()) {
                    String line = reader.readLine();
                    if (line == null) {
                        break;
                    }
                    if (line.contains(marker)) {
                        Thread drain = new Thread(() -> {
                            try (BufferedReader rest = reader) {
                                while (rest.readLine() != null) { /* discard child status */ }
                            } catch (IOException ignored) { }
                        }, "frog-child-output");
                        drain.setDaemon(true);
                        drain.start();
                        return;
                    }
                } else if (!process.isAlive()) {
                    break;
                } else {
                    Thread.sleep(25);
                }
            }
            throw new IOException("Call component did not become ready");
        } catch (Exception failure) {
            process.destroy();
            throw failure;
        }
    }

    private static void sendAudio(Call call, Protocol.Channel channel, LocalSocket socket) {
        try {
            while (!call.closing && System.nanoTime() - call.lastAccess < TimeUnit.SECONDS.toNanos(8)) {
                if (call.live) {
                    long start = System.nanoTime();
                    byte[] pcm = call.uplink.poll();
                    channel.send(Protocol.UPLINK, pcm == null ? SILENCE : pcm, SILENCE.length);
                    long pause = TimeUnit.MILLISECONDS.toNanos(20) - (System.nanoTime() - start);
                    if (pause > 0) {
                        TimeUnit.NANOSECONDS.sleep(pause);
                    }
                } else {
                    Thread.sleep(50);
                }
            }
            channel.sendText(Protocol.QUIT, "");
        } catch (IOException ignored) {
            // The local audio helper also closes when the call ends.
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
        } finally {
            try {
                socket.shutdownInput();
            } catch (IOException ignored) { }
        }
    }

    private static final class Call {
        final String lease = UUID.randomUUID().toString();
        final ArrayDeque<byte[]> downlink = new ArrayDeque<>();
        final ArrayBlockingQueue<byte[]> uplink = new ArrayBlockingQueue<>(BUFFER_FRAMES);
        volatile boolean live;
        volatile boolean closing;
        volatile long lastAccess = System.nanoTime();
    }
}
