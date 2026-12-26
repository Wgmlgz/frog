# Frog Android integration

The plugin exposes Android platform services, widgets and Wear OS controls. Its original package and component names remain stable so installed widgets survive upgrades. The TV controls call Rust through JNI and require no embedded Python runtime.

Run `npm run android:prepare` from the repository root before the first Android build.
