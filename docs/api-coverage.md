# Frog HTTP API coverage

This table compares the app with the authenticated HTTP API served on port `47921`. The default LAN device controller is selected in global Settings. The same API is carried directly or through the relay. Intelpark uses the internet connection and saved session of the Frog handling the operation. Platform-dependent operations require an executor that has the relevant app components and hardware access. Frog connects to the [Pixel Call Server](../pixel-calls/) using the call server's own credentials.

| Area | What you can do in Frog | HTTP API coverage | Remaining gap |
| --- | --- | --- | --- |
| Host and device list | See the local Frog instance and saved devices | **Covered.** `GET /v1/peer`, `GET /v1/devices` | |
| Device executor | Choose the Frog that runs device controls and when to use it | **Covered.** `device_executors`, `set_default_device_executor`, and `set_device_executor_mode` through `POST /v1/operations` | Modes are `always`, `relay_only`, and `never`. |
| Relay settings | Host or use a relay, view the local relay peer ID, and check connection status | **Covered.** `GET /v1/relay/settings`, `PUT /v1/relay/settings` | |
| Saved settings | Export or import config, add or remove an entry, rename or reorder devices, edit addresses, tokens, connection settings, and saved kettle presets | **Covered through TOML.** Read with `GET /v1/config`, edit the `[[devices]]` entries or account sections, and replace with `PUT /v1/config` | The write validates saved settings. It does not run discovery, login, or device setup workflows. |
| Config diagnostics | Inspect the reasons Frog skipped unsupported device entries while loading an existing config | **Covered.** `device_config_notices` | |
| Frog peer setup | Add or edit a peer with its address and token, then verify the connection | **Covered.** `save_frog` and `get_frog_settings` | |
| Frog status and power | Read online status and battery, wake, sleep, restart, and shut down | **Covered.** `GET /v1/devices/{id}/state`, `POST /v1/devices/{id}/actions` | Wake requires saved Wake-on-LAN settings and a sender on the target’s LAN. |
| Individual lamps | Read or set power, brightness, color temperature, and RGB | **Covered.** Device state and actions, or the matching `get_lamp_*` and `set_lamp_*` operations | |
| All lights | Read and control lights as a group | **Available per light.** The group control dispatches the individual operations and aggregates their results | Grouping lives in the caller. |
| Discovery and setup | Scan, probe an address, and finish device setup | **Covered.** `discover_devices`, `probe_device`, and the relevant setup operation on the selected Frog | Discovery runs on that Frog's network. |
| LG TV pairing | Request pairing, accept the prompt on the TV, and save the result | **Covered.** `pair_new_tv` and `finish_new_tv` | The TV still displays its pairing prompt. |
| LG TV controls | Send remote buttons, adjust volume or output, list Bluetooth devices, and connect headphones | **Covered.** Device state and actions, plus `get_paired_devices` | The executor needs the Frog TV integration. |
| Polaris kettle | Read heating status and use the kettle controls and presets | **Covered.** `polaris_kettle` and `set_kettle_quick_temperatures` | Temperature history and progress estimates are presented by the app. |
| Intelpark gates | Read gate details, open gates, and view a snapshot or live feed | **Covered.** `intelpark`, `gate_number`, and `GET /v1/media/{ticket}` | The local client opens the dialer or copies the number. |
| Intelpark account, guest passes, and notifications | Sign in, check sessions, manage gates and passes, and manage notifications | **Covered.** The corresponding `intelpark` request through `POST /v1/operations` | Sharing a pass uses the local clipboard. |
| Pixel Call Server | Set up the call server, read handset status and inbox, send SMS, or control an incoming call | **Covered.** `add_pixel`, `pixel_status`, `pixel_inbox`, `pixel_send_sms`, `pixel_arm`, `pixel_audio`, and `pixel_end` | Call audio uses the existing bidirectional frame exchange. |
| Xiaomi account | Sign in, answer challenges, check sessions, find cloud devices and tokens, and remove a session | **Covered.** The Xiaomi setup and account operations on the selected Frog | Interactive challenges still require the user's input. |
| API credentials | Copy or replace the receiving Frog’s API token | **Partial.** `rotate_api_token` replaces it | Copying the new token uses the receiving installation's clipboard. |
| Startup | Read or change open-at-login and Windows API-at-boot settings | **Covered on supported app installations.** `startup_settings`, `set_open_at_login`, `set_receiver_at_boot` | Desktop OS capabilities apply. |
| App updates | Check for updates, download, and open the installer | **Partial.** `check_app_update` and `download_app_update` | Automatic checks are a local app preference. Installing an update uses the target OS. |
| Local app and OS surfaces | Navigate the app, use the clipboard or dialer, configure Android widgets, and use the Wear OS controls | **Local UI.** Many of the underlying device actions are listed above | Window and OS UI, clipboard access, widget placement, and Wear OS settings. |
