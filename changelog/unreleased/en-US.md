# Unreleased

## Fixed

- Improved **Rolan 1.x** import portability: added `%rp%` (the folder holding `Rolan.cfg`; legacy `%rolan%` still accepted) and `%rr%` (root of the drive/UNC share Rolan lives on) placeholders, resolved `.\`, `..\` and bare relative paths against the config folder, and normalized every local path to an absolute one while parsing so results no longer depend on Rolan's own working directory. Placeholders in `Parm` are expanded too but stay arguments. Also fixed `%rr%` doubling the separator into `D:\\`, mapped `shell:AppsFolder\…` identifiers to `App` targets (other unsupported schemes are skipped with a warning), and stopped stripping paired quotes from `Parm`.
