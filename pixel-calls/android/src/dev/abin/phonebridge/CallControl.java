package dev.abin.phonebridge;

import android.media.AudioManager;
import android.telephony.TelephonyManager;

final class CallControl {
    private final AudioManager audio;
    private final TelephonyManager telephony;
    private final boolean originalMicMute;
    private final boolean originalCallMute;
    private final int originalCallVolume;
    private boolean answered;

    CallControl() throws Exception {
        android.content.Context context = ShellRuntime.install();
        audio = context.getSystemService(AudioManager.class);
        telephony = context.getSystemService(TelephonyManager.class);
        originalMicMute = audio.isMicrophoneMute();
        originalCallMute = audio.isStreamMute(AudioManager.STREAM_VOICE_CALL);
        originalCallVolume = audio.getStreamVolume(AudioManager.STREAM_VOICE_CALL);
    }

    int state() {
        return telephony.getCallState();
    }

    boolean quiet() {
        return audio.isMicrophoneMute() &&
                (audio.isStreamMute(AudioManager.STREAM_VOICE_CALL)
                        || audio.getStreamVolume(AudioManager.STREAM_VOICE_CALL) == 0);
    }

    void silenceHandset() {
        audio.setMicrophoneMute(true);
        audio.adjustStreamVolume(AudioManager.STREAM_VOICE_CALL, AudioManager.ADJUST_MUTE, 0);
        if (!audio.isStreamMute(AudioManager.STREAM_VOICE_CALL)) {
            audio.setStreamVolume(AudioManager.STREAM_VOICE_CALL, 0, 0);
        }
        if (!quiet()) {
            throw new IllegalStateException("Android did not confirm both local mutes");
        }
    }

    synchronized void adoptScreenedCall() {
        answered = true;
    }

    synchronized boolean ownsCall() {
        return answered;
    }

    synchronized void hangUp() throws java.io.IOException {
        if (!answered) {
            return;
        }
        new ProcessBuilder("am", "broadcast", "-n",
                ShellRuntime.dialerComponent("StopReceiver")).start();
    }

    void restore() {
        try {
            if (originalCallMute) {
                audio.adjustStreamVolume(AudioManager.STREAM_VOICE_CALL, AudioManager.ADJUST_MUTE, 0);
            } else {
                audio.adjustStreamVolume(AudioManager.STREAM_VOICE_CALL, AudioManager.ADJUST_UNMUTE, 0);
                audio.setStreamVolume(AudioManager.STREAM_VOICE_CALL, originalCallVolume, 0);
            }
        } finally {
            audio.setMicrophoneMute(originalMicMute);
        }
    }

    synchronized void finishSession() {
        try {
            if (answered) {
                // Keep the handset muted if the OS has not actually hung up yet.
                long nextHangup = 0;
                while (state() != TelephonyManager.CALL_STATE_IDLE) {
                    if (android.os.SystemClock.elapsedRealtime() >= nextHangup) {
                        try {
                            hangUp();
                        } catch (Exception failure) {
                            System.out.println("ERROR stopping screened call: " + failure);
                        }
                        nextHangup = android.os.SystemClock.elapsedRealtime() + 2000;
                    }
                    android.os.SystemClock.sleep(150);
                }
            }
        } finally {
            restore();
        }
    }

    static String label(int state) {
        switch (state) {
            case TelephonyManager.CALL_STATE_IDLE: return "idle";
            case TelephonyManager.CALL_STATE_RINGING: return "ringing";
            case TelephonyManager.CALL_STATE_OFFHOOK: return "offhook";
            default: return "unknown";
        }
    }
}
