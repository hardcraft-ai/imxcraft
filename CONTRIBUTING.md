# Contributing

Contributions are welcome: board directories, measurements, fixes, screen components, skills.

## Original work only

Everything in this repository must be original work, written by you or by your AI assistant, and released under the
licences in [README.md](README.md#licences). Nothing copyrighted by someone else is added, even in part.

Not allowed in the repository:

- Datasheets, application notes, reference designs, standards documents or manuals, in any form: files, screenshots,
  copied text, copied tables, redrawn schematics.
- Code or configuration files from chip makers, from other products or projects, including files converted
  to another format.

Allowed:

- Facts: register addresses, pin numbers, ranges, timings, request formats. Facts are not protected by copyright, but
  the way a document presents them is. Learn the fact, then write it down in your own words and in this repository's
  own structure. Say how you learned it: measured on your own board, or read from a named source.
- References: name the source and link to it. Do not copy it.
- Part numbers and makers' names, to say which part is meant.

Open-source dependencies are used under their own licences and are not copied into the repository. Every source file
starts with an SPDX licence identifier.

## Say what was tested

A claim is either tested, and says on what hardware and with what instrument, or it is marked as not tested. A
measurement names the meter it was compared with.

## Pull request checklist

- [ ] Only original work; sources listed as references.
- [ ] Tested on hardware (say which revision and with what instruments), or marked as an AI draft.
- [ ] `cargo test --workspace` passes.
- [ ] The alarm rules in [CLAUDE.md](CLAUDE.md) still hold: an AI agent cannot silence, pause, acknowledge or change an alarm.
- [ ] No passwords, keys, Wi-Fi names or firmware files; they belong in the `--local` directory of the image builder.
