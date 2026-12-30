# Unreleased

## Added

- Added **Corner reveal area** under **Settings → Window → Summon Position & Edge Docking**. New libraries use **Corner only** to prevent accidental reveals along the side (#30). Libraries and backups without this setting use **Corner + side** so hovering along the panel’s original height still works (#25). Select **Corner + side** on a copy to remove the new field before [rolling back to 0.3.11](../../docs/en/USAGE.md#rolling-back-to-an-earlier-version).

## Performance & Maintenance

- Expanded the [rollback guide](../../docs/en/USAGE.md#rolling-back-to-an-earlier-version) for 0.3.11 to cover compatibility limits in 0.3.10 and 0.3.9, pre-upgrade snapshots, and how to keep newer items by working on a copy.
