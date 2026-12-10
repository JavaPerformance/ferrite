# Boriel ZX BASIC attribution

José Manuel Rodríguez de la Rosa (“Boriel”) created Boriel ZX BASIC. Boriel and the project’s contributors developed the language, its documentation, the upstream compiler (`zxbc`) and its libraries. Their upstream copyright notice reads “© Copyright 2008-2024 José Manuel Rodríguez de la Rosa and contributors.” [Boriel BASIC project](https://github.com/boriel-basic/zxbasic) · [Contributors](https://github.com/boriel-basic/zxbasic/blob/v1.19.0/CONTRIBUTORS.md) · [Language reference](https://zxbasic.readthedocs.io/en/latest/)

## What Ferrite ships

Ferrite BASIC is Ferrite’s independent Rust implementation of the Boriel ZX BASIC dialect for the ZX Spectrum. Its frontend, BASIC include files and Z80 runtime were written in Ferrite from public documentation and observations of programs run with the upstream compiler. Ferrite Studio and the `zxc` command use this implementation. The BASIC reference describes supported features and Ferrite extensions.

## When using the upstream compiler

Ferrite can run a separately installed `zxbc` to compare compiler results or to build an eligible BASIC-only project through the fallback. A fallback build uses the upstream compiler and its runtime. Ferrite desktop packages do not bundle that compiler or its libraries.

The upstream compiler release used for compatibility testing, `zxbasic` 1.19.0, declares the **GNU Affero General Public License, version 3 or later** (`AGPL-3.0-or-later`). The accompanying licence text is provided for reference to that upstream software. [Release metadata](https://github.com/boriel-basic/zxbasic/blob/v1.19.0/pyproject.toml) · [Full licence text](AGPL-3.0.txt)

Upstream’s library policy gives files in `library/` and `library-asm/` the MIT licence by default and allows individual files to specify different terms. If you redistribute upstream library code or a game containing it, check the notices for the particular files used and retain the notices their licences require. [Upstream licensing statement](https://github.com/boriel-basic/zxbasic/blob/v1.19.0/README.md)
