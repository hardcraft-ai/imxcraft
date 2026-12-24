# Security policy

## Reporting a vulnerability

Report vulnerabilities privately through GitHub: the **Security** tab of this repository, **Report a vulnerability**.
Please do not open a public issue for a vulnerability.

Include what is affected (image builder, demo monitor, MCP server; version or commit), how to reproduce it and what an attacker gains.

What happens next:

- We acknowledge the report within 5 working days.
- We assess it, agree a disclosure date with you and fix it. The target is a fix within 90 days, sooner for severe issues.
- We publish a GitHub security advisory with a CVE identifier, credit you unless you prefer otherwise, and release a
  fixed version.
- An actively exploited vulnerability is handled first.

## Supported versions

There is no release yet. Once there is, security fixes are made to the latest release, and updates are free.

## Before you put a board on a network

A built image is meant for development. The USB serial console logs in as root without a password, and the MCP server can be
used by anyone whose key you install. Do not use an image as it is in a product or on a network you do not trust.
