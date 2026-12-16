package dev.pixelcall.screening;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.telecom.TelecomManager;
import android.text.InputType;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Local controls for the default dialer role. Bridge calls are controlled from the Mac. */
public final class DialActivity extends Activity {
    private TextView status;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        int padding = Math.round(24 * getResources().getDisplayMetrics().density);
        form.setPadding(padding, padding, padding, padding);

        status = new TextView(this);
        form.addView(status);
        EditText number = new EditText(this);
        number.setInputType(InputType.TYPE_CLASS_PHONE);
        number.setHint("Phone number");
        Uri requested = getIntent().getData();
        if (Intent.ACTION_DIAL.equals(getIntent().getAction()) && requested != null
                && "tel".equals(requested.getScheme())) {
            number.setText(requested.getSchemeSpecificPart());
        }
        form.addView(number);

        Button place = new Button(this);
        place.setText("Place call");
        place.setOnClickListener(view -> {
            String address = number.getText().toString().trim();
            if (address.isEmpty()) {
                number.setError("Enter a phone number");
                return;
            }
            try {
                getSystemService(TelecomManager.class).placeCall(
                        Uri.fromParts("tel", address, null), new Bundle());
            } catch (SecurityException unavailable) {
                status.setText("Calling permission is unavailable");
            }
        });
        form.addView(place);

        Button end = new Button(this);
        end.setText("End current call");
        end.setOnClickListener(view -> {
            CallService.endLocalCall();
            status.setText("End call requested");
        });
        form.addView(end);
        setContentView(form);
    }

    @Override public void onResume() {
        super.onResume();
        status.setText(CallService.description());
    }
}
