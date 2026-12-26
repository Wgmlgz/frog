# Frog workspace instructions

- Every new device detail UI must include a **Settings** tab from its first implementation. Follow the existing device panels and use the shared `Tabs` components in `src/components/ui/tabs.tsx`.
- Keep device controls and status in the default tab. Put editable device identity and connection settings, where applicable, and the remove action in **Settings**.

## Frontend checks

- After frontend or dependency changes, run `npm run lint` and `npm run build` from the repository root before handing off or committing. Run both across the whole project. Desktop and Android releases share these checks, so a lint error in any panel can block publication.
- To reproduce CI, use the Node.js version in `.github/workflows/desktop.yml` and `.github/workflows/android.yml` (currently 22) and install dependencies with `npm ci`. Report any checks you could not run or differences from CI.
- Fix failures introduced by your changes and rerun both checks. If an unrelated failure remains, flag it as a release blocker with the file and error. Do not disable lint rules to get a passing build.

## React time displays

- Keep rendering pure. Avoid `Date.now()`, `new Date()` without an argument, and `Math.random()` during render, including inside `useMemo`.
- Calculate finish times from the timestamp of the status reading, such as `new Date(status.dataUpdatedAt + secondsLeft * 1000)`. For a live countdown, update state from a timer in an effect and clear the timer on cleanup.
