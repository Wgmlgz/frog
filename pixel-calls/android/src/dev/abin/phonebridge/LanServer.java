package dev.abin.phonebridge;

import android.content.Context;
import android.os.BatteryManager;
import android.os.Build;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.BufferedInputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.Locale;
import java.util.Map;
import java.util.HashMap;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

final class LanServer {
    private static final int PORT = 8787;
    private static final int MAX_BODY = 32 * 1024;
    private final String authorization;
    private final Context context;
    private final LanSms sms;
    private final LanCalls calls = new LanCalls();

    private LanServer(File directory) throws Exception {
        String token = new String(Files.readAllBytes(new File(directory, "token").toPath()), StandardCharsets.UTF_8).trim();
        if (!token.matches("[a-f0-9]{64}")) {
            throw new IOException("Invalid Frog device token");
        }
        authorization = "Bearer " + token;
        context = ShellRuntime.lanContext();
        sms = new LanSms();
    }

    static void serve(File directory) throws Exception {
        LanServer handler = new LanServer(directory);
        ThreadPoolExecutor workers = new ThreadPoolExecutor(6, 6, 0, TimeUnit.SECONDS,
                new ArrayBlockingQueue<>(12), (job, pool) -> ((Connection) job).close());
        try (ServerSocket listener = new ServerSocket(PORT)) {
            System.out.println("Frog Pixel listening on " + PORT);
            while (!listener.isClosed()) {
                Socket socket = listener.accept();
                InetAddress peer = socket.getInetAddress();
                if (peer.isSiteLocalAddress() || peer.isLinkLocalAddress() || peer.isLoopbackAddress()) {
                    workers.execute(new Connection(handler, socket));
                } else {
                    socket.close();
                }
            }
        } finally {
            workers.shutdownNow();
        }
    }

    private JSONObject route(String method, String path, Map<String, String> headers, JSONObject body)
            throws Exception {
        String lease = headers.get("x-frog-call-lease");
        switch (method + " " + path) {
            case "GET /v1/status":
                BatteryManager battery = context.getSystemService(BatteryManager.class);
                int percent = battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY);
                return new JSONObject().put("model", Build.MODEL)
                        .put("battery", percent >= 0 && percent <= 100 ? percent : JSONObject.NULL)
                        .put("charging", battery.isCharging()).put("call", calls.status());
            case "GET /v1/sms":
                return new JSONObject().put("messages", sms.inbox());
            case "POST /v1/sms":
                return new JSONObject().put("status", sms.send(body.getString("id"),
                        body.getString("number"), body.getString("text")));
            case "POST /v1/call/arm":
                return new JSONObject().put("lease", calls.arm());
            case "POST /v1/call/audio":
                return calls.exchange(lease, body);
            case "POST /v1/call/end":
                calls.stop(lease);
                return new JSONObject().put("status", "ending");
            default:
                throw new Failure(404, "Unknown endpoint");
        }
    }

    static final class Failure extends Exception {
        final int status;
        Failure(int status, String message) {
            super(message);
            this.status = status;
        }
    }

    private static final class Connection implements Runnable {
        private final LanServer server;
        private final Socket socket;

        Connection(LanServer server, Socket socket) {
            this.server = server;
            this.socket = socket;
        }

        void close() {
            try {
                socket.close();
            } catch (IOException ignored) { }
        }

        @Override public void run() {
            try (Socket client = socket) {
                client.setSoTimeout(5000);
                InputStream input = new BufferedInputStream(client.getInputStream());
                OutputStream output = client.getOutputStream();
                try {
                    String[] request = readLine(input).split(" ", -1);
                    if (request.length != 3 || !request[2].equals("HTTP/1.1")) {
                        throw new Failure(400, "Invalid HTTP request");
                    }
                    Map<String, String> headers = new HashMap<>();
                    for (int count = 0; ; count++) {
                        String line = readLine(input);
                        if (line.isEmpty()) {
                            break;
                        }
                        int separator = line.indexOf(':');
                        if (count >= 32 || separator <= 0 ||
                                headers.put(line.substring(0, separator).toLowerCase(Locale.ROOT),
                                        line.substring(separator + 1).trim()) != null) {
                            throw new Failure(400, "Invalid request headers");
                        }
                    }
                    String auth = headers.getOrDefault("authorization", "");
                    if (!MessageDigest.isEqual(server.authorization.getBytes(StandardCharsets.UTF_8),
                            auth.getBytes(StandardCharsets.UTF_8))) {
                        throw new Failure(401, "Invalid device token");
                    }
                    if (headers.containsKey("transfer-encoding")) {
                        throw new Failure(400, "Send a fixed-length request body");
                    }
                    int length = Integer.parseInt(headers.getOrDefault("content-length", "0"));
                    if (length < 0 || length > MAX_BODY) {
                        throw new Failure(413, "Request body is too large");
                    }
                    byte[] content = new byte[length];
                    new java.io.DataInputStream(input).readFully(content);
                    JSONObject body = length == 0 ? new JSONObject()
                            : new JSONObject(new String(content, StandardCharsets.UTF_8));
                    respond(output, 200, server.route(request[0], request[1], headers, body));
                } catch (Failure expected) {
                    respond(output, expected.status, new JSONObject().put("error", expected.getMessage()));
                } catch (JSONException | IllegalArgumentException malformed) {
                    respond(output, 400, new JSONObject().put("error", "Invalid request data"));
                } catch (Exception failure) {
                    System.err.println("Frog request failed: " + failure.getClass().getSimpleName());
                    respond(output, 500, new JSONObject().put("error", "Pixel could not complete the request"));
                }
            } catch (IOException | JSONException disconnected) {
                close();
            }
        }

        private static String readLine(InputStream input) throws IOException, Failure {
            java.io.ByteArrayOutputStream text = new java.io.ByteArrayOutputStream();
            for (int size = 0; size < 4096; size++) {
                int value = input.read();
                if (value < 0) {
                    throw new IOException("HTTP connection closed");
                }
                if (value == '\n') {
                    String line = new String(text.toByteArray(), StandardCharsets.US_ASCII);
                    if (!line.endsWith("\r")) {
                        throw new Failure(400, "Invalid HTTP line ending");
                    }
                    return line.substring(0, line.length() - 1);
                }
                text.write(value);
            }
            throw new Failure(400, "HTTP line is too long");
        }

        private static void respond(OutputStream output, int status, JSONObject response) throws IOException {
            byte[] data = response.toString().getBytes(StandardCharsets.UTF_8);
            output.write(("HTTP/1.1 " + status + (status == 200 ? " OK" : " Error")
                    + "\r\nContent-Type: application/json\r\nCache-Control: no-store\r\n"
                    + "Connection: close\r\nContent-Length: " + data.length + "\r\n\r\n")
                    .getBytes(StandardCharsets.US_ASCII));
            output.write(data);
            output.flush();
        }
    }
}
