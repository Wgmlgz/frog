package dev.abin.phonebridge;

import android.util.Base64;
import org.json.JSONArray;
import org.json.JSONObject;

import java.io.IOException;
import java.nio.charset.StandardCharsets;

final class LanSms {
    private static final String PROVIDER = "content://" + ShellRuntime.DIALER_PACKAGE + ".sms";

    JSONArray inbox() throws Exception {
        return request("inbox", null).getJSONArray("messages");
    }

    String send(String id, String number, String text) throws Exception {
        if (!number.matches("\\+?[0-9]{3,20}") || text.trim().isEmpty() || text.length() > 1000) {
            throw new LanServer.Failure(400, "Enter a valid phone number and up to 1000 characters");
        }
        try {
            java.util.UUID.fromString(id);
        } catch (IllegalArgumentException invalid) {
            throw new LanServer.Failure(400, "Invalid SMS request ID");
        }
        return request("send", new JSONObject().put("id", id).put("number", number).put("text", text))
                .getString("status");
    }

    private JSONObject request(String method, JSONObject args) throws Exception {
        ProcessBuilder command = new ProcessBuilder("content", "call", "--uri", PROVIDER, "--method", method);
        if (args != null) {
            command.command().add("--arg");
            command.command().add(Base64.encodeToString(args.toString().getBytes(StandardCharsets.UTF_8), Base64.NO_WRAP));
        }
        Process process = command.redirectErrorStream(true).start();
        try {
            // The provider returns a Base64-encoded JSON value so SMS text cannot alter the shell output framing.
            byte[] data = process.getInputStream().readAllBytes();
            String reply = new String(data, StandardCharsets.UTF_8).trim();
            String prefix = "Result: Bundle[{payload=";
            if (process.waitFor() != 0 || !reply.startsWith(prefix) || !reply.endsWith("}]")) {
                throw new IOException("SMS provider is unavailable");
            }
            JSONObject result = new JSONObject(new String(Base64.decode(
                    reply.substring(prefix.length(), reply.length() - 2), Base64.DEFAULT), StandardCharsets.UTF_8));
            if (result.has("error")) {
                throw new LanServer.Failure(503, result.getString("error"));
            }
            return result;
        } finally {
            process.destroy();
        }
    }
}
