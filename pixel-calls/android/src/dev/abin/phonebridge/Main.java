package dev.abin.phonebridge;

/**
 * PhoneBridge's phone-side helper. The Mac app pushes it over adb and runs it
 * as the shell user with app_process, the way scrcpy runs its server, so
 * nothing is installed on the phone:
 *
 * <pre>
 * app_process / dev.abin.phonebridge.Main serve SOCKET PREBUFFER_MS
 * app_process / dev.abin.phonebridge.Main info
 * app_process / dev.abin.phonebridge.Main status
 * </pre>
 */
public final class Main {
    private Main() {
    }

    public static void main(String[] args) {
        int status = 0;
        try {
            run(args);
        } catch (Throwable error) {
            System.out.println("ERROR " + error);
            error.printStackTrace(System.out);
            status = 1;
        }
        // Binder and audio threads would otherwise keep app_process alive.
        System.exit(status);
    }

    private static void run(String[] args) throws Exception {
        ShellRuntime.install();
        String command = args.length > 0 ? args[0] : "";
        switch (command) {
            case "serve":
                if (args.length < 3) {
                    throw new IllegalArgumentException("usage: serve SOCKET PREBUFFER_MS");
                }
                AudioServer.serve(args[1], Integer.parseInt(args[2]));
                break;
            case "lan":
                if (args.length != 2) {
                    throw new IllegalArgumentException("usage: lan CONFIG_DIRECTORY");
                }
                LanServer.serve(new java.io.File(args[1]));
                break;
            case "info":
                Diagnostics.info();
                break;
            case "status":
                System.out.println(CallControl.label(new CallControl().state()));
                break;
            case "check-quiet":
                CallControl control = new CallControl();
                if (control.state() != android.telephony.TelephonyManager.CALL_STATE_IDLE) {
                    throw new IllegalStateException("Run the mute check only while idle");
                }
                try {
                    control.silenceHandset();
                    System.out.println("local_mutes=true");
                } finally {
                    control.restore();
                }
                break;
            default:
                throw new IllegalArgumentException("usage: serve | info | status | check-quiet");
        }
    }
}
