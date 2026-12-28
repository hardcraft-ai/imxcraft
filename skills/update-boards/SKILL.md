---
name: update-boards
description: Send a new version of the programs to boards without a cable - make the signing key, build and sign a package, offer it to one board or to all through the server, and read how it went, with the way back when a version does not work. Use when the user wants to update a board or all of them over the network, asks about OTA, firmware update, rollback or signing, or when a board says that an update did not work.
---

# Update boards

`sh deploy/deploy.sh root@BOARD` is for the bench: at once, no questions. A package is for boards in use: the person at the board decides, and never while a sensor is paired.

## Once

1. `imxcraft-update keys DIR` on your own machine (`cargo build --release -p updater`). `update.key` signs: it stays there, in no repository, on no board. Whoever has it can put programs on your boards. Losing it means a cable for every board.
2. On each board: `update.pub` to `/etc/imxcraft/update.pub`, the board type's name to `/etc/imxcraft/product`, then `deploy.sh`, which installs the updater.

## Each time

1. Commit, run the tests, try it on a bench board with `deploy.sh`. The number of a package, and of what `deploy.sh` brings, is the number of commits, so a package made before is not offered over newer programs from the bench. Take the old package off the server when boards on the bench have moved on without one.
2. `sh deploy/release.sh DIR/update.key PRODUCT 0.3.0 new.imxup "mitä uutta" "what is new"`. The notes are one line on the screen, about 30 letters.
3. One board first: `scp new.imxup root@BOARD:/tmp/ && ssh root@BOARD imxcraft-update offer /tmp/new.imxup`. The board asks on its screen.
4. Then all of them: the file as `PRODUCT.imxup` in the server's `UPDATES` folder. Boards look every quarter of an hour, with the token of `hub-link`.
5. `ssh root@BOARD imxcraft-update status`: what is in use, what failed. `journalctl -u imxcraft-update`: why.

## What the board does

- Checks the signature before anything is believed, and that the package is for it and newer. Then says so on the screen. A sensor that is paired, also one whose link is lost, or a battery under 20 % keeps it from starting; the screen says which. `imxcraft-update go` is the same yes from afar and no way round the sensors. An AI agent has no way to say it.
- Unpacks beside the version in use, checks every file, looks for sensors once more, changes one link, starts the programs again. No sensor can be paired meanwhile.
- The new version has passed when all programs have run from it for ten seconds without starting again and the hub hears the screen. A program that crashes three times brings the version before back at once, anything else within 25 seconds, and so do three starts of the board without passing; the screen says so, and that number is not offered again: the next try needs a higher one.
- The power may go at any moment: `crates/updater/src/slots.rs` has a test that cuts it at every step.

## What it does not do

It updates the programs, not Debian, the kernel, U-Boot, the service files, the profile, or the updater itself. For those: `deploy.sh`, or a new image (skill build-image). A kernel that is updated this way needs two system partitions and a U-Boot that counts its starts.

Done when: `status` shows the new version with an empty trial, and the screen has been looked at.
