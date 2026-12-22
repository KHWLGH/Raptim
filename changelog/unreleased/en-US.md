# Unreleased

## Added

- Added **Maye / Maye Lite** data import: reads their `JDB.json` (usually next to `Maye.exe`) with `%mp%` (the data-file folder) and `%mr%` (its drive/UNC root) portable placeholders plus environment expansion; `.\`, `..\` and bare relative paths resolve against the data-file folder and every path is rewritten to an absolute one. Category names and `order`, per-item `o` ordering, arguments, working directory, elevation flag and notes are preserved, `shell:AppsFolder\…` maps to `App` targets, and unsupported schemes are skipped with a warning. The import overlay now lists both Rolan 1.x and Maye.

## Fixed

- Improved **Rolan 1.x** import portability: added `%rp%` (the folder holding `Rolan.cfg`; legacy `%rolan%` still accepted) and `%rr%` (root of the drive/UNC share Rolan lives on) placeholders, resolved `.\`, `..\` and bare relative paths against the config folder, and normalized every local path to an absolute one while parsing so results no longer depend on Rolan's own working directory. Placeholders in `Parm` are expanded too but stay arguments. Also fixed `%rr%` doubling the separator into `D:\\`, mapped `shell:AppsFolder\…` identifiers to `App` targets (other unsupported schemes are skipped with a warning), and stopped stripping paired quotes from `Parm`.
- Unresolvable `%token%` values are no longer joined into bogus absolute paths; they are kept verbatim for target validation. Placeholders are also scoped per launcher, so `%rp%` is not expanded by the Maye importer and vice versa.
