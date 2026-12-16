package dev.pixelcall.screening;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Intent;
import android.telecom.Call;
import android.telecom.InCallService;

/** Handles calls quietly even when there is no armed bridge. */
public final class CallService extends InCallService {
    private static final String CHANNEL = "call-status";
    private static final int NOTICE = 1;
    private static Call current;

    private final Call.Callback changes = new Call.Callback() {
        @Override public void onStateChanged(Call call, int state) {
            consider(call);
            if (current == call) {
                updateNotice();
            }
        }
    };

    @Override public void onCallAdded(Call call) {
        current = call;
        call.registerCallback(changes);
        consider(call);
        updateNotice();
    }

    private void consider(Call call) {
        ScreeningRun run = ScreeningRun.session;
        if (run != null) {
            run.consider(call);
        }
    }

    static void reconsiderIncomingCall() {
        ScreeningRun run = ScreeningRun.session;
        if (run != null && current != null) {
            run.consider(current);
        }
    }

    @Override public void onCallRemoved(Call call) {
        call.unregisterCallback(changes);
        ScreeningRun run = ScreeningRun.session;
        if (run != null) {
            run.removed(call);
        }
        if (current == call) {
            current = getCalls().stream().filter(other -> other != call).findFirst().orElse(null);
            updateNotice();
        }
    }

    static String description() {
        if (current == null || current.getState() == Call.STATE_DISCONNECTED) {
            return "No active call";
        }
        return current.getState() == Call.STATE_RINGING ? "Incoming call" : "Call in progress";
    }

    static void endLocalCall() {
        if (current != null) {
            current.disconnect();
        }
    }

    private void updateNotice() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (current == null || current.getState() == Call.STATE_DISCONNECTED) {
            manager.cancel(NOTICE);
            return;
        }
        NotificationChannel channel = new NotificationChannel(CHANNEL, "Call status",
                NotificationManager.IMPORTANCE_LOW);
        channel.setSound(null, null);
        manager.createNotificationChannel(channel);
        if (!manager.areNotificationsEnabled()) {
            return;
        }
        PendingIntent open = PendingIntent.getActivity(this, 0,
                new Intent(this, DialActivity.class), PendingIntent.FLAG_IMMUTABLE);
        manager.notify(NOTICE, new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.sym_call_incoming)
                .setContentTitle(description())
                .setContentIntent(open)
                .setOnlyAlertOnce(true)
                .setOngoing(true)
                .build());
    }
}
