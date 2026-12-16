package dev.pixelcall.screening;

import android.app.Instrumentation;
import android.app.UiAutomation;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.telecom.Call;
import android.util.Log;
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

public final class ScreeningRun extends Instrumentation {
    private static final String TAG = "FrogCall";
    static volatile ScreeningRun session;
    private final CountDownLatch ended = new CountDownLatch(1);
    private final CountDownLatch ready = new CountDownLatch(1);
    private Method startScreening;
    private UiAutomation shell;
    private volatile Call owned;
    private long waitSeconds;
    private boolean checkPickupGuard;
    private boolean stopping;

    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        waitSeconds = Long.parseLong(args.getString("wait", "120"));
        checkPickupGuard = "true".equals(args.getString("checkPickupGuard"));
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            startScreening = Call.class.getMethod("enterBackgroundAudioProcessing");
            shell = getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
            if (checkPickupGuard) {
                boolean previous = microphonePrivacyEnabled();
                holdMicrophoneMute();
                status("pickup_guard_active");
                Thread.sleep(3000);
                if (microphonePrivacyEnabled() != previous) {
                    throw new IOException("Device microphone privacy did not return to its previous state");
                }
                result.putString("result", "pickup_guard_restored");
                finish(0, result);
                return;
            }
            session = this;
            status("ready");
            runOnMainSync(CallService::reconsiderIncomingCall);
            if (ready.await(waitSeconds, TimeUnit.SECONDS)) {
                if (!ended.await(45, TimeUnit.SECONDS)) {
                    runOnMainSync(this::disconnect);
                    ended.await(5, TimeUnit.SECONDS);
                }
            }
            result.putString("result", "finished");
            finish(0, result);
        } catch (Exception failure) {
            Log.w(TAG, "Screening session failed", failure);
            result.putString("error", failure.toString());
            finish(1, result);
        } finally {
            session = null;
        }
    }

    void consider(Call call) {
        if (stopping || owned != null || call.getState() != Call.STATE_RINGING
                || call.getDetails().getCallDirection() != Call.Details.DIRECTION_INCOMING) {
            return;
        }
        try {
            holdMicrophoneMute();
            startScreening.invoke(call);
            owned = call;
            ready.countDown();
            status("screening_requested");
        } catch (Exception failure) {
            Log.w(TAG, "Incoming call pickup failed", failure);
            status("error=" + failure);
            ready.countDown();
            ended.countDown();
        }
    }

    private void holdMicrophoneMute() throws Exception {
        // The privacy switch supplies a separate mute while Telecom changes its call route.
        // Leave the timed restoration on the Pixel so it also runs if the Mac disconnects.
        if (microphonePrivacyEnabled()) {
            return;
        }
        String script = String.join("\n",
                "user=$(am get-current-user) || exit 1",
                "case \"$user\" in ''|*[!0-9]*) exit 1 ;; esac",
                "cmd sensor_privacy enable \"$user\" microphone || exit 1",
                "(sleep 2; cmd sensor_privacy disable \"$user\" microphone) </dev/null >/dev/null 2>&1 &",
                "echo guarded",
                "");
        ParcelFileDescriptor[] channels = shell.executeShellCommandRw("sh");
        try (ParcelFileDescriptor.AutoCloseInputStream result =
                     new ParcelFileDescriptor.AutoCloseInputStream(channels[0])) {
            try (ParcelFileDescriptor.AutoCloseOutputStream command =
                         new ParcelFileDescriptor.AutoCloseOutputStream(channels[1])) {
                command.write(script.getBytes(StandardCharsets.UTF_8));
            }
            BufferedReader reply = new BufferedReader(new InputStreamReader(result, StandardCharsets.UTF_8));
            if (!"guarded".equals(reply.readLine()) || !microphonePrivacyEnabled()) {
                throw new IOException("Device microphone privacy did not activate");
            }
        }
    }

    private boolean microphonePrivacyEnabled() throws Exception {
        Class<?> manager = Class.forName("android.hardware.SensorPrivacyManager");
        int toggle = manager.getField("TOGGLE_TYPE_SOFTWARE").getInt(null);
        int microphone = Class.forName("android.hardware.SensorPrivacyManager$Sensors")
                .getField("MICROPHONE").getInt(null);
        Object service = getTargetContext().getSystemService("sensor_privacy");
        shell.adoptShellPermissionIdentity("android.permission.OBSERVE_SENSOR_PRIVACY");
        try {
            return (Boolean) manager.getMethod("isSensorPrivacyEnabled", int.class, int.class)
                    .invoke(service, toggle, microphone);
        } finally {
            shell.dropShellPermissionIdentity();
        }
    }

    void stop() {
        stopping = true;
        disconnect();
        ready.countDown();
        if (owned == null) {
            ended.countDown();
        }
    }

    private void disconnect() {
        if (owned != null) {
            owned.disconnect();
        }
    }

    void removed(Call call) {
        if (owned == call) {
            ended.countDown();
        }
    }

    private void status(String message) {
        Log.i(TAG, message);
        Bundle bundle = new Bundle();
        bundle.putString("bridge", message);
        sendStatus(0, bundle);
    }
}
