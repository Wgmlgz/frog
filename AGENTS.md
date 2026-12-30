# Frog workspace instructions

- Every new device detail UI must include a **Settings** tab from its first implementation. Follow the existing device panels and use the shared `Tabs` components in `src/components/ui/tabs.tsx`.
- Keep device controls and status in the default tab. Put editable device identity and connection settings, where applicable, and the remove action in **Settings**.

## Frontend checks

- After frontend or dependency changes, run `npm run lint` and `npm run build` from the repository root before handing off or committing. Run both across the whole project. Desktop and Android releases share these checks, so a lint error in any panel can block publication.
- To reproduce CI, use the Node.js version in `.github/workflows/desktop.yml` and `.github/workflows/android.yml` (currently 22) and install dependencies with `npm ci`. Report any checks you could not run or differences from CI.
- Fix failures introduced by your changes and rerun both checks. If an unrelated failure remains, flag it as a release blocker with the file and error. Do not disable lint rules to get a passing build.

## Rust and Android checks

- After Rust or Tauri changes, run `RUSTFLAGS="-D warnings" cargo check --manifest-path src-tauri/Cargo.toml -p frog` from the repository root. Treat compiler warnings as failures, especially `unreachable_code`, because Android builds compile target-specific relay code that desktop checks do not exercise.
- When the Android toolchain is available, also run `RUSTFLAGS="-D warnings" cargo check --manifest-path src-tauri/Cargo.toml -p frog --target aarch64-linux-android` and reproduce the workflow's Android build entry point. Use the Node.js 22 and Android NDK versions declared in `.github/workflows/android.yml` when reproducing CI.
- For every `match` over `DeviceSettings`, handle every variant, including newly added device types such as `OpenWrt`, or use an explicit fallback when the device is intentionally unsupported by that caller.
- Do not silence Rust warnings globally. Fix unreachable error handling when an API is infallible, and use a narrowly scoped lint allowance only when a dependency's derive macro emits unavoidable target-specific generated code.

## React time displays

- Keep rendering pure. Avoid `Date.now()`, `new Date()` without an argument, and `Math.random()` during render, including inside `useMemo`.
- Calculate finish times from the timestamp of the status reading, such as `new Date(status.dataUpdatedAt + secondsLeft * 1000)`. For a live countdown, update state from a timer in an effect and clear the timer on cleanup.
