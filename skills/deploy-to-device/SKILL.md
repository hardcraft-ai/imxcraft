---
name: deploy-to-device
description: Build the demo monitor for an i.MX board and install it over SSH - Rust target, static binaries without a C toolchain, services, the restricted login for AI agents, going back to the previous version, and a new board. Use when the user wants the software on a board, sets up another build machine or board, or when a build or install fails.
---

# Deploy to device

Once per build machine: `rustup target add armv7-unknown-linux-musleabihf`. Nothing else; `rust-lld` comes with Rust.

    sh deploy/deploy.sh root@BOARD

It installs `hubd`, `monitor-ui` (services) and `mcpd` (started by SSH login `imxagent`, which can run nothing else and gets root's keys). Settings of one board belong in `systemctl edit hubd`, not in the repository: the unit files are overwritten.

Needs on the board: Debian or another systemd Linux, 32-bit-per-pixel `/dev/fb0`, a multitouch `/dev/input/event*`, `aplay` with a working default device, `useradd`, key login as root.

| Symptom | Cause |
|---|---|
| `-ldl` not found | a program without the `panel` crate needs its `build.rs` |
| pkg-config / fontconfig error | feature `fontconfig-dlopen` of `fontique` is missing |
| Illegal instruction | built for a newer core; keep `target-cpu=cortex-a8`, which also runs on Cortex-A7 |
| small numbers | a computed font size, see design-screen |
| picture disappears | another program draws on the console; `getty@tty1` must be masked |
| two pictures flicker | another framebuffer program is running: `fuser /dev/fb0` |
| no sound, no error | try `speaker-test`; some amplifiers need 32-bit samples |

Going back: check out the older commit and deploy it.

Done when: both services are active and `deploy/mcp-check.py BOARD` says "all passed".
