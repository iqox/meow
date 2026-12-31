# Security Policy

## Supported Versions

`meow` is before 1.0, so only the newest version gets security fixes:

| Version | Security fixes |
|---|---|
| Latest [release](https://github.com/iqox/meow/releases/latest) | Yes |
| `main` branch | Yes |
| Older releases | No, please update |

A fix goes to `main` first, and then into a new release.

## Reporting a Vulnerability

Please do not open a public issue, pull request, or Discord message for a vulnerability.

Report it privately through [GitHub Security Advisories](https://github.com/iqox/meow/security/advisories/new). Include:

- what an attacker can do, and whether they need to be logged in
- the version or commit of `meow`, and the operating system
- the steps, packet bytes, plugin, or code that reproduce it

You will be credited in the advisory unless you prefer otherwise.

## Scope

Anything a remote client can do that it should not is in scope. For example:

- crashing the server, or making it use excessive memory, processor time, or bandwidth
- joining as another player, or bypassing Xbox authentication, a ban, or the allowlist
- running commands without permission
- duplicating items, or changing blocks and containers without permission
- reading data the server should not send, or exposing its private keys
- damaging a stored world, or misusing a crafted world during import

Plugins run in a sandbox, without access to the network or to files outside their own data. A plugin that gets out of it, reads the data of another plugin, or avoids its limits of memory and work is in scope too.

These are not vulnerabilities:

- what a plugin does inside the game, such as changing blocks or removing players: install only plugins you trust
- joining under any name when the owner sets `xbox_auth = false`
