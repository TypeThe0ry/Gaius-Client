# Issue and community rules

These rules keep Gaius free of copyright problems. They apply to issues,
comments, pull requests and discussions in this repository. Please read the
[disclaimer](DISCLAIMER.md) first.

## Never post

- Game files: jars, libraries, assets (textures, sounds, models, fonts,
  language files), mappings or extracted parts of them.
- Builds of the game in any form: patched jars, compiled `.wasm` or `.js`,
  packed assets, site folders, HTML files, or archives that contain any of
  these.
- Minecraft code, whether decompiled, deobfuscated or remapped, even a few
  lines. Name the class or method instead.
- Links to any of the above, including file hosts, cloud drives and websites
  that host a build.
- Account details, access tokens, private server addresses or passwords.

## Do not ask for or offer builds

Gaius does not provide downloads, hosted builds or game accounts, and nobody
may offer them here. Requests for or offers of builds, download links,
"unblocked" sites or accounts are closed and locked without discussion.

## What you can post

- Bug reports and feature ideas, using the issue forms.
- Screenshots or short recordings that show a bug.
- Browser console logs (F12, Console) and the text of error messages, with
  private data removed.
- Gaius's own code.

## Moderation

Maintainers edit or delete content that breaks these rules, without notice.
An automatic check labels issues and comments that look like they contain
files or download links so that a maintainer can look at them. Repeated
violations lead to a block from the repository.

## Pull requests

A pull request may contain only work you wrote yourself and have the right to license under
the MIT License; by opening one you agree to license it that way. Patches
describe changes to the game; they must not contain copied game code or game
files. Pull requests must pass the repository checks, including
`patcher/tools/public_tree_check.py`, which refuses game files, copies of
official files and files in game packages.
