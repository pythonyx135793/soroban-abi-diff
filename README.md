# soroban-abi-diff

Compares the contract interface of two compiled Stellar Soroban contracts and
reports which ABI changes are breaking.

It reads the `contractspecv0` custom section that `soroban-sdk` embeds in each
contract `.wasm` and decodes the XDR spec entries: functions, structs, unions,
enums, error enums and events. Nothing is executed and no source code is needed,
so it works on any deployed or downloaded contract build.

## Install

```sh
cargo install --git https://github.com/pythonyx135793/soroban-abi-diff
```

## Usage

```sh
soroban-abi-diff [OPTIONS] <OLD.wasm> <NEW.wasm>
```

| Flag | Description |
| --- | --- |
| `--format text\|json\|markdown` | Output format (default `text`); `markdown` suits PR comments |
| `--fail-on-breaking` | Exit with status 2 if any breaking change is found |
| `--include-docs` | Also report doc comment changes |

Exit codes: `0` finished, `1` input or usage error, `2` breaking changes with
`--fail-on-breaking`.

## What is breaking

| Breaking | Compatible |
| --- | --- |
| Function removed | Function added |
| Function parameter count, parameter type or return type changed | Function parameter renamed |
| Struct removed | Struct, union, enum or error enum added |
| Struct field removed, added, renamed or retyped; field order changed | Union case added |
| Union removed; union case removed or its payload changed | Enum variant or error code added |
| Enum or error enum removed; variant removed; discriminant changed | Event added; event parameter renamed |
| Event removed; prefix topics, data format, parameter count, type or location changed | |

Doc comment changes are ignored unless `--include-docs` is given, and never
count as breaking. Structs whose fields are named `0`, `1`, ... are tuple
structs and are compared by position, matching how they are encoded.

## Sample output

```
$ soroban-abi-diff token_v1.wasm token_v2.wasm
ABI diff: token_v1.wasm -> token_v2.wasm

Breaking:
  - function `balance` parameter count changed from 1 to 2
  - struct `Config` field `fee` type changed from u32 to u64
  - error enum `Error` case `Paused` value changed from 2 to 3

Compatible:
  - function pause() -> () added
  - union `Action` case `Freeze` added
  - error enum `Error` case `Closed` (4) added

3 breaking changes, 3 compatible changes
```

JSON output:

```json
{
  "old": "token_v1.wasm",
  "new": "token_v2.wasm",
  "summary": { "breaking": 3, "compatible": 3 },
  "changes": [
    {
      "severity": "compatible",
      "kind": "function_added",
      "item": "pause",
      "message": "function pause() -> () added"
    }
  ]
}
```

## CI

Fail a pull request that breaks the contract interface:

```yaml
- run: stellar contract build
- run: cargo install --git https://github.com/pythonyx135793/soroban-abi-diff
- run: soroban-abi-diff released.wasm target/wasm32v1-none/release/token.wasm --fail-on-breaking
```

## Errors

```
$ soroban-abi-diff notes.txt token_v2.wasm
error: notes.txt: not a valid WASM module: magic header not detected: bad magic number - expected=[0x0, 0x61, 0x73, 0x6d] actual=[0x5b, 0x70, 0x61, 0x63] (at offset 0x0)
```

A valid WASM module without a `contractspecv0` section fails with
`no contractspecv0 section (not a Soroban contract?)`.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Tests build real WASM modules with XDR-encoded `contractspecv0` sections in
memory, so they exercise the WASM and XDR parsers end to end.

## License

MIT
