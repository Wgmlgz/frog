package dev.pixelcall.screening;

import android.content.Context;
import android.database.Cursor;
import android.provider.Telephony;
import android.telephony.SmsManager;
import android.telephony.SubscriptionManager;
import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.UUID;

final class SmsStore {
    private final Context context;
    private final File storage;
    private final JSONObject requests;

    SmsStore(Context context, File storage) throws Exception {
        this.context = context;
        this.storage = storage;
        requests = storage.isFile()
                ? new JSONObject(new String(Files.readAllBytes(storage.toPath()), StandardCharsets.UTF_8))
                : new JSONObject();
    }

    private void save(String id, String state) throws Exception {
        requests.put(id, state);
        if (requests.length() > 2048) {
            requests.remove(requests.keys().next());
        }
        File pending = new File(storage.getPath() + ".pending");
        try (FileOutputStream output = new FileOutputStream(pending)) {
            output.write(requests.toString().getBytes(StandardCharsets.UTF_8));
            output.getFD().sync();
        }
        Files.move(pending.toPath(), storage.toPath(),
                StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
    }

    JSONArray inbox() throws Exception {
        JSONArray result = new JSONArray();
        int subscription = SubscriptionManager.getDefaultSmsSubscriptionId();
        if (!SubscriptionManager.isValidSubscriptionId(subscription)) {
            return result;
        }
        try (Cursor cursor = context.getContentResolver().query(Telephony.Sms.Inbox.CONTENT_URI,
                new String[]{Telephony.Sms._ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY,
                        Telephony.Sms.DATE},
                Telephony.Sms.SUBSCRIPTION_ID + " = ?", new String[]{Integer.toString(subscription)},
                Telephony.Sms.DATE + " DESC, " + Telephony.Sms._ID + " DESC")) {
            if (cursor == null) {
                throw new IllegalStateException("Android SMS inbox is unavailable");
            }
            while (result.length() < 50 && cursor.moveToNext()) {
                result.put(new JSONObject().put("id", cursor.getString(0))
                        .put("number", cursor.getString(1)).put("text", cursor.getString(2))
                        .put("received_at", cursor.getLong(3)));
            }
        }
        return result;
    }

    synchronized String send(String id, String number, String text) throws Exception {
        UUID.fromString(id);
        if (!number.matches("\\+?[0-9]{3,20}") || text.trim().isEmpty() || text.length() > 1000) {
            throw new IllegalArgumentException("Enter a valid phone number and up to 1000 characters");
        }
        if (requests.has(id)) {
            return requests.getString(id);
        }
        save(id, "pending");
        try {
            SmsManager manager = context.getSystemService(SmsManager.class);
            int subscription = SubscriptionManager.getDefaultSmsSubscriptionId();
            if (SubscriptionManager.isValidSubscriptionId(subscription)) {
                manager = manager.createForSubscriptionId(subscription);
            }
            ArrayList<String> parts = manager.divideMessage(text);
            if (parts.size() == 1) {
                manager.sendTextMessage(number, null, parts.get(0), null, null);
            } else {
                manager.sendMultipartTextMessage(number, null, parts, null, null);
            }
        } catch (RuntimeException failure) {
            save(id, "failed");
            System.err.println("Frog SMS submit failed: " + failure.getClass().getSimpleName());
            return "failed";
        }
        save(id, "submitted");
        return "submitted";
    }
}
