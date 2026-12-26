# 0001 · One workspace and a shared command catalog

Accepted for 0.1.0. The archive, device inventory, test fixture, updater, command layer and native adapters have one release cadence. Keep eight crates in one public repository so a behavior change and its automation contract are tested together. Use Apache-2.0 as in SilverCraft. Keep project-specific decisions and synthetic evidence here. No dependency on a private project is required.

Device identity is evidence for discovery. A brand name never installs a backend. Preserve unknown generations. Introduce a raw transport only after a read-only trial can distinguish data, filemarks, end of data, transport errors and unsupported operations. This allows development without risking an original tape.
