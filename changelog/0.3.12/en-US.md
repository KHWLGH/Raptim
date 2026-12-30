# 0.3.12 - 2026-12-30

[简体中文](zh-CN.md) | **English**

## Added

- Added **Corner reveal area** under **Settings → Window → Summon Position & Edge Docking**. Choose **Corner only** to prevent accidental reveals when moving along the side of the screen (#30). Choose **Corner + side** to reveal the panel by hovering anywhere along its original height on the docked side (#25).
- New libraries default to **Corner only**. Existing libraries and backups without this setting keep **Corner + side**. Changes take effect immediately and apply only to corner docking.

## Performance & Maintenance

- Expanded the [rollback guide](../../docs/en/USAGE.md#rolling-back-to-an-earlier-version) to cover pre-upgrade snapshots and how to keep newer items by working on a copy. Version 0.3.11 cannot read the **Corner only** setting. To remove the field before rolling back, open the copy in 0.3.12 and select **Corner + side**. The guide also covers compatibility with 0.3.10 and 0.3.9.
