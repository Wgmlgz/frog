package dev.pixelcall.screening;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Binder;
import android.os.Bundle;
import android.util.Base64;
import org.json.JSONObject;
import java.io.File;
import java.nio.charset.StandardCharsets;

/** Private to the Android shell and used by the local Frog service. */
public final class SmsProvider extends ContentProvider {
    private SmsStore store;

    @Override public boolean onCreate() {
        return true;
    }

    @Override public synchronized Bundle call(String method, String argument, Bundle extras) {
        if (Binder.getCallingUid() != 2000) {
            throw new SecurityException("The Pixel service must call as the Android shell");
        }
        long caller = Binder.clearCallingIdentity();
        try {
            Context context = getContext();
            if (store == null) {
                store = new SmsStore(context, new File(context.getFilesDir(), "sms-requests.json"));
            }
            JSONObject result = new JSONObject();
            switch (method) {
                case "inbox":
                    result.put("messages", store.inbox());
                    break;
                case "send":
                    JSONObject sms = new JSONObject(new String(Base64.decode(argument, Base64.DEFAULT),
                            StandardCharsets.UTF_8));
                    result.put("status", store.send(sms.getString("id"), sms.getString("number"),
                            sms.getString("text")));
                    break;
                default:
                    throw new UnsupportedOperationException();
            }
            return bundle(result.toString());
        } catch (SecurityException denied) {
            return bundle("{\"error\":\"Android SMS permission is missing\"}");
        } catch (Exception failure) {
            android.util.Log.w("FrogSms", failure.getClass().getSimpleName());
            return bundle("{\"error\":\"Android SMS service is unavailable\"}");
        } finally {
            Binder.restoreCallingIdentity(caller);
        }
    }

    private Bundle bundle(String json) {
        Bundle result = new Bundle();
        result.putString("payload", Base64.encodeToString(json.getBytes(StandardCharsets.UTF_8), Base64.NO_WRAP));
        return result;
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String order) {
        throw new UnsupportedOperationException();
    }

    @Override public String getType(Uri uri) {
        throw new UnsupportedOperationException();
    }

    @Override public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override public int delete(Uri uri, String selection, String[] args) {
        throw new UnsupportedOperationException();
    }

    @Override public int update(Uri uri, ContentValues values, String selection, String[] args) {
        throw new UnsupportedOperationException();
    }
}
