package dev.abin.phonebridge;

import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.os.Build;
import android.os.IBinder;

import java.lang.reflect.Method;

/** Checks the Mac app runs before it relies on call audio. */
final class Diagnostics {
    private Diagnostics() {
    }

    /** Prints key=value lines the Mac app parses. */
    static void info() throws Exception {
        System.out.println("model=" + Build.MANUFACTURER + " " + Build.MODEL);
        System.out.println("android=" + Build.VERSION.RELEASE);
        System.out.println("sdk=" + Build.VERSION.SDK_INT);
        System.out.println("telephony_tx=" + hasTelephonyOutput());
        System.out.println("interceptable=" + pstnInterceptable());
    }

    private static boolean hasTelephonyOutput() throws Exception {
        Method getDevicesStatic = AudioManager.class.getDeclaredMethod("getDevicesStatic", int.class);
        getDevicesStatic.setAccessible(true);
        AudioDeviceInfo[] outputs = (AudioDeviceInfo[]) getDevicesStatic.invoke(null, AudioManager.GET_DEVICES_OUTPUTS);
        for (AudioDeviceInfo device : outputs) {
            if (device.getType() == AudioDeviceInfo.TYPE_TELEPHONY) {
                return true;
            }
        }
        return false;
    }

    private static boolean pstnInterceptable() {
        try {
            Class<?> serviceManager = Class.forName("android.os.ServiceManager");
            IBinder binder = (IBinder) serviceManager.getMethod("getService", String.class).invoke(null, "audio");
            Object audioService = Class.forName("android.media.IAudioService$Stub")
                    .getMethod("asInterface", IBinder.class)
                    .invoke(null, binder);
            return (Boolean) audioService.getClass().getMethod("isPstnCallAudioInterceptable").invoke(audioService);
        } catch (Exception unsupported) {
            // Before Android 13 the method doesn't exist; such phones can't take audio into calls.
            return false;
        }
    }
}
